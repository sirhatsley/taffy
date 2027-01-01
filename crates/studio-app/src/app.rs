use crate::brand;
use crate::brushes::Brushes;
use crate::colors;
use crate::dock::Dock;
use crate::controls::{Context, Controls, Keys, Out, Target, part_of, tool_button};
use crate::functions::Functions;
use crate::graph::{self, Graph};
use crate::library::Library as NodeLibrary;
use crate::menu::{self, Menu, Pick};
use crate::panels::Panels;
use crate::pen;
use crate::picker::Picker;
use crate::player::Player;
use crate::plugins;
use crate::prefs::Prefs;
use crate::audio::Audio;
use crate::imports::{self, Imports};
use crate::render::Render;
use crate::scenes::Scenes;
use crate::sounds::{KINDS, Sounds};
use crate::speech::Listening;
use crate::timeline::{self, Action, Timeline};
pub use crate::timeline::NewRow;
use crate::viewport::{Gpu, PenEvent, Source, Viewport};
use crate::presets;
use crate::start::Start;
use crate::tags;
use crate::theme;
use crate::thumbs::Thumbs;
use crate::tutorial::{self, LESSONS, Tutorial};
use crate::window;
use crate::workspace::Panel;
use eframe::egui::{self, Color32, Key, KeyboardShortcut, Modifiers, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use studio_compiler::{Action as ToolAction, Changes, Compiler, Images, Input, Onion, Registry, Resize, Role, Tool, icons};
use studio_media::Library;
use studio_model::commands::Holds;
use studio_model::json::{self, Object, Value};
use studio_model::{Color, Edit, Editor, Id, Node, Project, Record, Scene, Transaction, commands as cmd, store};
use studio_render::{Display, Renderer};

const UNDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
const REDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);
const REDO_TOO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
const GRAPH: KeyboardShortcut = KeyboardShortcut::new(Modifiers::SHIFT, Key::F3);
const RENDER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::M);
const SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);

/// The type of the node that is selected when a layer with drawings is.
const STROKE: &str = cmd::STROKE;
/// The letter of a Brush that is marked as a sketch.
const SKETCH_KEY: char = 'S';
/// The button of a node that moves the selected strokes to a new drawing.
const SPLIT: &str = "split";
const SAVE_ICON: studio_compiler::Icon = studio_compiler::Icon {
    lines: &[&[[4.0, 4.0], [16.0, 4.0], [20.0, 8.0], [20.0, 20.0], [4.0, 20.0], [4.0, 4.0]], &[[8.0, 4.0], [8.0, 9.0], [15.0, 9.0], [15.0, 4.0]], &[[7.5, 20.0], [7.5, 13.5], [16.5, 13.5], [16.5, 20.0]]],
    filled: &[],
};
/// How often to look for changed color models, in seconds.
const LOOK: f64 = 1.0;

/// How long hints stay in the status bar, in seconds.
const HINT: f64 = 6.0;
/// How long the space bar can be held to still play or pause, in seconds.
const TAP: f64 = 0.4;
/// Marks text on the clipboard that came from a drawing.
const CLIP: &str = "studio.clip";

pub struct App {
    gpu: Result<Gpu, String>,
    open: Option<Open>,
    /// Why the last thing the user asked for didn't work.
    message: Option<String>,
    /// Something that would lose changes, waiting for an answer.
    waiting: Option<Leave>,
    /// The user has decided to close the window.
    closing: bool,
    prefs: Prefs,
    /// The settings as they were last saved.
    saved_prefs: Prefs,
    /// Loaded when the start screen first shows.
    logo: Option<egui::TextureHandle>,
    start: Start,
    /// The side button of the pen.
    side: pen::Shared,
    dock: Dock,
    plugins: plugins::Manager,
    /// The lesson that is going on.
    tutorial: Option<Tutorial>,
}

/// The space bar, while it is held.
struct Space {
    /// When it was pressed.
    since: f64,
    /// Whether something was pressed or dragged meanwhile.
    used: bool,
}

/// A tool that was used, and what was selected.
#[derive(Clone)]
struct Before {
    row: Option<Id>,
    /// The effect, if one was selected instead of a part of the drawing.
    node: Option<Target>,
    /// The type of the node, and its part of the drawing.
    kind: String,
    part: String,
    tool: &'static str,
}

/// The nodes that share the settings of their tools: those of a type that say the same
/// about what the tools start with. See `NodeKind::tool_defaults`.
#[derive(Clone)]
struct Home {
    /// Where their settings are in `Open::tool_values`.
    key: String,
    kind: String,
    version: u32,
    params: Object,
}

/// Things that leave the open scene.
#[derive(Clone)]
enum Leave {
    Close,
    Choose,
    New,
    /// Makes a new project, and starts the first lesson in it.
    Learn,
    Load(PathBuf, usize),
}

/// An open project, showing one of its scenes.
pub struct Open {
    pub dir: PathBuf,
    pub project: Project,
    /// The project as it is on disk.
    saved_project: Project,
    pub scene_index: usize,
    pub editor: Editor,
    /// The scene as it is on disk, if it is there.
    pub saved: Option<Scene>,
    /// Problems found while opening the files.
    pub problems: Vec<String>,
    pub scenes: Scenes,
    pub render: Render,
    pub sounds: Sounds,
    pub speech: Listening,
    pub imports: Imports,
    /// The pictures and videos that nodes show.
    pub library: Arc<Library>,
    audio: Audio,
    /// What the sounds that are heard were made from.
    heard: (u64, u64),
    /// The frame that was heard last.
    scrubbed: i32,
    pub compiler: Compiler,
    pub player: Player,
    viewport: Viewport,
    pub timeline: Timeline,
    pub graph: Graph,
    pub functions: Functions,
    pub nodes: NodeLibrary,
    pub brushes: Brushes,
    pub panels: Panels,
    pub thumbs: Thumbs,
    pub controls: Controls,
    /// Whether the graph and the timeline show.
    pub showing: (bool, bool),
    /// Whether the settings of nodes show in a panel, instead of over the picture.
    docked: bool,
    /// Whether something was opened in the graph, which then has to show.
    pub wants_graph: bool,
    /// Whether the user asked for the brushes.
    wants_brushes: bool,
    /// Changes whenever something visible does.
    version: u64,
    /// The layer that tools work on, or a group.
    pub selected: Option<Id>,
    /// The drawing whose inside was selected last on the timeline.
    within: Option<Id>,
    /// Which node of a drawing the tools are for, by its type.
    part: String,
    /// An effect that is selected instead.
    node: Option<Id>,
    /// The selected group, whose tagged nodes show over the picture, and what was
    /// selected then. Picking something in that list keeps it. Drawings don't
    /// need this, since their layer stays selected.
    listed: Option<(Id, [Option<Id>; 2])>,
    /// Where that list is.
    list_rect: Rect,
    /// Whether dragging moves the view, instead of using a tool.
    moving: bool,
    /// While the space bar is held, dragging also moves the view.
    space: Option<Space>,
    /// The last tool besides an eraser.
    before: Option<Before>,
    /// The settings of tools, by `Home::key`.
    tool_values: BTreeMap<String, Object>,
    auto_create: bool,
    /// Whether moving to another frame plays its sound.
    pub scrub: bool,
    /// Whether the panel with the name of the node and the drawing shows.
    pub info: bool,
    pub picker: Picker,
    pub images: Images,
    /// When color models were last looked at.
    looked: f64,
    menu: Option<Menu>,
    /// What was copied from a drawing.
    copied: Option<Value>,
    pub presets: presets::Editing,
    /// When each recent frame was shown, to work out the actual speed.
    shown: VecDeque<f64>,
    counted: i32,
    /// What the user shows and hides of the nodes that have a choice.
    options: BTreeMap<String, bool>,
    onion: Option<Onion>,
    /// The last thing that went wrong while drawing the picture.
    failure: Option<String>,
    /// A short explanation for the user, and when it was given.
    pub hint: Option<(String, Option<f64>)>,
}

impl Open {
    /// A new project with one empty drawing.
    #[cfg(test)]
    pub fn empty(dir: &Path) -> Open {
        create_drawn(dir);
        Open::load(dir, 0, Registry::builtin()).unwrap()
    }

    /// A new project as a user gets it.
    #[cfg(test)]
    pub fn fresh(dir: &Path) -> Open {
        create(dir).unwrap();
        Open::load(dir, 0, Registry::builtin()).unwrap()
    }

    fn load(dir: &Path, scene_index: usize, registry: Registry) -> Result<Open, String> {
        let project = store::load_project(dir).map_err(|e| e.to_string())?;
        let id = project.value.scenes.get(scene_index).ok_or("This project has no scenes.")?;
        let mut scene = store::load_scene(dir, id).map_err(|e| e.to_string())?;
        let presets = store::load_presets(dir);
        scene.value.presets = std::sync::Arc::new(presets.value);
        let compiler = Compiler::new(registry);
        let catalog = std::sync::Arc::new(compiler.registry().catalog());
        scene.value.colors = std::sync::Arc::new(project.value.color_models.clone());
        // Updated nodes count as a change that isn't saved.
        let saved = Scene { catalog: catalog.clone(), ..scene.value.clone() };
        scene.value = scene.value.with_catalog(catalog);
        let problems = project.problems.iter().chain(&scene.problems).chain(&presets.problems).map(|p| p.to_string()).collect();
        let mut graph = Graph::new();
        graph.page = project.value.resolution;
        let mut open = Open {
            dir: dir.into(),
            scene_index,
            player: Player::new(scene.value.info.length, project.value.frame_rate),
            saved_project: project.value.clone(),
            scenes: Scenes::new(dir, &project.value.scenes),
            render: Render::default(),
            sounds: Sounds::new(dir),
            speech: Listening::default(),
            imports: Imports::default(),
            library: Arc::new(Library::new(dir)),
            audio: Audio::default(),
            heard: (u64::MAX, 0),
            scrubbed: 0,
            project: project.value,
            saved: Some(saved),
            editor: Editor::new(scene.value),
            problems,
            compiler,
            viewport: Viewport::new(),
            timeline: Timeline::new(),
            graph,
            functions: Functions::default(),
            nodes: NodeLibrary::default(),
            brushes: Brushes::default(),
            panels: Panels::default(),
            thumbs: Thumbs::default(),
            controls: Controls::default(),
            showing: (true, true),
            docked: false,
            wants_graph: false,
            wants_brushes: false,
            version: 0,
            selected: None,
            within: None,
            part: STROKE.into(),
            node: None,
            listed: None,
            list_rect: Rect::NOTHING,
            moving: false,
            space: None,
            before: None,
            tool_values: BTreeMap::new(),
            auto_create: false,
            scrub: true,
            info: true,
            picker: Picker::default(),
            images: Images::load(dir),
            looked: 0.0,
            menu: None,
            copied: None,
            presets: presets::Editing::default(),
            shown: VecDeque::new(),
            counted: -1,
            options: BTreeMap::new(),
            onion: None,
            failure: None,
            hint: None,
        };
        open.compiler.set_images(open.images.all().clone());
        open.compiler.set_page(open.project.resolution, open.project.frame_rate);
        open.compiler.set_media(open.library.clone());
        open.compiler.set_editing(BTreeMap::new());
        open.changed();
        Ok(open)
    }

    fn unsaved(&self) -> bool {
        self.saved.as_ref().is_none_or(|s| !self.editor.scene().is_same(s)) || self.scenes.unsaved() || self.project != self.saved_project
    }

    pub fn save(&mut self) -> Result<(), String> {
        let scene = self.editor.scene();
        store::save_scene(&self.dir, scene, self.saved.as_ref()).map_err(|e| format!("The scene could not be saved.\n{e}"))?;
        self.saved = Some(scene.clone());
        self.save_parked()?;
        // The project comes last, so it never lists a scene that isn't there.
        if self.project != self.saved_project {
            store::save_project(&self.dir, &self.project).map_err(|e| format!("The project could not be saved.\n{e}"))?;
            for id in self.saved_project.color_models.keys().filter(|id| !self.project.color_models.contains_key(*id)) {
                store::remove_color_model(&self.dir, id).map_err(|e| format!("A color group could not be deleted.\n{e}"))?;
            }
            self.saved_project = self.project.clone();
        }
        Ok(())
    }

    /// The frame that what is selected is on. Where its picture is held, that is an
    /// earlier one than the player's, since tools change what can be seen.
    pub fn frame(&self) -> i32 {
        let scene = self.editor.scene();
        let at = |id: &Id| self.compiler.shown_frame(scene, id, self.player.frame());
        if let Some(node) = self.node.as_ref().filter(|n| scene.nodes.contains_key(*n)) {
            return at(node);
        }
        let Some(row) = &self.selected else { return self.player.frame() };
        let frame = at(row);
        // The node in the drawing can be before another one that holds it.
        let part = Some(row).filter(|r| scene.layers.contains_key(*r)).and_then(|layer| part_of(scene, layer, &self.part, frame));
        part.map_or(frame, |part| at(&part.id))
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.hint = Some((text.into(), None));
    }

    /// Applies a change, or explains why it can't be done.
    pub fn apply(&mut self, change: Result<Transaction, impl std::fmt::Display>) -> bool {
        // New values never need a new shader, so dragging one stays quick.
        let scene = self.editor.scene();
        let same_kind = |id: &Id, new: &Node| {
            new.kind != cmd::COMPOSITE && scene.nodes.get(id).is_some_and(|old| (&old.kind, old.kind_version) == (&new.kind, new.kind_version))
        };
        let only_values = change.as_ref().is_ok_and(|t| {
            t.edits.iter().all(|e| match e {
                Edit::Node(id, Some(new)) => same_kind(id, new),
                Edit::Cel(id, Some(_)) => scene.cels.contains_key(id),
                Edit::Colors(..) => true,
                _ => false,
            })
        });
        let result = change.map_err(|e| e.to_string()).and_then(|t| self.editor.apply(t).map_err(|e| e.to_string()));
        match result {
            Ok(()) => {
                if only_values { self.version += 1 } else { self.changed() }
                self.take_colors();
                true
            }
            Err(e) => {
                self.say(e);
                false
            }
        }
    }

    /// Call after anything but a new stroke changes the scene.
    pub fn changed(&mut self) {
        self.version += 1;
        let scene = self.editor.scene();
        self.player.set_length(scene.info.length);
        self.compiler.prepare(scene);
        if self.selected.as_ref().is_none_or(|id| !scene.layers.contains_key(id) && !scene.groups.contains_key(id)) {
            // The front layer with a drawing.
            let drawn = |id: &&Id| {
                let blocks = scene.layers.get(id).map(|l| &l.blocks);
                blocks.into_iter().flatten().any(|b| scene.blocks.get(b).is_some_and(|b| scene.drawing_of(&b.places).is_some()))
            };
            self.selected = crate::timeline::layers(scene).into_iter().find(drawn).cloned();
            self.start_part();
        }
    }

    /// The node to start with on the selected layer: the one that stands for its
    /// drawings. Sets the part, and the node if it isn't one that draws.
    fn start_part(&mut self) {
        let (scene, frame) = (self.editor.scene(), self.frame());
        // A group stands for what is tagged in it, too.
        if let Some(group) = self.selected.as_ref().filter(|g| scene.groups.contains_key(*g)) {
            let tagged = |n: &&Id| scene.nodes.get(*n).is_some_and(|n| n.tag.is_some() && n.drawing.is_none());
            // A drawing that is only in the graph stands for its Brush.
            let drawn = Some(group).filter(|g| cmd::is_free(scene, g) && scene.drawing_of(g).is_some()).and_then(|g| scene.main_node(g));
            let node = drawn.or_else(|| scene.nodes_in(group).into_iter().find(tagged)).cloned();
            (self.part, self.node) = (STROKE.into(), node);
            return;
        }
        let layer = self.selected.as_ref().filter(|l| scene.layers.contains_key(*l));
        let shown = layer.and_then(|l| graph::shown(scene, l, frame).or(scene.placed_on(l).first().copied()));
        let node = shown.and_then(|p| scene.main_node(p)).and_then(|id| Some((id.clone(), scene.nodes.get(id)?)));
        let (part, node) = match node {
            Some((_, n)) if n.drawing.is_some() => (n.part(), None),
            Some((id, _)) if shown.is_some_and(|p| *p != id) => (STROKE.into(), Some(id)),
            // An empty layer goes by what its next drawing will have.
            _ => (layer.and_then(|l| cmd::new_parts(scene, l).into_iter().min_by_key(|p| studio_model::split_part(p).1.is_some())).unwrap_or(STROKE.into()), None),
        };
        (self.part, self.node) = (part, node);
    }

    /// Shows files that were read or changed since.
    pub fn look_again(&mut self) {
        self.version += 1;
    }

    fn set_options(&mut self, options: BTreeMap<String, bool>) {
        self.compiler.set_editing(options.clone());
        self.options = options;
        self.version += 1;
    }

    pub fn undo(&mut self, redo: bool) {
        let done = if redo { self.editor.redo() } else { self.editor.undo() };
        if done {
            self.changed();
            self.take_colors();
        }
    }

    /// The scene has the named colors as they are after a change or an undo. Lets
    /// the project and everything that shows colors know.
    pub fn take_colors(&mut self) {
        let new = self.editor.scene().colors.clone();
        if *new == self.project.color_models {
            return;
        }
        let old = std::mem::replace(&mut self.project.color_models, studio_model::ColorModels::clone(&new));
        self.compiler.colors_changed();
        self.thumbs.redraw();
        self.version += 1;
        // A tool goes on with the same color when the named one is gone.
        let (before, now) = (self.compiler.swatches(&old), self.compiler.swatches(&new));
        for (_, value) in self.tool_values.values_mut().flatten().filter(|(_, v)| matches!(v, Value::Object(_))) {
            if let Ok(color) = Color::read(value.clone())
                && now.resolve(&color).is_err()
                && let Ok(rgba) = before.resolve(&color)
            {
                *value = studio_compiler::pickers::wheel(rgba).write();
            }
        }
    }

    /// Does what the user did to the named colors in a color picker.
    pub fn change_colors(&mut self, ui: &Ui) {
        for change in self.picker.named.take_changes() {
            let change = change.make(&self.editor.scene().colors);
            self.apply(change);
        }
        let Some(what) = self.picker.named.deleting.take() else { return };
        let scene = self.editor.scene();
        let Some((name, colors)) = colors::goes(&scene.colors, &what) else { return };
        let uses = cmd::color_uses(scene, &colors);
        let sure = if uses == 0 { Some(true) } else { colors::ask(ui, &name, what.group, uses, self.project.scenes.len() > 1) };
        match sure {
            Some(true) => {
                let change = if what.group { cmd::remove_color_group(&scene.colors, &what.id) } else { cmd::remove_color(&scene.colors, &what.id) };
                self.apply(change);
            }
            Some(false) => {}
            None => self.picker.named.deleting = Some(what),
        }
    }

    /// Where something new goes: into the drawing whose inside is selected, or else above
    /// the selected row.
    fn around(&self) -> Option<Id> {
        self.within.clone().filter(|g| self.editor.scene().groups.contains_key(g)).or(self.selected.clone())
    }

    /// Adds an empty layer or group above a row, or into it if it's a group. Without
    /// one, it goes to the front.
    pub fn new_row(&mut self, what: NewRow, row: Option<Id>) {
        let scene = self.editor.scene();
        let (parent, place) = timeline::above(scene, row.as_ref());
        self.player.pause();
        let added = match what {
            NewRow::Layer => cmd::add_layer(scene, &parent, &graph::layer_name(scene)),
            NewRow::Group => cmd::add_group(scene, &parent, &timeline::free_name(scene, "group")),
        };
        match added.and_then(|new| timeline::placed(scene, new, place)) {
            Ok((change, new)) => {
                if self.apply(Ok::<_, String>(change)) {
                    self.timeline.open_group(&parent);
                    match what {
                        NewRow::Layer => self.selected = Some(new),
                        NewRow::Group => self.select_row(new),
                    }
                }
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    /// A new cel within a block, or a new block where there is none.
    pub fn new_drawing(&mut self) {
        self.player.pause();
        let (scene, frame) = (self.editor.scene(), self.frame());
        // A second drawing needs a timeline to say when each one shows.
        if let Some(item) = self.effect_node().filter(|t| t.layer.is_none()).map(|t| scene.whole(&t.id).clone()).filter(|i| cmd::is_free(scene, i) && scene.drawing_of(i).is_some()) {
            let name = match (scene.groups.get(&item), scene.nodes.get(&item)) {
                (Some(group), _) => group.name.clone(),
                (_, Some(node)) => graph::label(self.compiler.registry(), node).to_lowercase(),
                _ => return,
            };
            let change = cmd::place(scene, &item, None, &timeline::free_name(scene, &name), 0, scene.info.length).and_then(|(t, layer)| {
                let t = if frame > 0 { t.then(scene, |s| Ok(cmd::cel_for_stroke(s, &layer, frame, true)?.0))? } else { t };
                Ok((Transaction { label: "New drawing".into(), ..t }, layer))
            });
            match change {
                Ok((change, layer)) => {
                    if self.apply(Ok::<_, String>(change)) {
                        self.select_row(layer);
                        self.say(if frame > 0 { "This is on the timeline now, so that each drawing has frames of its own" } else { "This is on the timeline now. Go to another frame and press N for the next drawing" });
                    }
                }
                Err(e) => self.say(e.to_string()),
            }
            return;
        }
        let Ok(layer) = self.layer() else {
            // In a group or an empty scene, it gets a layer.
            let (parent, place) = timeline::above(scene, self.selected.as_ref());
            let new = cmd::add_drawing_layer(scene, &parent, &graph::layer_name(scene), frame).and_then(|new| timeline::placed(scene, new, place));
            match new {
                Ok((change, layer)) => {
                    if self.apply(Ok::<_, String>(change)) {
                        self.select_row(layer);
                    }
                }
                Err(e) => self.say(e.to_string()),
            }
            return;
        };
        // Also refuses layers that hold modifiers.
        let change = cmd::cel_for_stroke(scene, &layer, frame, true).and_then(|(change, _)| {
            if change.edits.is_empty() { Err(cmd::Refused::CelExists) } else { Ok(change) }
        });
        self.apply(change);
    }

    /// The selected layer, unless a group is selected.
    pub fn layer(&self) -> Result<Id, String> {
        let layer = self.selected.as_ref().filter(|id| self.editor.scene().layers.contains_key(*id));
        layer.cloned().ok_or("Select a layer first".into())
    }

    /// The layer and the type of the node that tools are for, if that is part of
    /// a drawing. An empty layer can get one.
    fn drawing_part(&self) -> Option<(&Id, &str)> {
        let (scene, layer) = (self.editor.scene(), self.selected.as_ref()?);
        let draws = scene.layers.contains_key(layer) && cmd::layer_holds(scene, layer) != Some(Holds::Effects);
        (draws && self.effect_node().is_none()).then_some((layer, &self.part))
    }

    /// The effect that is selected instead of a row, if it is there.
    fn effect_node(&self) -> Option<Target> {
        let (scene, id) = (self.editor.scene(), self.node.as_ref()?);
        if cmd::holds_rows(scene, &cmd::parent(scene, id)?) || scene.placed_with(id).is_none() {
            return Some(Target { id: id.clone(), layer: None });
        }
        // Inside a drawing, it has to be the one on this frame.
        let layer = self.selected.as_ref().filter(|l| scene.effect_inside(l, id, self.frame()).is_some())?;
        Some(Target { id: id.clone(), layer: Some(layer.clone()) })
    }

    /// What the tools and the controls over the picture are for.
    pub fn target(&self) -> Option<Target> {
        if let Some(node) = self.effect_node() {
            return Some(node);
        }
        match self.drawing_part() {
            Some((layer, kind)) => part_of(self.editor.scene(), layer, kind, self.frame()),
            None => Some(Target { id: self.selected.clone()?, layer: None }),
        }
    }

    /// The type of that node. On an empty frame, it is the one that a new
    /// drawing would have.
    fn kind(&self) -> Option<(String, u32)> {
        let target = self.target();
        if let Some(effect) = target.as_ref().and_then(|t| t.effect(self.editor.scene(), self.frame())) {
            return Some((effect.node.kind.clone(), effect.node.kind_version));
        }
        self.drawing_part().map(|(_, part)| (studio_model::split_part(part).0.to_string(), 1))
    }

    /// Whose tool settings the selected node uses. On an empty frame, it goes by what a
    /// new drawing would have.
    fn home(&self) -> Option<Home> {
        let (kind, version) = self.kind()?;
        let scene = self.editor.scene();
        let target = self.target();
        let params = match target.as_ref().and_then(|t| t.effect(scene, self.frame())) {
            Some(effect) => effect.node.params.clone(),
            None => {
                let part = self.drawing_part();
                part.and_then(|(layer, part)| cmd::next_nodes(scene, layer).into_iter().find(|n| n.part() == *part)).map_or(vec![], |n| n.params)
            }
        };
        Some(self.home_of(&kind, version, &params))
    }

    fn home_of(&self, kind: &str, version: u32, params: &Object) -> Home {
        let names = self.compiler.registry().get(kind, version).map_or(&[][..], |k| k.tool_defaults());
        let said = names.iter().filter_map(|name| params.iter().find(|(key, _)| key == name)).filter(|(_, v)| *v != Value::Bool(false));
        let key = said.fold(kind.to_string(), |key, (name, value)| format!("{key}\n{name}={}", json::write(value)));
        Home { key, kind: kind.into(), version, params: params.clone() }
    }

    /// The same for the Brush of the drawing that shows, for when something without a
    /// brush is selected. There always is one, even without a drawing.
    fn brush_home(&self) -> Home {
        let scene = self.editor.scene();
        let shown = self.selected.as_ref().filter(|l| scene.layers.contains_key(*l)).and_then(|l| graph::shown(scene, l, self.frame()));
        let nodes = shown.into_iter().flat_map(|p| scene.nodes_in(p).into_iter().chain([p])).filter_map(|n| scene.nodes.get(n));
        // Any node with brushes of its own is one, such as that of a plugin.
        let registry = self.compiler.registry();
        let brushes = |n: &&Arc<Node>| registry.get(&n.kind, n.kind_version).is_some_and(|k| !k.presets().is_empty());
        match nodes.filter(brushes).min_by_key(|n| n.own.is_some()) {
            Some(n) => self.home_of(&n.kind, n.kind_version, &n.params),
            None => self.home_of(STROKE, registry.newest(STROKE).map_or(1, |k| k.version()), &vec![]),
        }
    }

    /// Works out which tool is in use, after the selection or the frame changed.
    fn choose_tool(&mut self) {
        let (target, kind) = (self.target(), self.kind());
        let scene = self.editor.scene().clone();
        let effect = target.as_ref().and_then(|t| t.effect(&scene, self.frame()));
        // Effects pause while playing. Drawing stops playback instead.
        let effect = effect.filter(|e| e.cel.is_some() || !self.player.playing());
        let found = kind.as_ref().map(|(id, version)| (&**id, *version)).filter(|_| effect.is_some() || self.drawing_part().is_some());
        if self.controls.choose_tool(&mut self.compiler, &scene, found, effect.as_ref()) {
            self.version += 1;
        }
        let Some((id, _)) = kind else { return };
        if let Some(home) = self.home() {
            self.start_values(&home);
        }
        if let Some(tool) = self.controls.tool().filter(|t| !t.returns) {
            self.before = Some(Before { row: self.selected.clone(), node: self.effect_node(), part: self.part.clone(), kind: id, tool: tool.name });
        }
    }

    /// Gives tools their first settings.
    fn start_values(&mut self, home: &Home) {
        if !self.tool_values.contains_key(&home.key)
            && let Some(kind) = self.compiler.registry().get(&home.kind, home.version)
        {
            let values = kind.interact().tool_starting(&self.compiler.swatches(&self.project.color_models), &home.params);
            self.tool_values.insert(home.key.clone(), values);
        }
    }

    /// The [ and ] keys. What they do is up to the selected node, or else to the
    /// Brush node, so there is always a brush to change.
    fn resize(&mut self, to: Resize) {
        let tool = self.controls.tool().map(|t| t.name);
        let own = self.home().map(|home| (home, tool));
        for (home, tool) in own.into_iter().chain([(self.brush_home(), None)]) {
            self.start_values(&home);
            let Some(kind) = self.compiler.registry().get(&home.kind, home.version) else { continue };
            let values = self.tool_values.entry(home.key).or_default();
            let new = kind.resize(tool, values, to);
            if new.is_empty() {
                continue;
            }
            // Says what changed, since it may not be a setting of this tool.
            let tools = || kind.tools().iter().filter(|t| Some(t.name) == tool).chain(kind.tools());
            let name = |name: &str| tools().find_map(|t| Some((t.label, t.settings.iter().find(|s| s.name == name)?.label)));
            let news = new.iter().find_map(|(key, value)| Some((name(key)?, value.as_float().ok()?)));
            for (key, value) in new {
                match values.iter_mut().find(|(k, _)| *k == key) {
                    Some(old) => old.1 = value,
                    None => values.push((key, value)),
                }
            }
            if let Some(((tool, setting), value)) = news {
                self.say(format!("{tool} {}: {value}", setting.to_lowercase()));
            }
            return;
        }
    }

    /// Goes from an eraser back to the tool before, if this is the eraser's
    /// letter. Pens send that letter for their eraser button.
    fn go_back(&mut self, letter: char) -> bool {
        let using = self.controls.tool().is_some_and(|t| t.returns && t.key == Some(letter)) && !self.moving;
        let Some((from, version)) = self.kind().filter(|_| using) else { return false };
        // Without anything to go back to, this is the node's first tool.
        self.controls.forget(&from);
        let Some(before) = self.before.clone() else { return true };
        let mut version = version;
        if before.kind != from {
            // Only if the eraser was picked here. Another layer stays selected.
            let Some(row) = self.selected.clone().filter(|_| before.row == self.selected) else { return true };
            match before.node {
                Some(node) if self.editor.scene().nodes.contains_key(&node.id) => self.select_node(node.id, node.layer),
                Some(_) => return true,
                None => self.pick(Pick::Part(row, before.part.clone())),
            }
            match self.kind() {
                Some(kind) if kind.0 == before.kind => version = kind.1,
                _ => return true,
            }
        }
        let id = self.target().map(|t| t.id);
        if let Some(kind) = self.compiler.registry().get(&before.kind, version)
            && let Some(tool) = kind.tools().iter().find(|t| t.name == before.tool)
        {
            self.controls.pick(kind, id.as_ref(), tool);
        }
        true
    }

    /// Lets the tools and controls work with the scene, and does what comes of it.
    pub fn with_controls<R>(&mut self, pixel: f32, point: f32, f: impl FnOnce(&mut Controls, &mut Picker, &Context, &mut Out) -> R) -> R {
        let (scene, target, home) = (self.editor.scene().clone(), self.target(), self.home());
        let part = self.drawing_part().map(|(layer, kind)| (layer.clone(), kind.to_string()));
        let empty = vec![];
        let mut out = Out::default();
        let tool = self.controls.tool().map(|t| t.name);
        let context = Context {
            compiler: &self.compiler,
            scene: &scene,
            models: &self.project.color_models,
            frame: self.frame(),
            now: self.player.frame(),
            target: target.as_ref(),
            part: part.as_ref().map(|(layer, kind)| (layer, &**kind)),
            auto_create: self.auto_create,
            values: home.as_ref().and_then(|h| self.tool_values.get(&h.key)).unwrap_or(&empty),
            tool,
            pixel,
            point,
        };
        let result = f(&mut self.controls, &mut self.picker, &context, &mut out);
        if out.pressed {
            self.player.pause();
            self.hint = None;
        }
        if out.preview {
            self.version += 1;
        }
        for change in out.changes {
            self.apply(change);
        }
        if let Some(text) = out.say {
            self.say(text);
        }
        if let Some((kind, new)) = out.settings {
            let home = home.map_or(kind.clone(), |h| h.key);
            // What is selected says nothing about the brush.
            let brush = |name: &str| self.compiler.registry().newest(&kind).is_some_and(|k| k.tools().iter().any(|t| t.all_settings().any(|s| s.name == name)));
            if new.iter().any(|(name, _)| brush(name)) {
                self.brushes.forget(&home);
            }
            let values = self.tool_values.entry(home).or_default();
            for (name, value) in new {
                match values.iter_mut().find(|(key, _)| *key == name) {
                    Some(old) => old.1 = value,
                    None => values.push((name, value)),
                }
            }
        }
        if let Some((layer, part)) = out.added.filter(|(layer, _)| self.editor.scene().layers.contains_key(layer)) {
            self.pick(Pick::Part(layer, part));
        }
        if out.new_drawing {
            self.new_drawing();
        }
        if let Some((target, job)) = out.job {
            self.start_job(target, job, self.frame());
        }
        result
    }

    /// Picks a tool by its letter: one of the selected node, or else one of
    /// another node in the same drawing, which selects that node.
    pub fn tool_key(&mut self, letter: char) -> bool {
        let find = |open: &Open, kind: &str, version: u32, params: &Object| -> Option<Tool> {
            let kind = open.compiler.registry().get(kind, version)?;
            kind.tools().iter().find(|t| kind.interact().tool_key(params, t) == Some(letter)).copied()
        };
        let pick = |open: &mut Open, kind: &str, version: u32, tool: &Tool| {
            let id = open.target().map(|t| t.id);
            if let Some(kind) = open.compiler.registry().get(kind, version) {
                open.controls.pick(kind, id.as_ref(), tool);
            }
            open.moving = false;
        };
        if let Some(Home { kind, version, params, .. }) = self.home()
            && let Some(tool) = find(self, &kind, version, &params)
        {
            pick(self, &kind, version, &tool);
            return true;
        }
        let scene = self.editor.scene();
        let Some(layer) = self.selected.clone().filter(|l| scene.layers.contains_key(l)) else { return false };
        let shown = graph::shown(scene, &layer, self.frame());
        let nodes = shown.into_iter().flat_map(|p| scene.nodes_in(p).into_iter().chain([p])).filter_map(|n| scene.nodes.get(n)).filter(|n| n.drawing.is_some());
        let mut nodes: Vec<Node> = nodes.map(|n| Node::clone(n)).collect();
        if nodes.is_empty() && cmd::layer_holds(scene, &layer) != Some(Holds::Effects) {
            nodes = cmd::next_nodes(scene, &layer);
        }
        // The first one of its type comes before those that were added.
        nodes.sort_by_key(|n| n.own.is_some());
        let found = nodes.into_iter().find_map(|n| Some((n.part(), find(self, &n.kind, n.kind_version, &n.params)?)));
        let Some((kind, tool)) = found else {
            if letter == SKETCH_KEY {
                self.say("This drawing has no sketch. Add a Brush to it, and turn on Sketch in its settings. Help > Tutorial shows how");
                return true;
            }
            // A tool of a node that the drawings can still get.
            let more = timeline::parts(self.compiler.registry(), scene, &layer, self.frame());
            let kind = more.into_iter().find(|p| p.node.is_none() && p.kind.tools().iter().any(|t| t.key == Some(letter))).map(|p| p.part);
            return kind.is_some_and(|kind| self.add_part(&layer, &kind));
        };
        self.pick(Pick::Part(layer, kind.clone()));
        pick(self, studio_model::split_part(&kind).0, 1, &tool);
        true
    }

    /// Adds a type of node to the drawing that a layer shows, and selects it. If that has
    /// one, this one gets art of its own.
    pub fn add_part(&mut self, layer: &Id, kind: &str) -> bool {
        let Some(node) = self.compiler.registry().newest(kind) else { return false };
        let label = node.label().to_string();
        let node = crate::search::new_node(node, self.project.resolution, self.frame());
        let scene = self.editor.scene();
        let Some(group) = scene.active_block(layer, self.frame()).and_then(|a| scene.groups.get_key_value(&a.block.places)) else {
            self.say(cmd::Refused::NoBlock.to_string());
            return false;
        };
        let (group, name) = (group.0.clone(), group.1.name.clone());
        let mut added = None;
        let change = cmd::add_part(scene, &group, node).map(|(t, id)| {
            added = Some(id);
            t
        });
        if !self.apply(change) {
            return false;
        }
        let Some(part) = added.and_then(|id| Some(self.editor.scene().nodes.get(&id)?.part())) else { return false };
        self.pick(Pick::Part(layer.clone(), part));
        self.moving = false;
        self.say(format!("Added a {label} node to \"{name}\""));
        true
    }

    /// Selects something from the menu over the picture.
    pub fn pick(&mut self, pick: Pick) {
        let frame = self.frame();
        match pick {
            Pick::Row(id) => {
                self.graph.picked(self.editor.scene(), &id);
                self.select_row(id);
            }
            Pick::Part(layer, kind) => {
                self.select(layer.clone());
                (self.part, self.node) = (kind, None);
                let scene = self.editor.scene().clone();
                if self.graph.is_inside(&scene, &layer)
                    && let Some(target) = part_of(&scene, &layer, &self.part, frame)
                {
                    self.graph.show_node(&scene, &target.id, Some(&layer));
                }
            }
            Pick::Node(id, layer) => self.select_node(id, layer),
        }
    }

    /// Selects a node inside a drawing on a layer, or one in the graph.
    fn go_inside(&mut self, layer: Option<Id>, node: Id) {
        // The parts of a drawing have tools of their own.
        let part = self.editor.scene().nodes.get(&node).filter(|n| n.drawing.is_some()).map(|n| n.part());
        match (layer, part) {
            (Some(layer), Some(kind)) => self.pick(Pick::Part(layer, kind)),
            (layer, _) => self.select_node(node, layer),
        }
    }

    fn select_node(&mut self, id: Id, layer: Option<Id>) {
        let scene = self.editor.scene().clone();
        if let Some(row) = layer.as_ref().or(scene.layer_of(&id)) {
            self.select(row.clone());
        }
        self.graph.show_node(&scene, &id, layer.as_ref());
        self.node = Some(id);
    }

    /// What is copied and pasted is up to the node.
    fn copy(&mut self, ctx: &egui::Context, cut: bool) {
        let copied = self.with_controls(1.0, 1.0, |controls, _, cx, out| {
            let mut copied = None;
            controls.change(cx, false, out, |with, effect| {
                copied = cx.compiler.copy(with, effect);
                if cut && copied.is_some() { cx.compiler.clear(with, effect) } else { Changes::none() }
            });
            if copied.is_none() && out.say.is_none() {
                out.say = Some("There is nothing here to copy".into());
            }
            copied
        });
        if let Some(value) = copied {
            // As text, it can go to another window of this program.
            let text = Value::Object(vec![("format".into(), Value::text(CLIP)), ("copied".into(), value.clone())]);
            ctx.copy_text(json::write(&text));
            self.copied = Some(value);
        }
    }

    fn paste(&mut self, text: Option<&str>) {
        let read = |text: &str| {
            let mut fields = json::Fields::new(json::parse(text).ok()?).ok()?;
            fields.string("format").ok().filter(|f| f == CLIP)?;
            fields.optional("copied")
        };
        let Some(value) = text.and_then(read).or(self.copied.clone()) else { return self.say("Copy something from a drawing first") };
        self.player.pause();
        self.with_controls(1.0, 1.0, |controls, _, cx, out| {
            controls.change(cx, true, out, |with, effect| cx.compiler.paste(with, effect, &value));
        });
    }

    fn run(&mut self, ctx: &egui::Context, command: menu::Command) {
        match command {
            menu::Command::Cut => self.copy(ctx, true),
            menu::Command::Copy => self.copy(ctx, false),
            menu::Command::Paste => self.paste(None),
            menu::Command::Clear => {
                self.with_controls(1.0, 1.0, |controls, _, cx, out| controls.change(cx, false, out, |with, effect| cx.compiler.clear(with, effect)));
            }
            menu::Command::NewDrawing => self.new_drawing(),
            menu::Command::Split => self.split(),
            menu::Command::Fit => self.viewport.fit(),
            menu::Command::SavePreset => {
                if let Some(id) = self.selected.clone() {
                    self.name_preset(&id);
                }
            }
            menu::Command::ForNewDrawings => {
                if let Some(id) = self.selected.clone() {
                    self.use_for_new(&id);
                }
            }
            menu::Command::Follow { kind, pegs } => self.follow(&kind, pegs),
            menu::Command::FollowPath => self.follow_path(),
            menu::Command::Step { marks } => self.move_in_steps(marks),
            menu::Command::AddPart(kind) => {
                if let Some(layer) = self.selected.clone() {
                    self.add_part(&layer, &kind);
                }
            }
        }
    }

    /// Whether there are strokes that are selected with the tool that is used.
    fn selects(&mut self) -> bool {
        self.with_controls(1.0, 1.0, |_, _, cx, _| {
            let Some(effect) = cx.target.and_then(|t| t.effect(cx.scene, cx.frame)) else { return false };
            let split = |f: &studio_compiler::Field| f.id == SPLIT && matches!(f.kind, studio_compiler::FieldKind::Button { enabled: true, .. });
            cx.compiler.fields(&cx.usage(cx.scene, 1.0), &effect).iter().any(split)
        })
    }

    /// Moves the selected strokes to a new drawing on a layer of its own.
    fn split(&mut self) {
        self.player.pause();
        self.with_controls(1.0, 1.0, |controls, _, cx, out| {
            controls.change(cx, false, out, |with, effect| cx.compiler.field(with, effect, SPLIT, &studio_compiler::FieldInput::Pressed));
        });
    }

    /// Makes what is selected follow pegs, from this frame on.
    fn follow(&mut self, kind: &str, mut pegs: Vec<(&'static str, Value)>) {
        let node = self.effect_node();
        let Some(item) = node.as_ref().map(|n| n.id.clone()).or(self.selected.clone()) else { return };
        let Some(kind) = self.compiler.registry().newest(kind) else { return };
        let mut new = crate::search::new_node(kind, self.project.resolution, self.frame());
        let first = pegs.remove(0);
        new.params.extend(pegs.into_iter().map(|(name, v)| (name.to_string(), v)));
        match cmd::follow_peg(self.editor.scene(), &item, new, first.0, first.1) {
            Ok((change, id)) => {
                if self.apply(Ok::<_, String>(change)) {
                    self.select_node(id, node.and_then(|n| n.layer));
                }
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    /// The same for a path, which the user draws next.
    fn follow_path(&mut self) {
        let node = self.effect_node();
        let Some(item) = node.as_ref().map(|n| n.id.clone()).or(self.selected.clone()) else { return };
        let new = |kind: &str| self.compiler.registry().newest(kind).map(|k| crate::search::new_node(k, self.project.resolution, self.frame()));
        let (Some(follower), Some(path)) = (new(cmd::FOLLOW_PEG), new("core.pathPeg")) else { return };
        match cmd::follow_node(self.editor.scene(), &item, follower, "peg", path, "peg") {
            Ok((change, id)) => {
                if self.apply(Ok::<_, String>(change)) {
                    self.select_node(id, node.and_then(|n| n.layer));
                    self.moving = false;
                    self.say("Draw the path. Then give Progress keyframes to make it travel");
                }
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    /// Moves what is selected by a new peg, again and again.
    fn move_in_steps(&mut self, marks: bool) {
        let node = self.effect_node();
        let Some(item) = node.as_ref().map(|n| n.id.clone()).or(self.selected.clone()) else { return };
        let now = self.frame();
        let new = |kind: &str, frame: i32| self.compiler.registry().newest(kind).map(|k| crate::search::new_node(k, self.project.resolution, frame));
        // The mark on this frame counts right away, so that the peg shows what it does.
        let rest = if marks { (now - 1).max(0) } else { now };
        let (Some(step), Some(peg), Some(timing)) = (new(cmd::TIMED_TRANSFORM, rest), new(cmd::PEG, now), new(cmd::TIMING_MARKS, now)) else { return };
        match cmd::move_in_steps(self.editor.scene(), &item, step, peg, marks.then_some((timing, now))) {
            Ok((change, id)) => {
                if self.apply(Ok::<_, String>(change)) {
                    self.select_node(id, node.and_then(|n| n.layer));
                    self.moving = false;
                    self.say(if marks {
                        "Drag the handle to where one mark should move it. Timing Marks has a row on the timeline: select it, and click its diamond on other frames"
                    } else {
                        "Go to a frame with a later drawing, and drag the handle to say how far each one moves it"
                    });
                }
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    /// Reads color models that another program has changed.
    fn look_at_images(&mut self, now: f64) {
        if now - self.looked < LOOK {
            return;
        }
        self.looked = now;
        self.library.refresh();
        if self.images.refresh(&self.dir) {
            self.compiler.set_images(self.images.all().clone());
            self.thumbs.clear();
            self.version += 1;
        }
    }

    /// Lets the user add pictures, if a color picker asked for them.
    fn add_images(&mut self) {
        if !self.picker.take_wish() {
            return;
        }
        let files = rfd::FileDialog::new().set_title("Add color models").add_filter("PNG pictures", &["png"]).pick_files();
        let mut added = vec![];
        for file in files.unwrap_or_default() {
            match self.images.add(&self.dir, &file) {
                Ok(id) => added.push(id),
                Err(e) => self.say(e),
            }
        }
        self.compiler.set_images(self.images.all().clone());
        self.version += 1;
        self.picker.added(added);
    }

    fn insert_keys(&mut self) {
        let (scene, frame) = (self.editor.scene(), self.frame());
        let change = match self.target() {
            Some(target) => timeline::insert_keys(scene, self.compiler.registry(), target.effect(scene, frame), None),
            None => Err("Select an effect to add a keyframe".into()),
        };
        self.player.pause();
        self.apply(change);
    }
}

/// How long a new scene is, in frames.
pub const LENGTH: i32 = 48;

/// Makes a project with one empty scene in an empty folder.
fn create(dir: &Path) -> Result<(), String> {
    let mut files = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    if files.next().is_some() {
        return Err("Choose an empty folder for a new project.".into());
    }
    let name = dir.file_name().map_or("Untitled".into(), |n| n.to_string_lossy().into_owned());
    let mut project = Project::new(&name);
    let scene = Scene::new("Scene 1", LENGTH);
    project.scenes.push(scene.info.id.clone());
    store::save_scene(dir, &scene, None).map_err(|e| e.to_string())?;
    store::save_project(dir, &project).map_err(|e| e.to_string())
}

/// The same with one empty drawing.
#[cfg(test)]
fn create_drawn(dir: &Path) {
    create(dir).unwrap();
    let id = &store::load_project(dir).unwrap().value.scenes[0];
    let scene = store::load_scene(dir, id).unwrap().value;
    let drawn = scene.with(&cmd::add_drawing_layer(&scene, &Id::root(), "layer 1", 0).unwrap().0);
    store::save_scene(dir, &drawn, Some(&scene)).unwrap();
}

impl App {
    pub fn new(cc: &eframe::CreationContext, dir: Option<PathBuf>, side: pen::Shared) -> App {
        let gpu = cc.wgpu_render_state.as_ref().ok_or("The graphics card could not be started.".to_string()).map(|state| {
            let renderer = Renderer::with(state.adapter.get_info(), state.device.clone(), state.queue.clone());
            let display = Display::new(&renderer, state.target_format);
            Gpu { renderer, display }
        });
        theme::install(&cc.egui_ctx);
        side.borrow_mut().wakes(&cc.egui_ctx);
        let mut app = App { gpu, open: None, message: None, waiting: None, closing: false, prefs: Prefs::load(), saved_prefs: Prefs::load(), logo: None, start: Start::default(), side, dock: Dock::default(), plugins: plugins::installed(studio_plugins::folder()), tutorial: None };
        if let Some(file) = dir.as_ref().filter(|p| plugins::is_plugin(p)) {
            app.plugins.import(file);
        } else if let Some(dir) = dir {
            app.load(&cc.egui_ctx, &dir, 0);
        }
        app
    }

    fn load(&mut self, ctx: &egui::Context, dir: &Path, scene: usize) {
        match Open::load(dir, scene, self.plugins.registry()) {
            Ok(mut open) => {
                (open.graph.organize, open.graph.hide_inactive) = (self.prefs.organize, self.prefs.hide_inactive);
                (open.timeline.shows, open.timeline.onion) = (self.prefs.timeline, self.prefs.onion.clone());
                open.scrub = self.prefs.scrub;
                open.speech.program = self.prefs.rhubarb.clone();
                open.info = self.prefs.info;
                open.nodes.favorites = self.prefs.favorites.clone();
                open.brushes.kept = self.prefs.brushes.clone();
                open.picker.named.squares = self.prefs.color_squares;
                open.set_options(self.prefs.options.clone());
                let title = format!("{} - {} - {}", open.editor.scene().info.name, open.project.name, brand::NAME);
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
                let wake = ctx.clone();
                open.library.on_news(move || wake.request_repaint());
                self.prefs.recent.retain(|p| p != dir);
                self.prefs.recent.insert(0, dir.into());
                self.prefs.recent.truncate(6);
                (self.open, self.message) = (Some(open), None);
            }
            Err(e) => self.message = Some(format!("{} could not be opened.\n{e}", dir.display())),
        }
    }

    /// Does something that leaves the open scene, after asking about changes.
    fn leave(&mut self, ctx: &egui::Context, to: Leave) {
        if self.open.as_ref().is_some_and(Open::unsaved) {
            self.waiting = Some(to);
        } else {
            self.leave_now(ctx, to);
        }
    }

    fn leave_now(&mut self, ctx: &egui::Context, to: Leave) {
        match to {
            Leave::Close => {
                self.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Leave::Load(dir, scene) => self.load(ctx, &dir, scene),
            Leave::Choose => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Open a project folder").pick_folder() {
                    self.load(ctx, &dir, 0);
                }
            }
            Leave::New | Leave::Learn => {
                let learns = matches!(to, Leave::Learn);
                let title = if learns { "Choose an empty folder for the project of the tutorial" } else { "Choose an empty folder for the new project" };
                if let Some(dir) = rfd::FileDialog::new().set_title(title).pick_folder() {
                    match create(&dir) {
                        Ok(()) => {
                            self.load(ctx, &dir, 0);
                            self.tutorial = learns.then(|| Tutorial::new(&LESSONS[0]));
                            if let Some(open) = self.open.as_mut().filter(|_| !learns) {
                                open.say("New drawings have a Brush and a Fill. Add what this project needs to one, then right-click the picture > Use for new drawings");
                            }
                        }
                        Err(e) => self.message = Some(e),
                    }
                }
            }
        }
    }

    fn save(&mut self) -> bool {
        let Some(open) = &mut self.open else { return true };
        match open.save() {
            Ok(()) => {
                open.say("Saved");
                true
            }
            Err(e) => {
                self.message = Some(e);
                false
            }
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            brand::mark(ui, mark);
            ui.add_space(4.0);
            let shortcut = |ui: &Ui, keys| ui.ctx().format_shortcut(keys);
            ui.menu_button("File", |ui| {
                if ui.button("New project...").clicked() {
                    self.leave(ui.ctx(), Leave::New);
                }
                if ui.button("Open project...").clicked() {
                    self.leave(ui.ctx(), Leave::Choose);
                }
                let again = self.open.as_ref().map(|o| Leave::Load(o.dir.clone(), o.scene_index));
                if ui.add_enabled(again.is_some(), egui::Button::new("Reload")).clicked()
                    && let Some(again) = again
                {
                    self.leave(ui.ctx(), again);
                }
                ui.separator();
                let save = egui::Button::new("Save").shortcut_text(shortcut(ui, &SAVE));
                if ui.add_enabled(self.open.as_ref().is_some_and(Open::unsaved), save).clicked() {
                    self.save();
                }
                ui.separator();
                ui.add_enabled_ui(self.open.is_some(), |ui| {
                    ui.menu_button("Import", |ui| {
                        let Some(open) = &mut self.open else { return };
                        if let Some(what) = imports::menu(ui, &mut open.imports.refer) {
                            open.import(what, open.layer().ok(), open.frame());
                        }
                    });
                });
                let render = egui::Button::new("Render...").shortcut_text(shortcut(ui, &RENDER));
                if ui.add_enabled(self.open.is_some(), render).clicked()
                    && let Some(open) = &mut self.open
                {
                    open.render.show = true;
                }
                ui.separator();
                if ui.button("Plugins...").on_hover_text("Add nodes that others have made, and turn them on and off").clicked() {
                    self.plugins.show = true;
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    self.leave(ui.ctx(), Leave::Close);
                }
            });
            let Some(open) = &mut self.open else { return };
            ui.menu_button("Edit", |ui| {
                for (redo, name, keys) in [(false, "Undo", &UNDO), (true, "Redo", &REDO)] {
                    let label = if redo { open.editor.redo_label() } else { open.editor.undo_label() };
                    let text = label.map_or(name.to_string(), |l| format!("{name}: {l}"));
                    let button = egui::Button::new(text).shortcut_text(shortcut(ui, keys));
                    if ui.add_enabled(label.is_some(), button).clicked() {
                        open.undo(redo);
                    }
                }
            });
            ui.menu_button("View", |ui| {
                if ui.add(egui::Button::new("Fit page").shortcut_text("F")).clicked() {
                    open.viewport.fit();
                }
                if ui.button("Fit timeline").clicked() {
                    open.timeline.fit();
                }
                ui.separator();
                if ui.button("Node groups and presets").on_hover_text("Groups of nodes to start from, such as what new drawings are made of").clicked() {
                    self.dock.open(self.prefs.workspaces.layout(), Panel::Groups);
                }
                ui.separator();
                ui.checkbox(&mut open.info, "Name of the drawing").on_hover_text("Show the selected node and the drawing on this frame over the picture");
                ui.checkbox(&mut open.timeline.onion.on, "Onion skin (O)").on_hover_text("Show other frames behind the drawings");
                let mut options = open.options.clone();
                for option in open.compiler.registry().view_options() {
                    let mut on = options.get(option.name).copied().unwrap_or(option.default);
                    if ui.checkbox(&mut on, option.label).on_hover_text(option.hint).clicked() {
                        options.insert(option.name.into(), on);
                    }
                }
                if options != open.options {
                    open.set_options(options);
                }
                ui.menu_button("Timeline", |ui| open.timeline.shows.menu(ui));
                ui.separator();
                ui.checkbox(&mut open.graph.organize, "Always organize the graph");
                ui.checkbox(&mut open.graph.hide_inactive, "Hide inactive things in the graph");
            });
            ui.menu_button("Window", |ui| self.dock.menu(ui, &mut self.prefs.workspaces, shortcut(ui, &GRAPH)));
            ui.menu_button("Help", |ui| {
                for lesson in LESSONS {
                    let button = ui.button(format!("Tutorial: {}", lesson.name));
                    if button.on_hover_text("Shows how, step by step, in the project that is open. It is best to start with an empty scene").clicked() {
                        self.tutorial = Some(Tutorial::new(lesson));
                    }
                }
            });
            theme::divider(ui);
            ui.weak(&open.project.name);
            ui.weak("/");
            open.scene_menu(ui);
            let unsaved = open.unsaved();
            let mut save = false;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = open.render.busy();
                let render = theme::button(ui, &theme::icons::RENDER, if busy { "Rendering..." } else { "Render" }, busy);
                if render.on_hover_text(if busy { "Show how far it is" } else { "Make a video or pictures (Ctrl+M)" }).clicked() {
                    open.render.show = true;
                }
                if unsaved {
                    save = theme::button(ui, &SAVE_ICON, "Save", false).on_hover_text("There are changes that aren't saved (Ctrl+S)").clicked();
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.0, theme::ACCENT);
                }
                let name = self.prefs.workspaces.current().name.clone();
                let list = ui.menu_button(name, |ui| self.dock.workspaces(ui, &mut self.prefs.workspaces));
                list.response.on_hover_text("The workspace, which is where the panels are");
                ui.weak("Workspace");
            });
            if save {
                self.save();
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        self.dock.dialogs(ctx, &mut self.prefs.workspaces);
        if let Some(to) = self.waiting.clone() {
            let answer = theme::modal(egui::Id::unique("unsaved")).show(ctx, |ui| {
                ui.label("This scene has changes that aren't saved.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let save = theme::main_button(ui, "Save").clicked().then_some(0);
                    let others = ["Don't save", "Cancel"].into_iter().position(|c| ui.button(c).clicked());
                    save.or(others.map(|i| i + 1))
                })
                .inner
            });
            let go = match answer.inner {
                Some(0) => self.save(),
                Some(1) => true,
                Some(_) => false,
                None if answer.should_close() => false,
                None => return,
            };
            self.waiting = None;
            if go {
                self.leave_now(ctx, to);
            }
        }
        if let Some(message) = &self.message {
            let closed = theme::modal(egui::Id::unique("message")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(message);
                ui.add_space(8.0);
                ui.button("OK").clicked()
            });
            if closed.inner || closed.should_close() {
                self.message = None;
            }
        }
    }
}

impl App {
    /// What shows without a project.
    fn welcome(&mut self, ui: &mut Ui) {
        const WIDTH: f32 = 380.0;
        const EDGE: f32 = 12.0;
        let recent: Vec<PathBuf> = self.prefs.recent.iter().filter(|p| p.join("project.json").is_file()).cloned().collect();
        // In a low window, first the logo is smaller, then the list scrolls.
        let room = ui.max_rect().shrink(EDGE);
        let list = if recent.is_empty() { 0.0 } else { 38.0 + 45.0 * recent.len() as f32 };
        let logo_height = (room.height() - 90.0 - list).clamp(80.0, 140.0);
        let height = (logo_height + 90.0 + list).min(room.height());
        let place = Rect::from_center_size(room.center(), vec2(WIDTH, height));
        self.start.background(ui);
        let mut to = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
            let logo = self.logo.get_or_insert_with(|| brand::logo(ui.ctx()));
            let size = logo.resolution_vec2() * (logo_height / logo.resolution_vec2().y);
            ui.add(egui::Image::new(&*logo).fit_to_exact_size(size).alt_text(brand::NAME));
            ui.add_space(8.0);
            ui.weak(brand::TAGLINE);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if theme::main_button(ui, "New project...").clicked() {
                    to = Some(Leave::New);
                }
                if ui.button("Open project...").clicked() {
                    to = Some(Leave::Choose);
                }
                // For someone new, it stands out until it was finished once.
                let learn = if self.prefs.learned { ui.button("Tutorial...") } else { theme::main_button(ui, "Tutorial...") };
                if learn.on_hover_text("Set up a drawing and draw something, step by step, in a project of its own").clicked() {
                    to = Some(Leave::Learn);
                }
                if ui.button("Plugins...").clicked() {
                    self.plugins.show = true;
                }
            });
            if recent.is_empty() {
                return;
            }
            ui.add_space(22.0 + EDGE);
            // Something moves behind this, so the names need a back.
            let back = Rect::from_min_max(ui.cursor().min, place.max).expand(EDGE);
            ui.painter().rect_filled(back, 12.0, theme::PANEL);
            theme::title(ui, "Recent");
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for dir in recent {
                    let (rect, entry) = ui.allocate_exact_size(vec2(WIDTH, 40.0), Sense::click());
                    let name = dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                    entry.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                    theme::paint_button(ui, rect, &entry, false);
                    let painter = ui.painter_at(rect);
                    painter.text(rect.min + vec2(10.0, 6.0), egui::Align2::LEFT_TOP, name, theme::bold(12.5), theme::STRONG);
                    painter.text(rect.min + vec2(10.0, 22.0), egui::Align2::LEFT_TOP, dir.display(), egui::FontId::proportional(10.5), theme::WEAK);
                    if entry.clicked() {
                        to = Some(Leave::Load(dir, 0));
                    }
                }
            });
        });
        if let Some(to) = to {
            self.leave_now(&ui.ctx().clone(), to);
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.side.borrow_mut().add_to(input, ctx.pixels_per_point(), ctx.input(|i| i.modifiers));
        window::resize(ctx, input);
        // Whatever else is dropped goes to the open project.
        let (new, others): (Vec<_>, Vec<_>) = std::mem::take(&mut input.dropped_files).into_iter().partition(|f| plugins::is_plugin(f.path()));
        input.dropped_files = others;
        if let Some(file) = new.first() {
            self.plugins.import(file.path());
        }
        if let Some(open) = &mut self.open
            && open.graph.has_keys()
            && ctx.memory(|m| m.focused().is_none())
        {
            open.graph.take_tab(input);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if ui.input(|i| i.viewport().close_requested()) && !self.closing && self.open.as_ref().is_some_and(Open::unsaved) {
            ui.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.waiting = Some(Leave::Close);
        }
        let frame = theme::bar().fill(theme::PANEL);
        egui::Panel::top("menu").exact_size(window::HEIGHT).frame(frame).show(ui, |ui| {
            let bar = ui.max_rect() + frame.inner_margin;
            window::title_bar(ui, bar);
            let mut rest = ui.max_rect();
            rest.max.x -= window::BUTTONS;
            ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| self.menu(ui));
            window::buttons(ui, bar);
        });
        let asking = self.message.is_some() || self.waiting.is_some();
        self.dialogs(ui.ctx());
        if !asking && ui.input_mut(|i| i.consume_shortcut(&SAVE)) {
            self.save();
        }
        if !asking && ui.input_mut(|i| i.consume_shortcut(&RENDER))
            && let Some(open) = &mut self.open
        {
            open.render.show = true;
        }
        if !asking && ui.input_mut(|i| i.consume_shortcut(&GRAPH)) {
            self.dock.toggle(self.prefs.workspaces.layout(), Panel::Graph);
        }
        if let Some(open) = &self.open {
            (self.prefs.organize, self.prefs.hide_inactive) = (open.graph.organize, open.graph.hide_inactive);
            (self.prefs.timeline, self.prefs.onion, self.prefs.options) = (open.timeline.shows, open.timeline.onion.clone(), open.options.clone());
            self.prefs.scrub = open.scrub;
            self.prefs.info = open.info;
            self.prefs.color_squares = open.picker.named.squares;
            if self.prefs.favorites != open.nodes.favorites {
                self.prefs.favorites = open.nodes.favorites.clone();
            }
            if self.prefs.brushes != open.brushes.kept {
                self.prefs.brushes = open.brushes.kept.clone();
            }
            if open.speech.program.is_some() {
                self.prefs.rhubarb = open.speech.program.clone();
            }
        }
        // Not for every step of moving or resizing a panel.
        if self.prefs != self.saved_prefs && !ui.input(|i| i.pointer.any_down()) {
            self.prefs.save();
            self.saved_prefs = self.prefs.clone();
        }
        let Some(open) = &mut self.open else {
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(theme::DEEP)).show(ui, |ui| self.welcome(ui));
            let now = ui.input(|i| i.time);
            self.plugins.ui(ui, None, now);
            window::resize_cursor(ui.ctx());
            return;
        };

        if open.picker.presets != open.brushes.kept.own {
            open.picker.presets = open.brushes.kept.own.clone();
        }
        let now = ui.input(|i| i.time);
        // A stroke belongs to the frame it started on.
        if !asking && !open.controls.holding() {
            open.keys(ui, now);
        }
        open.space(ui, now, asking);
        open.player.update(now);
        open.look_at_images(now);
        open.look_at_media(ui);
        open.hear(ui, now);
        egui::Panel::bottom("status").frame(theme::bar().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(12, 3))).show(ui, |ui| open.status(ui, &self.gpu, now));
        let editing = open.presets.is_open();
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let layout = self.prefs.workspaces.layout();
            open.showing = (layout.shows(Panel::Graph), layout.shows(Panel::Timeline));
            open.docked = layout.shows(Panel::Properties);
            self.dock.show(ui, layout, &mut |ui, panel| {
                tutorial::mark(ui, panel.name(), ui.max_rect());
                match panel {
                    Panel::Picture => open.view(ui, &mut self.gpu, now),
                    Panel::Tools => open.tools(ui),
                    Panel::Playback => open.transport(ui, now),
                    Panel::Timeline => open.timeline(ui),
                    Panel::Graph => open.graph(ui),
                    Panel::Color => open.color(ui),
                    Panel::Brushes => open.brush_library(ui),
                    Panel::Functions => open.function_editor(ui),
                    Panel::Library => {
                        if let Some(item) = open.nodes.ui(ui, open.compiler.registry()) {
                            open.want(item);
                        }
                    }
                    Panel::Groups => open.groups_panel(ui),
                    Panel::Properties => open.properties(ui),
                    Panel::Exposure => open.x_sheet(ui),
                    Panel::Drawings => open.drawings(ui),
                    Panel::Notes => open.notes(ui),
                    Panel::History => open.history(ui),
                }
            });
            if !layout.shows(Panel::Graph) {
                open.graph.hide();
            }
            if !layout.shows(Panel::Functions) {
                open.functions.hide();
            }
            // For something from the library that no panel has taken.
            if ui.input(|i| i.pointer.any_released()) {
                egui::DragAndDrop::clear_payload(ui.ctx());
            }
        });
        if let Some(lesson) = &mut self.tutorial {
            let out = lesson.show(ui, open);
            for panel in out.panels.iter().filter(|p| !self.prefs.workspaces.current().layout.shows(**p)).copied().collect::<Vec<_>>() {
                self.dock.open(self.prefs.workspaces.layout(), panel);
            }
            self.prefs.learned |= out.finished;
            if out.closed {
                self.tutorial = None;
            }
        }
        open.preset_windows(ui);
        // A preset is changed in the graph.
        if open.presets.is_open() && !editing || std::mem::take(&mut open.wants_graph) {
            self.dock.open(self.prefs.workspaces.layout(), Panel::Graph);
        }
        if std::mem::take(&mut open.wants_brushes) {
            self.dock.open(self.prefs.workspaces.layout(), Panel::Brushes);
        }
        open.scene_windows(ui);
        open.render_window(ui);
        self.plugins.ui(ui, Some(open), now);
        open.speech_window(ui);
        open.change_colors(ui);
        open.picker.tidy();
        open.thumbs.tidy();
        open.add_images();
        if let Some(wait) = open.player.next_change(ui.input(|i| i.time)) {
            ui.request_repaint_after(wait);
        }
        window::resize_cursor(ui.ctx());
    }
}

impl Open {
    /// Lets the user pick sound files for the timeline.
    pub fn choose_sounds(&mut self, layer: Option<Id>, frame: i32) {
        let files = rfd::FileDialog::new().set_title("Import sounds").add_filter("Sounds", KINDS).pick_files();
        self.import_sounds(&files.unwrap_or_default(), layer, frame);
    }

    /// They come one after the other, since a layer has one sound at a time.
    pub fn import_sounds(&mut self, files: &[PathBuf], layer: Option<Id>, frame: i32) {
        for file in files {
            if let Err(e) = self.sounds.import(file, !self.imports.refer, layer.clone(), frame) {
                self.say(e);
            }
        }
        // What was tried before may work now.
        self.audio.retry();
    }

    /// Reads sound files, and plays what belongs to the picture.
    fn hear(&mut self, ui: &Ui, now: f64) {
        let dropped = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>());
        if !dropped.is_empty() {
            self.import_dropped(dropped);
        }
        let scene = self.editor.scene().clone();
        let files = scene.layers.values().flat_map(|l| &l.sounds).map(|s| s.file.clone()).chain(self.sounds.wanted());
        for file in files.collect::<Vec<_>>() {
            let ctx = ui.ctx().clone();
            self.sounds.need(&file, move || ctx.request_repaint());
        }
        self.sounds.collect();
        for (wish, audio) in self.sounds.placeable() {
            match audio {
                Ok(audio) => self.place_sound(&wish, &audio),
                Err(e) => self.say(e),
            }
        }
        let state = (self.version, self.sounds.version);
        if self.heard != state {
            self.heard = state;
            let scene = self.editor.scene();
            let bypassed = self.graph.bypassed_rows(scene);
            let muted = |id: &Id| {
                let mut at = Some(id.clone());
                while let Some(id) = at {
                    if bypassed.contains(&id) {
                        return true;
                    }
                    at = cmd::parent(scene, &id);
                }
                false
            };
            let track = studio_sound::Track::new(scene, self.project.frame_rate, |file| self.sounds.get(file), muted);
            self.audio.set_track(track);
        }
        let frame = self.player.frame();
        if let Some(at) = self.player.position(now) {
            self.audio.play(at / self.player.rate(), f64::from(self.player.length()) / self.player.rate());
        } else {
            self.audio.stop();
            if frame != self.scrubbed && self.scrub {
                self.audio.scrub(f64::from(frame) / self.player.rate(), 1.0 / self.player.rate());
            }
        }
        self.scrubbed = frame;
        if let Some(news) = self.audio.news() {
            self.say(news);
        }
    }

    /// Puts a sound that was imported on its layer, or on a new one if there
    /// already is another sound.
    fn place_sound(&mut self, wish: &crate::sounds::Wish, audio: &studio_sound::Audio) {
        let length = studio_sound::length_in_frames(audio, self.project.frame_rate);
        let sound = studio_model::Sound::new(&wish.name, &wish.file, wish.frame.max(0), length);
        let scene = self.editor.scene();
        let own = wish.layer.as_ref().and_then(|layer| cmd::add_sound(scene, layer, sound.clone()).ok());
        let change = match own {
            Some(change) => Ok(change),
            None => {
                let (parent, place) = timeline::above(scene, wish.layer.as_ref().or(self.selected.as_ref()));
                let layer = cmd::add_layer(scene, &parent, &wish.name).and_then(|new| timeline::placed(scene, new, place));
                layer.and_then(|(t, id)| t.then(scene, |s| cmd::add_sound(s, &id, sound))).map(|t| Transaction { label: "Add sound".into(), ..t })
            }
        };
        if self.apply(change) && wish.frame.saturating_add(length) > self.editor.scene().info.length {
            self.say(format!("\"{}\" is longer than the scene. Only what is within the scene is heard", wish.name));
        }
    }

    fn keys(&mut self, ui: &Ui, now: f64) {
        // A button or menu that has the keyboard uses these keys itself.
        if ui.memory(|m| m.focused().is_some()) {
            return;
        }
        let shortcut = |keys: &KeyboardShortcut| ui.input_mut(|i| i.consume_shortcut(keys));
        // Redo first, because undo's keys are part of it.
        // While a preset is being changed, it has its own undo.
        if shortcut(&REDO) || shortcut(&REDO_TOO) {
            if !self.presets.undo(true) {
                self.undo(true);
            }
        } else if shortcut(&UNDO) && !self.presets.undo(false) {
            self.undo(false);
        }
        // These come before the graph's Ctrl+G, which is part of one.
        for what in [NewRow::Layer, NewRow::Group] {
            if shortcut(&what.keys()) {
                self.new_row(what, self.around());
            }
        }
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        // Holding a key repeats it, which only counts for sizes.
        let first = |key| ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: k, pressed: true, repeat: false, .. } if *k == key)));
        let starts = first(Key::Space);
        if pressed(Key::Space) && starts {
            self.space = Some(Space { since: now, used: false });
        }
        for (key, to) in [(Key::OpenBracket, Resize::Smaller), (Key::CloseBracket, Resize::Larger)] {
            for _ in 0..ui.input_mut(|i| i.count_and_consume_key(Modifiers::NONE, key)) {
                self.resize(to);
            }
        }
        if pressed(Key::ArrowLeft) {
            self.player.step(-1);
        }
        if pressed(Key::ArrowRight) {
            self.player.step(1);
        }
        if pressed(Key::End) {
            self.player.seek(i32::MAX);
        }
        if pressed(Key::I) {
            self.insert_keys();
        }
        // These mean something else in the graph and the Function Editor.
        if self.graph.has_keys() || self.functions.has_keys() {
            return;
        }
        if pressed(Key::Home) {
            self.player.seek(0);
        }
        if pressed(Key::F) {
            self.viewport.fit();
        }
        if pressed(Key::H) {
            self.moving = !self.moving;
        }
        if pressed(Key::O) {
            self.timeline.onion.on = !self.timeline.onion.on;
        }
        if pressed(Key::N) {
            self.new_drawing();
        }
        // Whatever is left can be the letter of a tool.
        let letters: Vec<char> = ui.input(|i| {
            let plain = |e: &egui::Event| match e {
                egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none() => {
                    let mut name = key.name().chars();
                    name.next().filter(|c| c.is_ascii_uppercase() && name.next().is_none())
                }
                _ => None,
            };
            i.events.iter().filter_map(plain).collect()
        });
        for letter in letters {
            if !self.go_back(letter) {
                self.tool_key(letter);
            }
        }
    }

    /// Plays or pauses when the space bar is released, unless it was held to
    /// move the view.
    fn space(&mut self, ui: &Ui, now: f64, asking: bool) {
        let Some(space) = &mut self.space else { return };
        let (down, pressing, focused) = ui.input(|i| (i.key_down(Key::Space), i.pointer.any_down() || i.pointer.any_pressed(), i.focused));
        space.used |= pressing;
        if !down || asking {
            let tap = !space.used && now - space.since < TAP && focused && !asking;
            self.space = None;
            if tap {
                self.toggle(now);
            }
        }
    }

    fn toggle(&mut self, now: f64) {
        if self.player.playing() {
            self.player.pause();
        } else {
            self.shown.clear();
            self.player.play(now);
        }
    }

    /// The tools of the selected node, and their settings.
    fn tools(&mut self, ui: &mut Ui) {
        self.choose_tool();
        let home = self.home();
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            if tool_button(ui, &icons::ADJUST, "Move view", self.moving)
                .on_hover_text("Move view (H)\nDrag to move the view. With any tool, hold the space bar and drag, or use the middle button")
                .clicked()
            {
                self.moving = !self.moving;
            }
            theme::divider(ui);
            if let Some(Home { key, kind: id, version, params }) = &home {
                let mut values = self.tool_values.get(key).cloned().unwrap_or_default();
                let moving = self.moving;
                let picked = self.with_controls(1.0, 1.0, |controls, picker, cx, out| {
                    let Some(kind) = cx.compiler.registry().get(id, *version) else { return false };
                    let color = match (kind.role(), kind.in_drawing()) {
                        (_, true) | (Role::Source, _) => theme::DRAWING,
                        (Role::Value, _) => theme::GROUP,
                        _ => theme::EFFECT,
                    };
                    theme::chip(ui, kind.title(params), color).on_hover_text("The selected node. Right-click the picture to select another one");
                    ui.add_space(4.0);
                    controls.toolbar(ui, picker, cx, kind, moving, &mut values, out)
                });
                self.moving &= !picked;
                if let Some(kind) = self.compiler.registry().get(id, *version)
                    && let Some(tool) = self.controls.tool().filter(|t| !t.more.is_empty() && !moving)
                {
                    let (name, changed) = self.brushes.name(key, kind, tool, &values);
                    let text = if changed { format!("{name}*") } else { name };
                    self.wants_brushes |= ui.button(text).on_hover_text("The brush. Click for all brushes and their settings").clicked();
                }
                self.tool_values.insert(key.clone(), values);
                if self.compiler.registry().get(id, *version).is_some_and(|k| !k.files().is_empty()) {
                    theme::divider(ui);
                    imports::refer(ui, &mut self.imports.refer);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.pressure(ui));
        });
    }

    /// The brushes of the selected node, or else those for strokes.
    fn brush_library(&mut self, ui: &mut Ui) {
        self.choose_tool();
        let has = |home: &Home| self.compiler.registry().get(&home.kind, home.version).is_some_and(|k| !k.presets().is_empty());
        let own = self.home().filter(has);
        let home = own.clone().unwrap_or_else(|| self.brush_home());
        self.start_values(&home);
        let mut values = self.tool_values.remove(&home.key).unwrap_or_default();
        let Some(kind) = self.compiler.registry().get(&home.kind, home.version) else { return };
        let out = self.brushes.ui(ui, &home.key, kind, &mut values);
        self.tool_values.insert(home.key, values);
        if let Some(tool) = out.tool {
            // Picking a brush means drawing with it, unless something with
            // another purpose is in use that brushes matter for as well.
            let key = kind.tools().iter().find(|t| t.name == tool).and_then(|t| kind.interact().tool_key(&home.params, t));
            let uses = self.controls.tool().is_some_and(|t| own.is_some() && !t.returns && t.name != tool && t.settings.iter().any(|s| s.name == "color"));
            if let Some(key) = key.filter(|_| !uses) {
                self.tool_key(key);
            }
            self.moving = false;
        }
        if let Some(text) = out.say {
            self.say(text);
        }
    }

    /// The color of the tool in use, or else of another one of the same node, or
    /// else of the brush.
    pub fn color(&mut self, ui: &mut Ui) {
        let tool = self.controls.tool().map(|t| t.name);
        let own = self.home().map(|home| (home, tool));
        let found = own.into_iter().chain([(self.brush_home(), None)]).find_map(|(home, tool)| {
            let tools = self.compiler.registry().get(&home.kind, home.version)?.tools();
            let mut order = tools.iter().filter(|t| Some(t.name) == tool).chain(tools);
            let (label, setting) = order.find_map(|t| Some((t.label, t.settings.iter().find(|s| matches!(s.input, Input::Color { .. }))?)))?;
            Some((home, label, setting.name, setting.input))
        });
        let Some((home, label, name, Input::Color { default })) = found else { return };
        self.start_values(&home);
        let stored = self.tool_values.get(&home.key).and_then(|v| v.iter().find(|(key, _)| key == name));
        let color = stored.and_then(|(_, v)| Color::read(v.clone()).ok()).unwrap_or_else(|| studio_compiler::pickers::wheel(default));
        let new = egui::Frame::NONE.inner_margin(10).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.with_controls(1.0, 1.0, |_, picker, cx, _| {
                    let swatches = cx.compiler.swatches(cx.models);
                    ui.horizontal(|ui| {
                        picker.sample(ui, &color, &swatches, vec2(34.0, 18.0));
                        ui.strong(label);
                    });
                    picker.inline(ui, "tool", &color, &swatches)
                })
            }).inner
        });
        if let Some(new) = new.inner {
            let values = self.tool_values.entry(home.key).or_default();
            match values.iter_mut().find(|(key, _)| key == name) {
                Some(old) => old.1 = new.write(),
                None => values.push((name.into(), new.write())),
            }
        }
    }

    /// The color that the Brush draws with. It starts with a soft black.
    #[cfg(test)]
    pub fn brush_color(&self) -> Color {
        let value = self.tool_values[STROKE].iter().find(|(key, _)| key == "color").map(|(_, v)| v.clone());
        value.map_or_else(|| studio_compiler::pickers::wheel([0.01, 0.01, 0.02, 1.0]), |v| Color::read(v).unwrap())
    }

    fn pressure(&self, ui: &mut Ui) {
        let Some(pressure) = self.viewport.pressure() else {
            ui.weak("No pen pressure yet").on_hover_text(
                "This shows the pressure once a pen touches the picture.\n\
                 If it doesn't change, turn on \"Enable Windows Ink\" in the tablet's driver settings, \
                 then restart this program.",
            );
            return;
        };
        let (rect, _) = ui.allocate_exact_size(vec2(60.0, 10.0), Sense::hover());
        ui.painter().rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        let filled = Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * pressure, rect.bottom()));
        ui.painter().rect_filled(filled, 3.0, ui.visuals().selection.bg_fill);
        ui.label(format!("Pen {:>3.0}%", pressure * 100.0));
    }

    fn timeline(&mut self, ui: &mut Ui) {
        // The scene is a cheap copy, and the panel may change the real one.
        let scene = self.editor.scene().clone();
        let (target, bypassed) = (self.target(), self.graph.bypassed_rows(&scene));
        let look = timeline::Look {
            scene: &scene,
            compiler: &self.compiler,
            registry: self.compiler.registry(),
            selected: self.selected.as_ref(),
            within: self.within.as_ref().filter(|g| scene.groups.contains_key(*g)),
            node: target.as_ref().map(|t| &t.id),
            bypassed: &bypassed,
            page: self.project.resolution,
            sounds: &self.sounds,
            rate: self.project.frame_rate,
            refers: self.imports.refer,
        };
        for action in self.timeline.ui(ui, look, &mut self.player) {
            match action {
                Action::Select(id) => {
                    self.graph.picked(&scene, &id);
                    self.select_row(id);
                }
                Action::Change(change) => {
                    if self.apply(change) {
                        self.hint = None;
                    }
                }
                Action::Part { layer, kind } => {
                    self.add_part(&layer, &kind);
                }
                Action::Inside { layer, node } => {
                    let scene = self.editor.scene();
                    let within = scene.group_of(&node).filter(|g| scene.placed_with(g).is_some()).cloned();
                    self.go_inside(layer, node);
                    self.within = within;
                }
                Action::New { what, above } => self.new_row(what, above),
                Action::Import { what, layer, frame } => self.import(what, layer, frame),
                Action::Refer(on) => self.imports.refer = on,
                Action::Say(text) => self.say(text),
            }
        }
    }

    /// The same for a click on a row, which starts with the strokes of a drawing.
    pub fn select_row(&mut self, id: Id) {
        self.select(id);
        self.start_part();
        self.list_selected();
    }

    /// Selects a layer or group, if it exists. An added one won't if adding it failed.
    fn select(&mut self, id: Id) {
        self.within = None;
        let scene = self.editor.scene();
        if (scene.layers.contains_key(&id) || scene.groups.contains_key(&id)) && self.selected.as_ref() != Some(&id) {
            self.selected = Some(id);
            self.start_part();
            self.list_selected();
        }
    }

    fn selection(&self) -> [Option<Id>; 2] {
        [self.selected.clone(), self.node.clone()]
    }

    /// Shows what is tagged in what was just selected, if that is a group.
    fn list_selected(&mut self) {
        let group = self.selected.clone().filter(|id| self.editor.scene().groups.contains_key(id));
        self.listed = group.map(|g| (g, self.selection()));
    }

    /// The group whose tagged nodes show over the picture: the selected one. For a
    /// drawing, also its layer.
    pub fn listed(&self) -> Option<(Id, Option<Id>)> {
        let scene = self.editor.scene();
        if let Some((group, when)) = &self.listed
            && *when == self.selection()
            && scene.groups.contains_key(group)
        {
            return Some((group.clone(), None));
        }
        let layer = self.selected.as_ref().filter(|l| scene.layers.contains_key(*l))?;
        let on = scene.placed_on(layer);
        let group = graph::shown(scene, layer, self.frame()).or(on.first().copied()).filter(|g| scene.groups.contains_key(*g))?;
        let inside = self.node.as_ref().is_none_or(|n| on.iter().any(|g| scene.holds(g, n)));
        inside.then(|| (group.clone(), Some(layer.clone())))
    }

    /// Picks something that is in a listed group, which stays unless that is
    /// a group too.
    fn pick_in(&mut self, group: Option<Id>, pick: Pick) {
        if let (Some(group), Pick::Node(_, None)) = (&group, &pick) {
            // It has no row of its own.
            self.select(group.clone());
        }
        self.pick(pick);
        if let Some(group) = group.filter(|_| self.listed().is_none()) {
            self.listed = Some((group, self.selection()));
        }
    }

    /// The list of what is tagged in the selected group.
    fn show_tagged(&mut self, ui: &Ui, scene: &Scene) {
        self.list_rect = Rect::NOTHING;
        let view = self.viewport.rect();
        let Some((group, layer)) = self.listed().filter(|_| view.width() >= 160.0 && view.height() >= 100.0) else { return };
        let nodes = menu::tagged(scene, self.compiler.registry(), &group, layer.as_ref());
        let row = layer.as_ref().unwrap_or(&group);
        let up = cmd::parent(scene, row).filter(|g| *g != Id::root());
        let selected = menu::Selected { row: self.selected.as_ref(), part: &self.part, node: self.node.as_ref() };
        let is_group = |id: &Id| scene.groups.contains_key(id) || scene.placed_on(id).iter().any(|p| scene.groups.contains_key(*p));
        let state = |pick: &Pick| (menu::is_selected(pick, selected), matches!(pick, Pick::Row(id) if is_group(id)));
        let name = up.as_ref().map(|id| menu::title(scene, id));
        let (answer, rect) = tags::list(ui, view, &menu::title(scene, row), name.as_deref(), &nodes, state);
        self.list_rect = rect;
        match answer {
            Some(tags::Answer::Up) => self.pick(Pick::Row(up.expect("there is a button for it"))),
            Some(tags::Answer::Picked(i)) => self.pick_in(Some(group).filter(|_| layer.is_none()), nodes[i].1.clone()),
            None => return,
        }
        ui.ctx().request_repaint();
    }

    fn graph(&mut self, ui: &mut Ui) {
        if self.presets.is_open() {
            return self.preset_graph(ui);
        }
        let scene = self.editor.scene().clone();
        let look = graph::Look {
            scene: &scene,
            registry: self.compiler.registry(),
            swatches: self.compiler.swatches(&self.project.color_models),
            frame: self.frame(),
            layer: self.selected.as_ref(),
            hint: self.hint.as_ref().map(|h| h.0.as_str()),
        };
        for action in self.graph.ui(ui, look, &mut self.picker) {
            match action {
                graph::Action::Change(change) => {
                    if self.apply(change) {
                        self.hint = None;
                    }
                }
                graph::Action::Layer(id) => self.select(id),
                graph::Action::Node(id) => {
                    let drawn = id.as_ref().and_then(|id| scene.nodes.get(id)).filter(|n| n.drawing.is_some());
                    // The graph also reports what was selected elsewhere.
                    let same = id.as_ref().is_none_or(|id| scene.layer_of(id).is_some_and(|l| self.selected.as_ref() == Some(l)));
                    let kept = self.listed.take().filter(|(_, when)| same && *when == self.selection());
                    let cleared = id.is_none();
                    match drawn {
                        Some(node) => (self.part, self.node) = (node.part(), None),
                        None => self.node = id,
                    }
                    match kept {
                        Some((group, _)) => self.listed = Some((group, self.selection())),
                        None if cleared => self.list_selected(),
                        None => {}
                    }
                }
                graph::Action::SavePreset(id) => self.name_preset(&id),
                graph::Action::Bypass => {
                    self.compiler.set_bypassed(self.graph.bypassed.clone());
                    self.changed();
                }
                graph::Action::Say(text) => self.say(text),
            }
        }
    }

    fn transport(&mut self, ui: &mut Ui, now: f64) {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            // In a narrow window, the icons have to do.
            let wide = ui.available_width() > 1130.0;
            let word = |word: &'static str| if wide { word } else { "" };
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, "|<", "First frame (Home)", false) {
                self.player.seek(0);
            }
            if icon_button(ui, "<|", "Previous frame (Left)", false) {
                self.player.step(-1);
            }
            let (icon, hint) = if self.player.playing() { ("||", "Pause (Space)") } else { (">", "Play (Space)") };
            if icon_button(ui, icon, hint, true) {
                self.toggle(now);
            }
            if icon_button(ui, "|>", "Next frame (Right)", false) {
                self.player.step(1);
            }
            if icon_button(ui, ">|", "Last frame (End)", false) {
                self.player.seek(i32::MAX);
            }
            ui.spacing_mut().item_spacing.x = 7.0;
            ui.add_space(6.0);
            // The digits have one width, so that nothing moves while playing.
            let now_at = egui::RichText::new(format!("{:>4}", self.player.frame() + 1)).monospace().size(16.0).color(theme::STRONG);
            ui.label(now_at).on_hover_text(self.clock());
            ui.weak("/");
            let mut length = self.player.length();
            let field = egui::DragValue::new(&mut length).range(1..=100_000).speed(0.2).update_while_editing(false);
            let field = ui.add(field).on_hover_text("The length of the scene, in frames");
            if length != self.player.length() {
                let change = cmd::set_length(self.editor.scene(), length);
                self.apply(change.map(|t| if field.dragged() { t.merged(&Id::parse("length").expect("a valid ID")) } else { t }));
            }
            ui.add_space(8.0);
            let rate = (self.player.rate() * 100.0).round() / 100.0;
            match self.speed(now) {
                Some(speed) => ui.weak(format!("{speed:.1} of {rate} fps")),
                None => ui.weak(format!("{rate} fps")),
            };
            let scene = self.editor.scene();
            if crate::graph::holds(self.compiler.registry(), scene) {
                let (frame, now) = (self.frame(), self.player.frame());
                let text = if frame == now { String::new() } else { format!("draws on {}", frame + 1) };
                // One width, so that nothing moves while playing.
                ui.add_sized([84.0, 18.0], egui::Label::new(egui::RichText::new(text).weak()))
                    .on_hover_text("A Hold keeps showing an earlier frame of what is selected, so tools and keyframes change that one");
            }
            theme::divider(ui);
            self.onion_controls(ui);
            theme::divider(ui);
            for (what, hint) in [(NewRow::Layer, "Add an empty layer above the selected one"), (NewRow::Group, "Add an empty group above the selected layer, or in the selected group")] {
                let hint = format!("{} ({})\n{hint}", what.label(), ui.ctx().format_shortcut(&what.keys()));
                if theme::button(ui, what.icon(), word(what.label()), false).on_hover_text(hint).clicked() {
                    self.new_row(what, self.around());
                }
            }
            let place = theme::button(ui, &theme::icons::PLACE, word("Place node"), false).on_hover_text("Place node\nPut a block on this frame with a node or drawing that is already there (Shift+P)");
            if place.clicked() {
                self.timeline.place(place.rect.left_bottom());
            }
            theme::divider(ui);
            let auto = theme::button(ui, &theme::icons::NEW_CEL, word("Auto-create"), self.auto_create);
            if auto.on_hover_text("Auto-create\nDrawing on a held or empty frame starts a new drawing there, instead of changing the held one").clicked() {
                self.auto_create = !self.auto_create;
            }
            let scrub = theme::button(ui, &theme::icons::SCRUB, word("Scrub sound"), self.scrub);
            if scrub.on_hover_text("Scrub sound\nHear the sound of a frame when moving to it on the timeline").clicked() {
                self.scrub = !self.scrub;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Fit").on_hover_text("Fit the page in view (F)").clicked() {
                    self.viewport.fit();
                }
                ui.weak(format!("{:.0}%", self.viewport.zoom() * 100.0));
            });
        });
    }

    fn onion_controls(&mut self, ui: &mut Ui) {
        let onion = &mut self.timeline.onion;
        if theme::button(ui, &icons::ONION, "Onion skin", onion.on).on_hover_text("Onion skin (O)\nShow other frames behind the drawings").clicked() {
            onion.on = !onion.on;
        }
        if !onion.on {
            return;
        }
        let which = if onion.only_layer { "This layer" } else { "All layers" };
        if ui.button(which).on_hover_text("Whether the onion skin has only the selected layer, or every layer that is included on the timeline").clicked() {
            onion.only_layer = !onion.only_layer;
        }
        let stay = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::new("...").config(stay).ui(ui, |ui| {
            ui.set_min_width(200.0);
            egui::Grid::new("onion").num_columns(2).show(ui, |ui| {
                let mut counts = onion.counts();
                for (i, name) in ["Before", "After"].into_iter().enumerate() {
                    ui.label(name);
                    ui.horizontal(|ui| {
                        let most = crate::onion::FAR;
                        if ui.add(egui::DragValue::new(&mut counts[i]).range(0..=most).speed(0.05)).on_hover_text("How many pictures show").changed() {
                            onion.set_counts(counts);
                        }
                        ui.color_edit_button_srgb(if i == 0 { &mut onion.before } else { &mut onion.after });
                    });
                    ui.end_row();
                }
                ui.label("Opacity");
                ui.add(egui::Slider::new(&mut onion.opacity, 5.0..=100.0).fixed_decimals(0).suffix("%"));
                ui.end_row();
            });
        });
    }

    /// Frames actually shown per second, over the last second or two.
    fn speed(&self, now: f64) -> Option<f64> {
        let first = *self.shown.front()?;
        (self.player.playing() && now - first > 0.5).then(|| (self.shown.len() - 1) as f64 / (self.shown.back().unwrap() - first))
    }

    fn view(&mut self, ui: &mut Ui, gpu: &mut Result<Gpu, String>, now: f64) {
        self.choose_tool();
        let scene = self.editor.scene().clone();
        let (pixel, point) = (1.0 / self.viewport.zoom(), ui.pixels_per_point() / self.viewport.zoom());
        // The handles come first, since they decide what a press is for.
        let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|p| ui.ctx().layer_id_at(*p).is_none_or(|l| l == ui.layer_id()));
        // With the space bar held, even a handle is only something to drag past.
        let holding = self.space.is_some() && !self.controls.holding();
        let moving = self.moving || holding;
        let at = pointer.filter(|_| !holding).map(|p| (p, self.viewport.in_picture(ui, p)));
        let (place, screen) = (ui.pixels_per_point(), self.viewport.place());
        let playing = self.player.playing();
        self.with_controls(pixel, point, |controls, _, cx, _| {
            if playing { controls.clear() } else { controls.find(cx, |p| screen.on_screen(place, p), at) }
        });
        let values = self.home().and_then(|h| self.tool_values.get(&h.key));
        let tool = self.controls.tool().filter(|t| !moving && (!self.controls.busy() || !t.draws));
        let size = tool.and_then(|t| {
            let setting = t.settings.iter().find(|s| Some(s.name) == t.size)?;
            let studio_compiler::Input::Number { default, .. } = setting.input else { return None };
            let saved = values.and_then(|v| v.iter().find(|(key, _)| key == setting.name)?.1.as_float().ok());
            Some(saved.unwrap_or(default))
        });
        let drawing = !moving || self.controls.busy();
        let mut events = self.viewport.input(ui, self.project.resolution, drawing, size.unwrap_or(0.0));
        if self.menu.is_some() {
            // This press only closes the menu.
            events.retain(|e| !matches!(e, PenEvent::Down(..)));
        }
        if let Some(at) = self.viewport.take_menu() {
            self.menu = Some(Menu::new(at));
        }
        let keys = ui.input(|i| Keys { shift: i.modifiers.shift, ctrl: i.modifiers.command, time: i.time, at: i.pointer.latest_pos().unwrap_or_default() });
        let over = pointer.is_some_and(|p| self.viewport.rect().contains(p));
        let typing = ui.ctx().egui_wants_keyboard_input();
        self.with_controls(pixel, point, |controls, _, cx, out| {
            controls.events(cx, events, keys, moving, out);
            for (key, action) in [(Key::Enter, ToolAction::Accept), (Key::Escape, ToolAction::Cancel)] {
                if !typing && controls.takes_keys() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                    controls.accept(cx, action, keys, out);
                }
            }
            if !out.changes.is_empty() || out.settings.is_some() {
                // What is drawn over the picture follows in the next redraw.
                ui.ctx().request_repaint();
            }
        });
        let (view, docked) = (self.viewport.rect(), self.docked);
        self.with_controls(pixel, point, |controls, picker, cx, out| {
            let Some(target) = cx.target.filter(|_| !docked) else { return };
            let Some(effect) = target.effect(cx.scene, cx.frame) else { return };
            let title = cx.scene.layers.get(cx.scene.layer_of(&target.id).unwrap_or(&target.id)).map_or(String::new(), |l| l.name.clone());
            controls.panel(ui, picker, view, cx, &effect, &title, out);
        });
        if over && !typing {
            self.clipboard(ui);
            let pressed = |i: &egui::InputState| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace);
            if ui.input(pressed) && self.selects() {
                self.run(ui.ctx(), menu::Command::Clear);
            }
        }
        self.show_tagged(ui, &scene);
        self.show_menu(ui, &scene);
        // Playing shows the animation as it is.
        let onion = if playing { None } else {
            let pictures = timeline::pictures(&self.compiler, &scene, self.selected.as_ref());
            self.timeline.onion.onion(&scene, &pictures, self.player.frame(), self.selected.as_ref())
        };
        if onion != self.onion {
            self.compiler.set_onion(onion.clone());
            self.onion = onion;
            self.version += 1;
        }
        let result = match gpu {
            Ok(gpu) => {
                let preview = self.controls.preview();
                let source = Source {
                    scene: preview.map_or(self.editor.scene(), |p| p.0),
                    version: self.version,
                    live: preview.and_then(|p| p.1),
                    colors: &self.project.color_models,
                    compiler: &mut self.compiler,
                    resolution: self.project.resolution,
                };
                self.viewport.paint(ui, gpu, &self.player, source).map_err(|e| e.to_string())
            }
            Err(e) => Err(e.clone()),
        };
        self.controls.paint(ui, view, moving);
        if self.controls.flows() {
            ui.request_repaint();
        }
        if self.info && !playing {
            let target = self.target();
            let info = crate::info::info(&scene, self.compiler.registry(), self.selected.as_ref(), target.as_ref().map(|t| &t.id), self.frame());
            crate::info::paint(ui, view, &info);
        }
        // Usually this is over before it would be noticed.
        if let Some(since) = self.viewport.waiting() {
            let left = 0.3 - (now - since);
            if left > 0.0 {
                ui.request_repaint_after(std::time::Duration::from_secs_f64(left));
            } else {
                // Beside the list of tagged nodes.
                let right = self.viewport.rect().right().min(self.list_rect.left());
                let corner = pos2(right - 14.0, self.viewport.rect().top() + 14.0);
                let (font, back) = (egui::FontId::proportional(12.5), Color32::from_black_alpha(200));
                let text = ui.painter().layout_no_wrap("Preparing the picture...".into(), font, Color32::WHITE);
                let place = Rect::from_min_size(corner - vec2(text.size().x, 0.0), text.size());
                ui.painter().rect_filled(place.expand(5.0), 3.0, back);
                ui.painter().galley(place.min, text, Color32::WHITE);
            }
        }
        self.failure = result.as_ref().err().cloned();
        // Frames that hold a picture count too.
        if result.is_ok() && self.player.playing() && self.viewport.waiting().is_none() && self.counted != self.player.frame() {
            self.counted = self.player.frame();
            self.shown.push_back(now);
            while self.shown.front().is_some_and(|t| now - t > 2.0) {
                self.shown.pop_front();
            }
        }
    }

    fn clipboard(&mut self, ui: &Ui) {
        let mut found = vec![];
        // The system turns Ctrl+C, Ctrl+X and Ctrl+V into these.
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let ours = matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_));
                if ours {
                    found.push(e.clone());
                }
                !ours
            });
        });
        for event in found {
            match event {
                egui::Event::Copy => self.copy(ui.ctx(), false),
                egui::Event::Cut => self.copy(ui.ctx(), true),
                egui::Event::Paste(text) => self.paste(Some(&text)),
                _ => {}
            }
        }
    }

    fn show_menu(&mut self, ui: &Ui, scene: &Scene) {
        let Some(mut menu) = self.menu.take() else { return };
        let selects = self.selects();
        let selected = menu::Selected { row: self.selected.as_ref(), part: &self.part, node: self.node.as_ref() };
        let draws = self.drawing_part().is_some();
        let answer = menu.show(ui, scene, self.compiler.registry(), selected, self.frame(), self.copied.is_some(), draws, selects);
        match answer {
            menu::Answer::Waiting => self.menu = Some(menu),
            menu::Answer::Closed => {}
            menu::Answer::Pick(pick) => {
                let group = self.listed().filter(|(_, layer)| layer.is_none()).map(|l| l.0);
                let inside = |g: &Id| {
                    let (Pick::Row(id) | Pick::Part(id, _) | Pick::Node(id, _)) = &pick;
                    cmd::parent(scene, id).as_ref() == Some(g)
                };
                self.pick_in(group.filter(inside), pick);
            }
            menu::Answer::Do(command) => self.run(ui.ctx(), command),
        }
    }

    /// The time of the frame, as a clock.
    fn clock(&self) -> String {
        let seconds = f64::from(self.player.frame()) / self.player.rate();
        format!("{}:{:05.2} from the start", (seconds / 60.0) as u32, seconds % 60.0)
    }

    /// A few keys that are useful now.
    fn tips(&self, ui: &mut Ui) {
        let mut tips = vec![("Space", if self.player.playing() { "Pause" } else { "Play" })];
        if self.drawing_part().is_some() || self.layer().is_err() {
            tips.push(("N", "New drawing"));
        } else if self.selected.is_some() {
            tips.push(("I", "Keyframe"));
        }
        tips.extend([("Right-click", "Menu"), ("Space+drag", "Move view"), ("F", "Fit"), ("Shift+A", "Add")]);
        ui.spacing_mut().item_spacing.x = 5.0;
        for (key, what) in tips {
            let galley = ui.painter().layout_no_wrap(key.into(), theme::bold(10.0), theme::TEXT);
            let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(10.0, 4.0), Sense::hover());
            ui.painter().rect_filled(rect, 4.0, theme::RAISED);
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
            ui.weak(egui::RichText::new(what).size(11.5));
            ui.add_space(6.0);
        }
    }

    fn status(&mut self, ui: &mut Ui, gpu: &Result<Gpu, String>, now: f64) {
        if let Some((_, since)) = &mut self.hint {
            let left = HINT - (now - *since.get_or_insert(now));
            if left > 0.0 {
                ui.request_repaint_after(std::time::Duration::from_secs_f64(left));
            } else {
                self.hint = None;
            }
        }
        ui.horizontal(|ui| {
            ui.set_min_height(20.0);
            let mut problems = self.problems.clone();
            problems.extend(self.images.problems().cloned());
            problems.extend(self.sounds.problems().cloned());
            problems.extend(self.viewport.problems());
            if let Some(failure) = &self.failure {
                problems.insert(0, failure.clone());
            }
            if let Some((hint, _)) = &self.hint {
                ui.label(hint);
            } else if let Some(first) = problems.first() {
                let color = ui.visuals().warn_fg_color;
                let line = first.lines().next().unwrap_or_default();
                let more = if problems.len() > 1 { format!(" (and {} more)", problems.len() - 1) } else { String::new() };
                ui.colored_label(color, format!("{line}{more}")).on_hover_text(problems.join("\n"));
            } else if self.imports.busy() {
                imports::status(ui);
            } else if self.sounds.reading() {
                ui.weak("Reading sounds...");
            } else {
                self.tips(ui);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Ok(gpu) = gpu {
                    ui.add(egui::Label::new(egui::RichText::new(gpu.renderer.gpu()).weak()).truncate());
                }
                theme::divider(ui);
                let samples = self.viewport.samples();
                ui.weak(format!("{samples} samples")).on_hover_text("How many samples each pixel has so far. A still picture gets smoother as it gathers more");
            });
        });
    }
}

/// A button with a drawn icon, since fonts often lack playback symbols. In
/// `icon`, `|` is a bar and `<` and `>` are arrows, from left to right.
fn icon_button(ui: &mut Ui, icon: &str, hint: &str, main: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(if main { vec2(38.0, 28.0) } else { vec2(28.0, 26.0) }, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
    let color = theme::paint_button(ui, rect, &response, main);
    let width = |part| if part == '|' { 3.0 } else { 9.0 };
    const GAP: f32 = 2.0;
    let total = icon.chars().map(width).sum::<f32>() + GAP * (icon.len() as f32 - 1.0);
    let middle = response.rect.center();
    let mut x = middle.x - total / 2.0;
    for part in icon.chars() {
        let (left, right) = (x, x + width(part));
        let (top, bottom) = (middle.y - 5.5, middle.y + 5.5);
        x = right + GAP;
        let points = match part {
            '|' => {
                ui.painter().rect_filled(Rect::from_min_max(pos2(left, top), pos2(right, bottom)), 0.5, color);
                continue;
            }
            '<' => [pos2(right, top), pos2(right, bottom), pos2(left, middle.y)],
            _ => [pos2(left, top), pos2(right, middle.y), pos2(left, bottom)],
        };
        ui.painter().add(Shape::convex_polygon(points.to_vec(), color, Stroke::NONE));
    }
    let clicked = response.clicked();
    response.on_hover_text(hint);
    clicked
}

#[cfg(test)]
mod tests {
    use studio_model::Tag;
    use super::*;
    use studio_model::Preset;

    /// Uses a tool of the selected layer from a press to a release, with the
    /// pressure at each place.
    fn draw(open: &mut Open, kind: &str, tool: &str, path: &[([f32; 2], Option<f32>)], shift: bool) {
        open.moving = false;
        let layer = open.selected.clone().unwrap();
        open.pick(Pick::Part(layer, kind.into()));
        let node = open.compiler.registry().get(studio_model::split_part(kind).0, 1).unwrap();
        let picked = node.tools().iter().find(|t| t.name == tool).unwrap();
        let letter = node.interact().tool_key(&open.home().unwrap().params, picked).unwrap();
        assert!(open.tool_key(letter));
        open.choose_tool();
        assert_eq!(open.controls.tool().unwrap().name, tool);
        let events = path.iter().enumerate().map(|(i, (p, pressure))| if i == 0 { PenEvent::Down(*p, *pressure) } else { PenEvent::Move(*p, *pressure) });
        let events: Vec<_> = events.chain([PenEvent::Up]).collect();
        let keys = Keys { shift, ..Keys::default() };
        open.with_controls(1.0, 1.0, |controls, _, cx, out| controls.events(cx, events, keys, false, out));
    }
    fn set(open: &mut Open, kind: &str, values: &[(&str, Value)]) {
        open.tool_values.insert(kind.into(), values.iter().map(|(name, v)| (name.to_string(), v.clone())).collect());
    }
    fn current_cel(open: &Open) -> Option<&studio_model::Cel> {
        let scene = open.editor.scene();
        scene.cels.get(scene.cel_at(open.selected.as_ref()?, open.player.frame())?).map(|c| &**c)
    }
    const FILL: &str = "core.fill";

    #[test]
    fn brushes_shapes_and_changes_to_strokes_that_are_there() {
        let dir = std::env::temp_dir().join(format!("studio-app-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        let mut open = Open::empty(&dir);
        let strokes = |open: &Open| current_cel(open).unwrap().art.as_ref().unwrap().strokes.clone();
        let line = |y: f32| (0..=20).map(|x| ([x as f32 * 10.0, y], Some(1.0))).collect::<Vec<_>>();
        let text = |s: &str| Value::text(s);
        // A plain brush leaves plain strokes, which older versions can read.
        draw(&mut open, STROKE, "brush", &line(50.0), false);
        assert!(strokes(&open)[0].brush.is_empty());
        let chalk = [("size", Value::float(20.0)), ("grain", text("Chalk")), ("grainSize", Value::float(4.0)), ("behind", Value::Bool(true))];
        set(&mut open, STROKE, &chalk);
        draw(&mut open, STROKE, "brush", &line(100.0), false);
        let all = strokes(&open);
        assert!(all.len() == 2 && !all[0].brush.is_empty() && all[1].brush.is_empty(), "it goes behind the others");
        // Picking the brush of the plain one, and drawing on with it.
        draw(&mut open, STROKE, "pick", &[([100.0, 50.0], None)], false);
        open.choose_tool();
        assert_eq!(open.controls.tool().unwrap().name, "brush");
        let value = |open: &Open, name: &str| open.tool_values[STROKE].iter().find(|(k, _)| k == name).map(|v| v.1.clone());
        assert_eq!((value(&open, "grain"), value(&open, "size")), (Some(text("None")), Some(Value::float(8.0))));
        draw(&mut open, STROKE, "pick", &[([100.0, 100.0], None)], false);
        assert_eq!((value(&open, "grain"), value(&open, "size"), value(&open, "grainSize")), (Some(text("Chalk")), Some(Value::float(20.0)), Some(Value::float(4.0))));
        // Drawing across both gives them the same brush, and as much width.
        draw(&mut open, STROKE, "restyle", &[([100.0, 20.0], None), ([100.0, 140.0], None)], false);
        let all = strokes(&open);
        let grain = |s: &studio_model::Stroke| s.brush.iter().find(|(k, _)| k == "grain").map(|v| v.1.clone());
        assert!(all.iter().all(|s| grain(s) == Some(text("Chalk")) && (s.points[0].width - 20.0).abs() < 0.1), "{all:?}");
        // Pushing the middle of a stroke leaves its ends alone.
        set(&mut open, STROKE, &[("reach", Value::float(60.0)), ("strength", Value::float(100.0))]);
        let push: Vec<_> = (0..=10).map(|i| ([100.0, 50.0 - i as f32 * 3.0], None)).collect();
        draw(&mut open, STROKE, "reshape", &push, false);
        let bent = strokes(&open);
        let top = |s: &studio_model::Stroke| s.points.iter().map(|p| p.path.position[1]).fold(f32::MAX, f32::min);
        assert!(top(&bent[1]) < 30.0 && bent[0] == all[0], "{}", top(&bent[1]));
        assert_eq!([bent[1].points[0].path.position, bent[1].points.last().unwrap().path.position], [[0.0, 50.0], [200.0, 50.0]]);
        set(&mut open, STROKE, &[("how", text("Thin")), ("reach", Value::float(60.0)), ("strength", Value::float(100.0))]);
        draw(&mut open, STROKE, "reshape", &(0..=20).map(|i| ([80.0 + i as f32 * 2.0, 100.0], None)).collect::<Vec<_>>(), false);
        let least = strokes(&open)[0].points.iter().map(|p| p.width).fold(f32::MAX, f32::min);
        assert!((1.0..15.0).contains(&least), "{least}");
        // Shapes are drawn with the brush. Shift makes them even.
        set(&mut open, STROKE, &[("form", text("Ellipse")), ("size", Value::float(5.0))]);
        draw(&mut open, STROKE, "shapes", &[([300.0, 100.0], None), ([400.0, 160.0], None)], true);
        let round = strokes(&open).pop().unwrap();
        assert_eq!((round.points.len(), round.points[0].path.position, round.points[1].path.position), (5, [400.0, 150.0], [350.0, 200.0]));
        // Whole strokes go with one touch, and that is one step.
        set(&mut open, STROKE, &[("amount", text("Whole strokes")), ("eraser", Value::float(8.0))]);
        draw(&mut open, STROKE, "eraser", &[([400.0, 150.0], None)], false);
        assert_eq!(strokes(&open).len(), 2);
        open.undo(false);
        assert_eq!(strokes(&open).len(), 3);
        // Saving keeps the brushes.
        let before = strokes(&open);
        open.save().unwrap();
        let mut again = Open::load(&dir, 0, Registry::builtin()).unwrap();
        again.selected = open.selected.clone();
        assert_eq!(strokes(&again), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_scene_is_empty_until_something_is_added() {
        let dir = std::env::temp_dir().join(format!("studio-app-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        create(&dir).unwrap();
        let mut open = Open::load(&dir, 0, Registry::builtin()).unwrap();
        for again in [false, true] {
            if again {
                open.new_scene();
            }
            let scene = open.editor.scene();
            assert_eq!((scene.layers.len(), scene.drawings.len(), scene.nodes.len(), scene.info.length), (0, 0, 1, LENGTH));
            assert_eq!((open.selected.clone(), open.target()), (None, None));
            // The pen says what to do.
            let events = [PenEvent::Down([5.0, 5.0], None), PenEvent::Up];
            open.with_controls(1.0, 1.0, |controls, _, cx, out| controls.events(cx, events.to_vec(), Keys::default(), false, out));
            assert!(open.hint.take().unwrap().0.contains("Press N"));
            assert!(!open.tool_key('S'));
            // That adds a layer, whose Brush is ready.
            open.new_drawing();
            let layer = open.selected.clone().unwrap();
            assert_eq!((open.editor.scene().layers[&layer].name.as_str(), &*open.part), ("layer 1", STROKE));
            draw(&mut open, STROKE, "brush", &[([10.0, 10.0], None), ([90.0, 10.0], None)], false);
            assert_eq!(current_cel(&open).unwrap().art.as_ref().unwrap().strokes.len(), 1);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_node_beside_a_brush_draws_on_its_drawings() {
        let (dir, mut open) = fresh();
        let (change, [layer, brush]) = cmd::add_drawn_node(open.editor.scene(), &Id::root(), "ink", 0, Node::new(STROKE)).unwrap();
        assert!(open.apply(Ok::<_, String>(change)));
        open.select_row(layer.clone());
        draw(&mut open, STROKE, "brush", &[([10.0, 10.0], None), ([90.0, 10.0], None)], false);
        // Another brush in the graph, first without a timing.
        let node = Node { own: Some("a1".into()), ..Node::new(STROKE) };
        let (change, sketch) = cmd::add_graph_node(open.editor.scene(), &Id::root(), node, None).unwrap();
        assert!(open.apply(Ok::<_, String>(change)));
        assert!(open.apply(cmd::show(open.editor.scene(), &sketch)));
        open.go_inside(None, sketch.clone());
        let stroke = |open: &mut Open| {
            assert!(open.tool_key('S'));
            open.choose_tool();
            let events = [PenEvent::Down([5.0, 5.0], None), PenEvent::Move([50.0, 5.0], None), PenEvent::Up];
            open.with_controls(1.0, 1.0, |controls, _, cx, out| controls.events(cx, events.to_vec(), Keys::default(), false, out));
        };
        stroke(&mut open);
        assert!(open.hint.take().unwrap().0.contains("Connect the Timing"));
        let timing = studio_model::TIMING;
        let change = cmd::connect_value(open.editor.scene(), &brush, timing, &sketch, timing).unwrap();
        assert!(open.apply(Ok::<_, String>(change)));
        stroke(&mut open);
        assert_eq!(open.hint.take().map(|h| h.0), None);
        let scene = open.editor.scene();
        let art = scene.cels[scene.cel_at(&layer, 0).unwrap()].art.clone().unwrap();
        assert_eq!((art.strokes.len(), art.more["a1"].strokes.len()), (1, 1));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_fill_works_without_a_brush() {
        let (dir, mut open) = fresh();
        let (change, [layer, fill]) = cmd::add_drawn_node(open.editor.scene(), &Id::root(), "colors", 0, Node::new(FILL)).unwrap();
        assert!(open.apply(Ok::<_, String>(change)));
        open.go_inside(Some(layer.clone()), fill.clone());
        draw(&mut open, FILL, "fill", &[([50.0, 50.0], None)], false);
        assert!(open.hint.take().unwrap().0.contains("Line tool"));
        for path in [[[10.0, 10.0], [90.0, 10.0]], [[90.0, 10.0], [90.0, 90.0]], [[90.0, 90.0], [10.0, 90.0]], [[10.0, 90.0], [10.0, 10.0]]] {
            draw(&mut open, FILL, "line", &path.map(|p| (p, None)), false);
        }
        draw(&mut open, FILL, "fill", &[([50.0, 50.0], None)], false);
        assert_eq!(current_cel(&open).unwrap().art.as_ref().unwrap().fills.len(), 1, "{:?}", open.hint);
        let frame = open.compiler.compile(open.editor.scene(), &BTreeMap::new(), 0);
        assert_eq!((frame.shapes.len(), frame.problems), (1, vec![]));
        // It isn't thrown away for the drawings of a Brush.
        let (change, [_, brush]) = cmd::add_drawn_node(open.editor.scene(), &Id::root(), "ink", 0, Node::new(STROKE)).unwrap();
        assert!(open.apply(Ok::<_, String>(change)));
        let timing = studio_model::TIMING;
        assert_eq!(cmd::connect_value(open.editor.scene(), &brush, timing, &fill, timing), Err(cmd::Refused::OwnDrawings));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_project_can_be_drawn_in_saved_and_opened_again() {
        let dir = std::env::temp_dir().join(format!("studio-app-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        create_drawn(&dir);
        assert!(create(&dir).unwrap_err().contains("empty folder"));

        let mut open = Open::load(&dir, 0, Registry::builtin()).unwrap();
        let line = |open: &mut Open, y: f32| {
            let path: Vec<_> = (1..20).map(|x| ([x as f32 * 10.0, y], (x > 1).then_some(x as f32 / 20.0))).collect();
            draw(open, STROKE, "brush", &path, false);
        };
        line(&mut open, 50.0);
        assert!(open.unsaved() && open.hint.is_none());
        // Nothing is drawn where the layer is empty, unless that is turned on.
        open.player.seek(9);
        line(&mut open, 60.0);
        assert!(open.hint.is_some());
        open.auto_create = true;
        line(&mut open, 70.0);
        // Erasing the middle of the second stroke, then undoing it.
        let strokes = |open: &Open| {
            let layer = open.selected.clone().unwrap();
            let cel = open.editor.scene().cel_at(&layer, 9).unwrap();
            open.editor.scene().cels[cel].art.as_ref().unwrap().strokes.clone()
        };
        let before = strokes(&open);
        set(&mut open, STROKE, &[("eraser", Value::float(20.0))]);
        draw(&mut open, STROKE, "eraser", &[([100.0, 20.0], None), ([100.0, 120.0], None)], false);
        assert_eq!((strokes(&open).len(), &open.hint), (2, &None));
        open.undo(false);
        assert_eq!(strokes(&open), before);
        draw(&mut open, STROKE, "eraser", &[([900.0, 900.0], None)], false);
        assert!(open.hint.is_some() && open.editor.redo_label() == Some("Erase"));
        // A cancelled stroke leaves nothing behind.
        assert!(open.tool_key('B'));
        open.choose_tool();
        let events = vec![PenEvent::Down([0.0, 0.0], None), PenEvent::Move([50.0, 0.0], None), PenEvent::Cancel];
        open.with_controls(1.0, 1.0, |controls, _, cx, out| controls.events(cx, events, Keys::default(), false, out));
        assert!(!open.controls.holding());
        open.save().unwrap();
        assert!(!open.unsaved());

        let again = Open::load(&dir, 0, Registry::builtin()).unwrap();
        assert_eq!((again.editor.scene(), again.problems.len()), (open.editor.scene(), 0));
        let layer = again.selected.clone().unwrap();
        for (frame, y) in [(0, 50.0), (9, 70.0)] {
            let cel = again.editor.scene().cel_at(&layer, frame).unwrap();
            let strokes = &again.editor.scene().cels[cel].art.as_ref().unwrap().strokes;
            assert_eq!((strokes.len(), strokes[0].points[0].path.position), (1, [10.0, y]));
            assert!(strokes[0].points.last().unwrap().width > 6.0);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Adds a Brush to the drawing on this frame, and marks it as a sketch.
    fn add_sketch(open: &mut Open) -> String {
        let layer = open.selected.clone().unwrap();
        assert!(open.add_part(&layer, STROKE));
        let (node, part) = (open.target().unwrap().id, open.part.clone());
        let pencil = Value::Object(vec![("name".into(), Value::text("Sketch pencil"))]);
        for (name, value) in [(cmd::SKETCH, Value::Bool(true)), ("brush", pencil), ("color", studio_compiler::pickers::wheel([0.0, 0.0, 1.0, 1.0]).write())] {
            let change = cmd::set_param(open.editor.scene(), &node, name, value);
            assert!(open.apply(change));
        }
        part
    }

    #[test]
    fn a_brush_that_is_a_sketch_has_its_own_key_color_and_brush() {
        let (dir, mut open) = fresh();
        let path = [([10.0, 10.0], Some(0.5)), ([90.0, 10.0], Some(1.0)), ([200.0, 10.0], Some(0.5))];
        // Without one, S says how to get it.
        assert!(open.tool_key('S') && open.hint.take().unwrap().0.contains("has no sketch"));
        assert_eq!(parts(&open), ["core.stroke", "core.fill", "core.composite"]);
        draw(&mut open, STROKE, "brush", &path, false);
        let sketch = add_sketch(&mut open);
        assert_eq!((&*sketch, parts(&open).len()), ("core.stroke#stroke2", 4));
        draw(&mut open, &sketch, "brush", &path, false);
        let art = |open: &Open| current_cel(open).unwrap().art.clone().unwrap();
        let lines = |open: &Open| (art(open).strokes.len(), art(open).own(Some("stroke2")).strokes.len());
        assert_eq!(lines(&open), (1, 1));
        let rough = art(&open).own(Some("stroke2")).strokes[0].clone();
        assert!(rough.brush.iter().any(|(key, _)| key == "grain") && art(&open).strokes[0].brush.is_empty());
        assert_ne!(rough.color, art(&open).strokes[0].color);

        // Each keeps the brush that was picked for it.
        let size = |open: &Open| open.tool_values[&open.home().unwrap().key].iter().find(|(k, _)| k == "size").map(|v| v.1.as_float().unwrap());
        open.resize(Resize::Larger);
        let large = size(&open);
        assert!(open.tool_key('B') && open.part == STROKE);
        open.choose_tool();
        assert_eq!(size(&open), None);
        assert!(open.tool_key('S') && open.part == sketch);
        open.choose_tool();
        assert_eq!((size(&open), open.controls.tool().unwrap().name), (large, "brush"));
        // Another default counts right away, and the eraser stays with the sketch.
        let node = open.target().unwrap().id;
        let change = cmd::set_param(open.editor.scene(), &node, "brush", Value::Object(vec![("name".into(), Value::text("Bold round"))]));
        assert!(open.apply(change));
        open.choose_tool();
        assert_eq!(size(&open), Some(22.0));
        draw(&mut open, &sketch, "eraser", &[([50.0, -30.0], None), ([50.0, 40.0], None)], false);
        assert_eq!(lines(&open), (1, 2));
        assert!(open.go_back('E') && open.part == sketch);
        open.choose_tool();
        assert_eq!(open.controls.tool().unwrap().name, "brush");

        // Nothing changes while they are hidden, which is explained.
        open.hint = None;
        open.set_options([("core.sketches".to_string(), false)].into());
        draw(&mut open, &sketch, "brush", &path, false);
        assert!(open.hint.take().unwrap().0.contains("View menu") && lines(&open) == (1, 2));
        open.set_options(BTreeMap::new());

        // Once the project's drawings are made like this one, new ones have it too.
        let layer = open.selected.clone().unwrap();
        open.use_for_new(&layer);
        open.player.seek(9);
        open.new_drawing();
        open.new_row(NewRow::Layer, None);
        open.new_drawing();
        assert_eq!(parts(&open), [STROKE, STROKE, FILL, cmd::COMPOSITE]);
        assert!(open.tool_key('B') && open.part == STROKE);
        open.choose_tool();
        assert!(open.tool_key('S') && open.home().unwrap().params.iter().any(|p| p.0 == cmd::SKETCH));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scenes_keep_their_changes_while_another_one_shows() {
        let (dir, mut open) = fresh();
        let line = [([10.0, 10.0], None), ([90.0, 10.0], None)];
        let strokes = |open: &Open| current_cel(open).unwrap().art.as_ref().unwrap().strokes.len();
        draw(&mut open, STROKE, "brush", &line, false);
        open.player.seek(0);
        open.new_scene();
        open.new_drawing();
        assert_eq!((open.project.scenes.len(), open.scene_index, strokes(&open)), (2, 1, 0));
        open.rename_scene("Chase");
        draw(&mut open, STROKE, "brush", &line, false);
        draw(&mut open, STROKE, "brush", &line, false);
        // Each has its own undo steps.
        open.show_scene(0);
        assert_eq!((strokes(&open), open.editor.scene().info.name.clone()), (1, "Scene 1".into()));
        open.undo(false);
        assert_eq!(strokes(&open), 0);
        open.undo(true);
        open.show_scene(1);
        open.undo(false);
        assert_eq!(strokes(&open), 1);
        open.copy_scene();
        assert_eq!((open.editor.scene().info.name.as_str(), open.scene_index, strokes(&open)), ("Chase copy 1", 2, 1));

        assert!(open.unsaved());
        open.save().unwrap();
        assert!(!open.unsaved());
        let names = |open: &Open| open.every_scene().unwrap().iter().map(|s| s.info.name.clone()).collect::<Vec<_>>();
        let mut again = Open::load(&dir, 1, Registry::builtin()).unwrap();
        assert_eq!((names(&again), strokes(&again)), (vec!["Scene 1".to_string(), "Chase".into(), "Chase copy 1".into()], 1));
        // Looking at a scene isn't a change.
        again.show_scene(2);
        assert!(!again.unsaved());
        again.delete_scene();
        assert_eq!((again.scene_index, names(&again).len(), again.unsaved()), (1, 2, true));
        again.save().unwrap();
        assert_eq!(names(&Open::load(&dir, 0, Registry::builtin()).unwrap()), ["Scene 1", "Chase"]);
        again.show_scene(0);
        again.delete_scene();
        again.delete_scene();
        assert!(again.hint.is_some() && names(&again) == ["Chase"] && again.scene_index == 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Writes a small gray picture.
    fn picture(path: &Path, shade: u8) {
        let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), 8, 6);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.write_header().unwrap().write_image_data(&[shade; 48]).unwrap();
    }
    fn wait(open: &mut Open, screen: &mut Screen) {
        while open.imports.busy() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            screen.redraw(open, vec![]);
        }
    }

    #[test]
    fn pictures_are_loaded_on_different_frames() {
        use crate::imports::To;
        use studio_compiler::MediaKind;
        let (dir, mut open) = fresh();
        let art = dir.with_extension("art");
        std::fs::create_dir(&art).unwrap();
        let files: Vec<PathBuf> = (1..=4).map(|i| art.join(format!("tree {i}.png"))).collect();
        files.iter().enumerate().for_each(|(i, f)| picture(f, i as u8 * 50));
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let shown = |open: &Open| -> Vec<String> {
            let layer = open.selected.clone().unwrap();
            let scene = open.editor.scene();
            let one = |f| scene.cel_at(&layer, f).and_then(|c| scene.cels[c].art.as_ref()?.picture.clone()).unwrap_or_default();
            [0, 4, 5, 6, 47].map(one).to_vec()
        };
        // One picture gets a layer in front, and stays until the end.
        let first = open.selected.clone();
        open.import_media(MediaKind::Picture, vec![files[0].clone()], To::Timeline { layer: first.clone(), frame: 0 });
        wait(&mut open, &mut screen);
        assert_eq!(open.hint, None);
        assert!(open.selected != first && open.kind().unwrap().0 == cmd::BITMAP);
        assert_eq!(shown(&open), ["media/tree 1.png"; 5]);
        assert!(dir.join("media/tree 1.png").is_file());
        // On another frame, its button asks for files, which go on that one and the next.
        open.player.seek(5);
        screen.redraw(&mut open, vec![]);
        let target = open.target().unwrap();
        open.imports.refer = true;
        open.import_media(MediaKind::Picture, files[1..3].to_vec(), To::Node { target: target.clone(), frame: 5, id: "load".into() });
        wait(&mut open, &mut screen);
        let outside = |i: usize| studio_model::files::reference(&dir, &files[i]).unwrap();
        assert_eq!(shown(&open), ["media/tree 1.png".into(), "media/tree 1.png".into(), outside(1), outside(2), outside(2)]);
        assert!(!dir.join("media/tree 2.png").exists());
        // Copying it later only changes where it is.
        let job = open.with_controls(1.0, 1.0, |_, _, cx, _| {
            let with = studio_compiler::Use::new(cx.scene);
            let effect = target.effect(cx.scene, 5).unwrap();
            assert_eq!(cx.compiler.fields(&with, &effect).iter().map(|f| &*f.id).collect::<Vec<_>>(), ["load", "replace", "file", "keep"]);
            cx.compiler.field(&with, &effect, "keep", &studio_compiler::FieldInput::Pressed).job.unwrap()
        });
        open.start_job(target, job, 5);
        wait(&mut open, &mut screen);
        assert_eq!(shown(&open)[1..4], ["media/tree 1.png".to_string(), "media/tree 2.png".into(), outside(2)]);
        // Each of these is one step.
        open.undo(false);
        open.undo(false);
        assert_eq!(shown(&open), ["media/tree 1.png"; 5]);
        open.undo(true);
        open.undo(true);
        // Drawing over it adds strokes in front, on the same drawing.
        assert!(open.tool_key('B'));
        open.player.seek(0);
        draw(&mut open, STROKE, "brush", &[([10.0, 10.0], None), ([90.0, 10.0], None)], false);
        assert_eq!(parts(&open), [STROKE, cmd::BITMAP, cmd::COMPOSITE], "{:?}", open.hint);
        let art_now = current_cel(&open).unwrap().art.clone().unwrap();
        assert!(art_now.strokes.len() == 1 && art_now.picture.is_some());
        open.save().unwrap();
        assert_eq!(Open::load(&dir, 0, Registry::builtin()).unwrap().editor.scene(), open.editor.scene());

        // A file that isn't there is only reported.
        std::fs::remove_file(dir.join("media/tree 1.png")).unwrap();
        let mut again = Open::load(&dir, 0, Registry::builtin()).unwrap();
        let mut problems = vec![];
        while problems.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            problems = again.compiler.compile(again.editor.scene(), &BTreeMap::new(), 0).problems;
        }
        assert!(problems.len() == 1 && problems[0].message.contains("was not found"), "{problems:?}");
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&art).unwrap();
    }

    #[test]
    fn a_sequence_gets_a_block_as_long_as_it_is() {
        use crate::imports::To;
        use studio_compiler::MediaKind;
        let (dir, mut open) = fresh();
        let art = dir.with_extension("art");
        std::fs::create_dir(&art).unwrap();
        (1..=7).for_each(|i| picture(&art.join(format!("run_{i:02}.png")), i * 10));
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        open.import_media(MediaKind::Series, vec![art.join("run_03.png")], To::Timeline { layer: None, frame: 10 });
        wait(&mut open, &mut screen);
        assert_eq!(open.hint, None);
        let layer = open.selected.clone().unwrap();
        let block = |open: &Open| open.editor.scene().blocks[&open.editor.scene().layers[&layer].blocks[0]].clone();
        assert_eq!((block(&open).start, block(&open).end(), open.editor.scene().layers[&layer].name.as_str()), (10, 17, "run"));
        assert_eq!(std::fs::read_dir(dir.join("media/run")).unwrap().count(), 7);
        // Trimming the start leaves the pictures on their frames.
        let id = open.editor.scene().layers[&layer].blocks[0].clone();
        let trim = cmd::trim_start(open.editor.scene(), &id, 13);
        open.apply(trim);
        assert_eq!(block(&open).from, 3);
        let shade = |open: &mut Open, frame| {
            // The library reads it in the background.
            for _ in 0..400 {
                let compiled = open.compiler.compile(open.editor.scene(), &BTreeMap::new(), frame);
                assert_eq!(compiled.problems, []);
                if let Some((_, image)) = compiled.pictures.first() {
                    return Some(image.pixels[0][0]);
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            None
        };
        // The nearest one may show first.
        let settled = |open: &mut Open, frame, wanted| (0..400).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            shade(open, frame) == Some(wanted)
        });
        assert!(settled(&mut open, 13, 40) && settled(&mut open, 16, 70));
        // The offset is a field, and belongs to the block.
        open.player.seek(14);
        let target = open.target().unwrap();
        let changes = open.with_controls(1.0, 1.0, |_, _, cx, _| {
            cx.compiler.field(&studio_compiler::Use::new(cx.scene), &target.effect(cx.scene, 14).unwrap(), "from", &studio_compiler::FieldInput::Number(0.0))
        });
        let change = crate::controls::changes_of(&open.compiler, open.editor.scene(), &target, 14, changes);
        assert!(open.apply(change));
        assert!(settled(&mut open, 13, 10));
        // Something that can't be used changes nothing.
        let before = open.editor.scene().clone();
        open.import_media(MediaKind::Series, vec![dir.join("scenes")], To::Timeline { layer: None, frame: 0 });
        wait(&mut open, &mut screen);
        assert!(open.hint.is_some() && open.editor.scene().is_same(&before));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&art).unwrap();
    }

    /// This needs a graphics driver.
    #[test]
    fn rendering_goes_on_in_the_background() {
        let (dir, mut open) = fresh();
        open.project.resolution = [64, 36];
        open.new_scene();
        open.new_drawing();
        let ctx = egui::Context::default();
        open.render.set_for_test();
        open.render_to(dir.join("all.avi"), "all".into(), &ctx);
        assert!(open.render.busy());
        while open.render.busy() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| open.render_window(ui));
            output.textures_delta.clear();
        }
        assert!(open.render.said().contains("Rendered 96 frames"), "{}", open.render.said());
        assert!(dir.join("all.avi").metadata().unwrap().len() > 50_000);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_imported_sound_goes_on_the_layer_once_it_is_read() {
        let (dir, mut open) = fresh();
        let from = dir.join("My: steps.wav");
        let from = if cfg!(windows) { dir.join("My_ steps.wav") } else { from };
        studio_sound::write_wav(std::fs::File::create(&from).unwrap(), [vec![[9000i16; 2]; 24_000]].into_iter()).unwrap();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let layer = open.selected.clone().unwrap();
        open.import_sounds(&[from.clone(), from.clone(), dir.join("project.json")], Some(layer.clone()), 3);
        assert!(open.hint.take().unwrap().0.contains("isn't a sound file"));
        while !open.sounds.wanted().is_empty() {
            screen.redraw(&mut open, vec![]);
        }
        let scene = open.editor.scene();
        let sound = &scene.layers[&layer].sounds[0];
        assert_eq!((sound.file.as_str(), sound.start, sound.length), ("sounds/My_ steps.wav", 3, 12));
        // There is one file for both, and the second one got a layer.
        assert_eq!(std::fs::read_dir(dir.join("sounds")).unwrap().count(), 1);
        assert_eq!(scene.layers.values().filter(|l| l.sounds.len() == 1).count(), 2);
        open.undo(false);
        open.undo(false);
        assert_eq!(open.editor.scene().layers.values().map(|l| l.sounds.len()).sum::<usize>(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn selected_strokes_move_to_a_drawing_on_a_layer_of_their_own() {
        let (dir, mut open) = fresh();
        let strokes = |open: &Open| current_cel(open).unwrap().art.as_ref().unwrap().strokes.clone();
        let line = |y: f32| (0..=20).map(|x| ([100.0 + x as f32 * 10.0, y], Some(1.0))).collect::<Vec<_>>();
        for y in [100.0, 200.0, 300.0] {
            draw(&mut open, STROKE, "brush", &line(y), false);
        }
        let old = open.selected.clone().unwrap();
        let (block, cel) = {
            let scene = open.editor.scene();
            (scene.layers[&old].blocks[0].clone(), scene.cel_at(&old, 0).unwrap().clone())
        };
        let change = cmd::resize_block(open.editor.scene(), &block, 6);
        assert!(open.apply(change));
        let all = strokes(&open);
        let around = |x: [f32; 2], y: [f32; 2]| [[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]].map(|p| (p, None));
        let selected = |open: &mut Open| -> Vec<Id> {
            open.with_controls(1.0, 1.0, |_, _, cx, _| {
                let effect = cx.target.unwrap().effect(cx.scene, cx.frame).unwrap();
                let count = cx.compiler.overlay(&cx.usage(cx.scene, 1.0), &effect).lines.len();
                let copied = cx.compiler.copy(&cx.usage(cx.scene, 1.0), &effect).unwrap();
                let ids: Vec<Id> = studio_model::Art::read(copied).unwrap().strokes.into_iter().map(|s| s.id).collect();
                if count == 0 { vec![] } else { ids }
            })
        };
        let ids = |which: &[usize]| which.iter().map(|i| all[*i].id.clone()).collect::<Vec<_>>();
        // Around one, then another with Shift, a click on one, and next to all.
        draw(&mut open, STROKE, "select", &around([80.0, 320.0], [80.0, 120.0]), false);
        assert_eq!(selected(&mut open), ids(&[0]));
        draw(&mut open, STROKE, "select", &around([80.0, 320.0], [280.0, 320.0]), true);
        assert_eq!(selected(&mut open), ids(&[0, 2]));
        draw(&mut open, STROKE, "select", &[([200.0, 201.0], None)], false);
        assert_eq!(selected(&mut open), ids(&[1]));
        draw(&mut open, STROKE, "select", &[([200.0, 400.0], None)], false);
        assert!(selected(&mut open).is_empty() && !open.selects());
        // Selecting isn't a change, and without a selection nothing is moved.
        let before = open.editor.scene().clone();
        open.split();
        assert!(open.editor.scene().is_same(&before) && open.hint.is_some());

        // On a held frame, the new drawing shows for as long as the old one.
        open.player.seek(3);
        draw(&mut open, STROKE, "select", &around([80.0, 320.0], [80.0, 220.0]), false);
        assert!(open.selects());
        open.split();
        let new = open.selected.clone().unwrap();
        assert!(new != old);
        assert_eq!(strokes(&open), all[..2]);
        let scene = open.editor.scene();
        assert_eq!(scene.cels[&cel].art.as_ref().unwrap().strokes, all[2..]);
        assert_eq!((scene.held(&new, 3), scene.held(&old, 3)), (Some(0..6), Some(0..6)));
        let rows = &scene.groups[&cmd::parent(scene, &old).unwrap()].rows;
        assert_eq!(rows.iter().position(|r| *r == new).unwrap() + 1, rows.iter().position(|r| *r == old).unwrap());
        // They stay selected there, and Delete only takes them.
        assert_eq!(selected(&mut open), ids(&[0, 1]));
        // All of it is one step.
        open.undo(false);
        assert_eq!(open.editor.scene(), &before);
        open.undo(true);
        assert_eq!(open.editor.scene().layers.len(), before.layers.len() + 1);
        open.save().unwrap();
        assert_eq!(Open::load(&dir, 0, Registry::builtin()).unwrap().editor.scene(), open.editor.scene());
        open.undo(false);

        open.select_row(old.clone());
        draw(&mut open, STROKE, "select", &[([200.0, 201.0], None)], false);
        open.run(&egui::Context::default(), menu::Command::Clear);
        assert_eq!(strokes(&open), [all[0].clone(), all[2].clone()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn strokes_stay_in_place_when_the_layer_they_leave_is_transformed() {
        let (dir, mut open) = fresh();
        set(&mut open, STROKE, &[("size", Value::float(20.0)), ("lightest", Value::float(100.0))]);
        draw(&mut open, STROKE, "brush", &(0..=20).map(|x| ([100.0 + x as f32 * 10.0, 100.0], None)).collect::<Vec<_>>(), false);
        let old = open.selected.clone().unwrap();
        let scene = open.editor.scene().clone();
        let mut bigger = Node::new("core.transform");
        bigger.params = [("x", 50.0), ("scaleX", 2.0), ("scaleY", 2.0)].map(|(name, n)| (name.to_string(), Value::float(n))).to_vec();
        let home = cmd::parent(&scene, &old).unwrap();
        let (t, node) = cmd::add_graph_node(&scene, &home, bigger, None).unwrap();
        let composite = cmd::composite(&scene, &home).unwrap();
        let change = t.then(&scene, |s| cmd::insert(s, &node, &old, &composite));
        assert!(open.apply(change));
        let shown = |open: &Open| {
            let layer = open.selected.clone().unwrap();
            let target = part_of(open.editor.scene(), &layer, STROKE, 0).unwrap();
            let route = target.route(&open.compiler, open.editor.scene(), 0).unwrap();
            let art = current_cel(open).unwrap().art.clone().unwrap();
            let s = &art.strokes[0];
            (s.points.iter().map(|p| open.compiler.to_picture(&route, p.path.position).unwrap()).collect::<Vec<_>>(), s.points[0].width)
        };
        let (before, width) = shown(&open);
        draw(&mut open, STROKE, "select", &[(before[0], None)], false);
        assert!(open.selects(), "the tool works through the transform");
        open.split();
        assert_ne!(open.selected, Some(old));
        let (after, wider) = shown(&open);
        assert!(before.iter().zip(&after).all(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 0.01), "{before:?} {after:?}");
        assert!((wider - 2.0 * width).abs() < 0.01, "{width} {wider}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sketch_moves_to_a_sketch_on_the_new_layer() {
        let (dir, mut open) = fresh();
        let layer = open.selected.clone().unwrap();
        let sketch = add_sketch(&mut open);
        let line: Vec<_> = (0..=20).map(|x| ([100.0 + x as f32 * 10.0, 100.0], None)).collect();
        draw(&mut open, &sketch, "brush", &line, false);
        let art = |open: &Open| current_cel(open).unwrap().art.clone().unwrap();
        let old = art(&open).own(Some("stroke2")).strokes.clone();
        draw(&mut open, &sketch, "select", &[([200.0, 100.0], None)], false);
        open.split();
        // The lines of the new drawing stay lines, although the preset has no sketch.
        assert!(open.selected != Some(layer.clone()) && open.part == sketch);
        assert_eq!((&art(&open).own(Some("stroke2")).strokes, art(&open).strokes.len()), (&old, 0));
        assert!(open.home().unwrap().params.iter().any(|p| p.0 == cmd::SKETCH));
        open.select_row(layer);
        assert!(art(&open).own(Some("stroke2")).strokes.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tools_change_the_picture_that_shows_before_a_hold() {
        let (dir, mut open) = fresh();
        let hold = cmd::hold_all(open.editor.scene(), &[(0, 4)]).map(|t| t.0);
        open.apply(hold);
        open.auto_create = true;
        open.player.seek(6);
        draw(&mut open, STROKE, "brush", &[([10.0, 10.0], None), ([90.0, 10.0], None)], false);
        let layer = open.selected.clone().unwrap();
        let scene = open.editor.scene();
        let starts: Vec<i32> = scene.layers[&layer].blocks.iter().map(|b| scene.blocks[b].start).collect();
        assert_eq!((open.frame(), starts), (4, vec![0, 4]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stroke_on_a_held_drawing_lands_under_the_pen() {
        let (dir, mut open) = fresh();
        draw(&mut open, STROKE, "brush", &[([10.0, 10.0], None), ([90.0, 10.0], None)], false);
        let layer = open.selected.clone().unwrap();
        // The drawing, a Hold on fours, and a move of ten for each frame.
        let mut before = layer.clone();
        for (kind, name, keys) in [(cmd::HOLD, cmd::HOLD_FOR, [(0, 4.0), (40, 4.0)]), ("core.transform", "x", [(0, 0.0), (40, 400.0)])] {
            let scene = open.editor.scene().clone();
            let (change, id) = cmd::add_graph_node(&scene, &Id::root(), studio_model::Node::new(kind), None).unwrap();
            open.apply(Ok::<_, String>(change));
            for (frame, value) in keys {
                open.apply(cmd::add_keys(open.editor.scene(), &id, &[(name, value)], frame));
            }
            open.apply(cmd::set_ease(open.editor.scene(), &[(id.clone(), 0)], None, studio_model::Ease::Sharp));
            open.apply(cmd::apply(open.editor.scene(), &id, &before));
            before = id;
        }
        open.auto_create = true;
        open.player.seek(6);
        draw(&mut open, STROKE, "brush", &[([200.0, 100.0], None), ([300.0, 100.0], None)], false);
        let scene = open.editor.scene();
        let cel = &scene.cels[scene.cel_at(&layer, 4).unwrap()];
        let stroke = cel.art.as_ref().unwrap().strokes.last().unwrap();
        // It shows on frame 6, which moves the drawing of frame 4 by 60.
        assert_eq!((open.frame(), stroke.points[0].path.position[0].round()), (4, 140.0));
        assert_ne!(scene.cel_at(&layer, 3), scene.cel_at(&layer, 4));
        // The move comes after the Hold, so its own keyframes are on frame 6.
        open.select_node(before, None);
        assert_eq!(open.frame(), 6);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_outline_with_a_gap_can_be_closed_filled_recolored_and_emptied() {
        let dir = std::env::temp_dir().join(format!("studio-app-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        create_drawn(&dir);
        let mut open = Open::load(&dir, 0, Registry::builtin()).unwrap();
        let color = |r| Color::Fixed { space: "linear-srgb".into(), rgba: [r, 0.0, 0.0, 1.0] };
        set(&mut open, STROKE, &[("size", Value::float(4.0)), ("lightest", Value::float(100.0)), ("color", color(0.0).write())]);
        set(&mut open, FILL, &[("gap", Value::float(10.0)), ("color", color(0.2).write())]);
        let art = |open: &Open| current_cel(open).unwrap().art.clone().unwrap();
        let fill = |open: &mut Open, p: [f32; 2], remove: bool| draw(open, FILL, "fill", &[(p, None)], remove);
        // Three sides of a square, and then the last one with a wide opening.
        for path in [vec![[300.0, 100.0], [100.0, 100.0], [100.0, 300.0], [300.0, 300.0]], vec![[300.0, 100.0], [300.0, 160.0]], vec![[300.0, 300.0], [300.0, 240.0]]] {
            let mut all = vec![(path[0], None)];
            for pair in path.windows(2) {
                all.extend((1..=40).map(|i| ([0, 1].map(|k| pair[0][k] + (pair[1][k] - pair[0][k]) * i as f32 / 40.0), None)));
            }
            draw(&mut open, STROKE, "brush", &all, false);
        }
        fill(&mut open, [200.0, 200.0], false);
        assert!(open.hint.as_ref().unwrap().0.contains("isn't closed"));
        assert_eq!((art(&open).lines.len(), art(&open).fills.len()), (3, 0));

        draw(&mut open, FILL, "line", &[([300.0, 150.0], None), ([302.0, 200.0], None), ([300.0, 250.0], None)], false);
        fill(&mut open, [200.0, 200.0], false);
        assert_eq!(open.hint, None);
        assert_eq!((art(&open).fills.len(), art(&open).lines.len()), (1, 4));
        set(&mut open, FILL, &[("gap", Value::float(10.0)), ("color", color(0.8).write())]);
        fill(&mut open, [120.0, 280.0], false);
        let fills = art(&open).fills;
        assert_eq!((fills.len(), &fills[0].color), (1, &color(0.8)));

        open.save().unwrap();
        assert_eq!(Open::load(&dir, 0, Registry::builtin()).unwrap().editor.scene(), open.editor.scene());
        fill(&mut open, [200.0, 200.0], true);
        assert_eq!(art(&open).fills.len(), 0);
        fill(&mut open, [200.0, 200.0], true);
        assert!(open.hint.is_some());
        open.undo(false);
        assert_eq!(art(&open).fills, fills);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Runs redraws of a 1000 x 700 window that only holds the picture.
    struct Screen {
        ctx: egui::Context,
        time: f64,
    }

    impl Screen {
        fn redraw(&mut self, open: &mut Open, events: Vec<egui::Event>) {
            self.time += 0.1;
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0)));
            let input = egui::RawInput { screen_rect, events, time: Some(self.time), ..Default::default() };
            let time = self.time;
            let mut output = self.ctx.run_ui(input, |ui| {
                open.keys(ui, time);
                open.space(ui, time, false);
                open.look_at_media(ui);
                open.hear(ui, time);
                egui::CentralPanel::no_frame().show(ui, |ui| open.view(ui, &mut Err("no graphics card".into()), time));
            });
            output.textures_delta.clear();
        }
        fn button(&mut self, open: &mut Open, at: egui::Pos2, pressed: bool) {
            let modifiers = Modifiers::NONE;
            self.redraw(open, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers }]);
        }
        /// Presses at the first place in the picture, and releases at the last.
        fn drag(&mut self, open: &mut Open, path: &[[f32; 2]]) {
            let place = |open: &Open, p: [f32; 2]| {
                let (view, page) = (open.viewport.rect(), open.project.resolution.map(|n| n as f32));
                view.center() + (egui::Vec2::from(p) - egui::Vec2::from(page) / 2.0) * open.viewport.zoom()
            };
            let mut at = place(open, path[0]);
            // The pointer is there for a moment before the press.
            for _ in 0..2 {
                self.redraw(open, vec![egui::Event::PointerMoved(at)]);
            }
            self.time += 1.0;
            self.button(open, at, true);
            for p in &path[1..] {
                at = place(open, *p);
                self.redraw(open, vec![egui::Event::PointerMoved(at)]);
            }
            self.button(open, at, false);
        }
        fn key(&mut self, open: &mut Open, key: Key) {
            for pressed in [true, false] {
                self.redraw(open, vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
            }
        }
    }

    #[test]
    fn deformers_are_set_up_and_animated_with_their_own_tools() {
        let dir = std::env::temp_dir().join(format!("studio-app-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        create_drawn(&dir);
        let mut open = Open::load(&dir, 0, Registry::builtin()).unwrap();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        for _ in 0..3 {
            screen.redraw(&mut open, vec![]);
        }
        let add = |open: &mut Open, kind: &str| {
            let scene = open.editor.scene();
            let node = crate::search::new_node(open.compiler.registry().get(kind, 1).unwrap(), open.project.resolution, 0);
            let (change, layer) = cmd::add_layer(scene, &Id::root(), kind).unwrap();
            let change = change.then(scene, |s| cmd::add_effect(s, &layer, node, 0).map(|t| t.0));
            assert!(open.apply(change), "{:?}", open.hint);
            open.select(layer.clone());
            layer
        };
        let numbers = |open: &Open, layer: &Id, frame: i32, wanted: &[&str]| -> Vec<i32> {
            let all = open.compiler.registry().numbers(&open.editor.scene().effect_at(layer, frame).unwrap());
            wanted.iter().map(|w| all.iter().find(|n| n.0 == *w).unwrap().2.round() as i32).collect()
        };
        let node = |open: &Open, layer: &Id| open.editor.scene().effect_at(layer, 0).unwrap().node.clone();

        // A new curve starts with drawing it. Clicks add points, and Enter finishes.
        let curve = add(&mut open, "core.curve");
        for p in [[400.0, 500.0], [800.0, 500.0], [1200.0, 500.0]] {
            screen.drag(&mut open, &[p]);
        }
        assert!(node(&open, &curve).params.iter().any(|p| p.0 == "draft"));
        screen.key(&mut open, Key::Enter);
        let saved = node(&open, &curve).params;
        assert_eq!(saved.iter().map(|p| &*p.0).collect::<Vec<_>>(), ["curve"], "{:?}", open.hint);
        // Moving a point before there are keyframes changes every frame.
        screen.drag(&mut open, &[[800.0, 500.0], [800.0, 550.0], [800.0, 600.0]]);
        assert_eq!(numbers(&open, &curve, 7, &["x1", "y1", "y0"]), [0, 100, 0]);
        // With a keyframe, moving it on another frame adds one there.
        open.insert_keys();
        open.player.seek(10);
        screen.drag(&mut open, &[[800.0, 600.0], [850.0, 600.0], [900.0, 400.0]]);
        assert_eq!(numbers(&open, &curve, 0, &["x1", "y1"]), [0, 100]);
        assert_eq!(numbers(&open, &curve, 10, &["x1", "y1"]), [100, -100]);
        assert_eq!(node(&open, &curve).keys["y1"].len(), 2);
        // A drag is one step.
        open.undo(false);
        assert_eq!(numbers(&open, &curve, 10, &["x1", "y1"]), [0, 100]);

        // A mesh starts with dragging its frame.
        open.player.seek(0);
        let mesh = add(&mut open, "core.mesh");
        screen.drag(&mut open, &[[400.0, 300.0], [500.0, 500.0], [1000.0, 900.0]]);
        assert_eq!(node(&open, &mesh).params.iter().map(|p| &*p.0).collect::<Vec<_>>(), ["frame"], "{:?}", open.hint);
        screen.drag(&mut open, &[[600.0, 500.0], [620.0, 500.0], [640.0, 470.0]]);
        assert_eq!(numbers(&open, &mesh, 0, &["x1_1", "y1_1", "x2_1"]), [40, -30, 0]);
        // Undoing both steps goes back to setting it up.
        open.undo(false);
        open.undo(false);
        assert!(node(&open, &mesh).params.is_empty());
        screen.redraw(&mut open, vec![]);
        assert!(open.controls.takes_keys());
        // A displacement is one step for each stroke. Its keyframes hold all of it.
        let warp = add(&mut open, "core.displace");
        let most = |open: &Open, frame: i32| {
            let scene = open.editor.scene();
            let list = open.compiler.registry().lists(&scene.effect_at(&warp, frame).unwrap()).remove(0).1;
            list.iter().fold(0.0, |most: f32, n| most.max(n.abs()))
        };
        screen.drag(&mut open, &[[600.0, 500.0], [640.0, 500.0], [700.0, 500.0]]);
        let first = most(&open, 0);
        assert!(first > 30.0 && node(&open, &warp).keys.is_empty(), "{first} {:?}", open.hint);
        open.insert_keys();
        open.player.seek(10);
        screen.drag(&mut open, &[[600.0, 500.0], [640.0, 500.0], [700.0, 500.0]]);
        assert_eq!(node(&open, &warp).keys["warp"].len(), 2);
        let (between, last) = (most(&open, 5), most(&open, 10));
        assert!(first < between && between < last && most(&open, 0) == first, "{first} {between} {last}");
        open.undo(false);
        assert_eq!(most(&open, 10), first);
        open.player.seek(0);
        // Drawing still works with a drawing selected.
        let drawing = open.editor.scene().layers.iter().find(|(_, l)| l.name == "layer 1").unwrap().0.clone();
        open.select(drawing);
        screen.drag(&mut open, &[[600.0, 500.0], [700.0, 500.0], [800.0, 470.0]]);
        assert_eq!(current_cel(&open).unwrap().art.as_ref().unwrap().strokes.len(), 1);
        open.save().unwrap();
        assert_eq!(Open::load(&dir, 0, Registry::builtin()).unwrap().editor.scene(), open.editor.scene());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An open project with one empty drawing.
    #[test]
    fn lip_sync_picks_the_drawings_and_makes_the_block_long_enough() {
        let (dir, mut open) = fresh();
        let layer = open.selected.clone().unwrap();
        let scene = open.editor.scene().clone();
        let block = scene.layers[&layer].blocks[0].clone();
        let node = crate::search::new_node(open.compiler.registry().get("core.lipSync", 1).unwrap(), [1920, 1080], 0);
        let (change, id) = cmd::add_timing(&scene, &scene.blocks[&block].places, node).unwrap();
        assert!(open.apply(Ok::<_, String>(change)));
        let target = Target { id: id.clone(), layer: Some(layer.clone()) };
        // With nothing to listen to, it says so.
        open.start_job(target.clone(), studio_compiler::Job::Mouths { layer: layer.clone(), words: String::new(), english: true, extra: true }, 0);
        assert!(!open.speech.busy());
        let heard = [(0.0, "X"), (0.5, "B"), (1.0, "X"), (1.5, "B")].map(|(at, name)| (at, name.to_string()));
        open.finish_job(&target, 0, heard.to_vec());
        assert_eq!(open.editor.scene().blocks[&block].visible_length, 37, "{:?}", open.hint);
        let info = |open: &Open, frame: i32| crate::info::info(open.editor.scene(), open.compiler.registry(), Some(&layer), Some(&id), frame);
        assert_eq!((info(&open, 13).drawing, info(&open, 13).missing), ("B (not drawn yet)".into(), true));
        // The new drawing shows everywhere that its mouth does.
        open.player.seek(13);
        open.new_drawing();
        let cel = open.editor.scene().cel_at(&layer, 13).cloned();
        assert!(cel.is_some() && cel.as_ref() == open.editor.scene().cel_at(&layer, 36) && open.editor.scene().cel_at(&layer, 25).is_none());
        let shown = info(&open, 36);
        assert_eq!((shown.drawing.as_str(), shown.missing, shown.path.last().unwrap().as_str()), ("B", false, "Lip-Sync"));
        // The mouths and the length are one step.
        open.undo(false);
        open.undo(false);
        assert_eq!((open.editor.scene().blocks[&block].visible_length, open.editor.scene().nodes[&id].timings().len()), (1, 0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn fresh() -> (PathBuf, Open) {
        let dir = std::env::temp_dir().join(format!("studio-app-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        create_drawn(&dir);
        let open = Open::load(&dir, 0, Registry::builtin()).unwrap();
        (dir, open)
    }
    /// The types of the nodes in the drawing that shows on the selected layer.
    fn parts(open: &Open) -> Vec<String> {
        let scene = open.editor.scene();
        let block = scene.active_block(open.selected.as_ref().unwrap(), open.player.frame()).unwrap().block;
        scene.groups[&block.places].nodes.iter().map(|n| scene.nodes[n].kind.clone()).collect()
    }
    const LINE: [([f32; 2], Option<f32>); 3] = [([10.0, 10.0], None), ([50.0, 40.0], None), ([90.0, 10.0], None)];

    #[test]
    fn nodes_are_selected_by_the_timeline_the_menu_and_the_keys() {
        let (dir, mut open) = fresh();
        let layer = open.selected.clone().unwrap();
        let kind = |open: &Open| open.kind().unwrap().0;
        assert_eq!(kind(&open), STROKE);
        open.pick(Pick::Part(layer.clone(), FILL.into()));
        assert_eq!(kind(&open), FILL);
        // Clicking the row again goes back to the strokes.
        open.pick(Pick::Row(layer.clone()));
        assert_eq!(kind(&open), STROKE);
        // The letter of another node's tool selects that node.
        assert!(open.tool_key('L') && !open.tool_key('Z'));
        open.choose_tool();
        assert_eq!((kind(&open), open.controls.tool().unwrap().name), (FILL.into(), "line"));
        // The tool stays for the next layer with drawings.
        open.pick(Pick::Row(layer));
        assert!(open.tool_key('E'));
        open.new_row(NewRow::Layer, open.selected.clone());
        open.new_drawing();
        open.choose_tool();
        assert_eq!((kind(&open), open.controls.tool().unwrap().name), (STROKE.into(), "eraser"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_tagged_nodes_of_the_selected_group_show_over_the_picture() {
        let (dir, mut open) = fresh();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let legs = open.selected.clone().unwrap();
        let change = |open: &mut Open, change: Result<Transaction, cmd::Refused>| assert!(open.apply(change), "{:?}", open.hint);
        let tag = |open: &mut Open, id: &Id, tag: Tag| {
            let t = cmd::set_tagged(open.editor.scene(), std::slice::from_ref(id), Some(tag));
            change(open, t);
        };
        // A group with the drawing, an effect on a layer, and one only in the graph.
        let scene = open.editor.scene().clone();
        let (t, tilt) = cmd::add_layer(&scene, &Id::root(), "tilt").unwrap();
        let t = t.then(&scene, |s| cmd::add_effect(s, &tilt, Node::new("core.transform"), 0).map(|t| t.0));
        change(&mut open, t);
        let (t, runner) = cmd::group_items(open.editor.scene(), &[tilt.clone(), legs.clone()], "Runner").unwrap();
        change(&mut open, Ok(t));
        let (t, blur) = cmd::add_graph_node(open.editor.scene(), &runner, Node::new("core.blur"), None).unwrap();
        change(&mut open, Ok(t));
        tag(&mut open, &tilt, Tag::Mint);
        tag(&mut open, &legs, Tag::Orange);
        tag(&mut open, &blur, Tag::Grape);

        let names = |open: &mut Open, screen: &mut Screen| -> Option<String> {
            screen.redraw(open, vec![]);
            let (group, layer) = open.listed()?;
            assert!(open.list_rect.is_positive());
            let nodes = menu::tagged(open.editor.scene(), open.compiler.registry(), &group, layer.as_ref());
            Some(nodes.into_iter().map(|n| n.0.name).collect::<Vec<_>>().join(", "))
        };
        // Presses a row of the list.
        let press = |open: &mut Open, screen: &mut Screen, row: f32| {
            screen.redraw(open, vec![]);
            let at = open.list_rect.min + vec2(17.0, 8.0 + 20.0 + 2.0 + 13.0 + row * 28.0);
            for _ in 0..2 {
                screen.redraw(open, vec![egui::Event::PointerMoved(at)]);
            }
            screen.button(open, at, true);
            screen.button(open, at, false);
        };
        open.select_row(legs.clone());
        assert_eq!(names(&mut open, &mut screen).as_deref(), Some("Brush"));
        // The parts of a drawing don't hide it.
        open.pick(Pick::Part(legs.clone(), FILL.into()));
        assert_eq!(names(&mut open, &mut screen).as_deref(), Some("Brush"));
        press(&mut open, &mut screen, 0.0);
        assert_eq!(open.part, STROKE);
        assert_eq!(current_cel(&open).map_or(0, |c| c.art.as_ref().map_or(0, |a| a.strokes.len())), 0, "nothing is drawn under it");
        // Up to the group, which has them by color.
        press(&mut open, &mut screen, -1.0);
        assert_eq!(open.selected.as_ref(), Some(&runner));
        assert_eq!(names(&mut open, &mut screen).as_deref(), Some("legs, tilt, Fast blur").map(|n| n.replace("legs", &menu::title(open.editor.scene(), &legs))).as_deref());
        // Picking something in it keeps it, and a drawing opens.
        for (row, selected, node) in [(1.0, &tilt, None), (2.0, &runner, Some(&blur))] {
            press(&mut open, &mut screen, row);
            assert!(open.listed().is_some_and(|l| l.0 == runner));
            assert_eq!((open.selected.as_ref(), open.node.as_ref()), (Some(selected), node));
        }
        press(&mut open, &mut screen, 0.0);
        assert_eq!((open.selected.as_ref(), open.listed().unwrap().1), (Some(&legs), Some(legs.clone())));
        // Without a group, there is no list.
        open.select_row(tilt.clone());
        assert_eq!(names(&mut open, &mut screen), None);
        assert!(!open.list_rect.is_positive());
        open.select_row(runner.clone());
        assert!(names(&mut open, &mut screen).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_erasers_letter_goes_back_to_the_tool_before() {
        let (dir, mut open) = fresh();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let layer = open.selected.clone().unwrap();
        let mut press = |open: &mut Open, key| {
            screen.key(open, key);
            (open.kind().unwrap().0, open.controls.tool().unwrap().name)
        };
        let (stroke, fill, peg) = (|tool| (STROKE.to_string(), tool), |tool| (FILL.to_string(), tool), (cmd::DRAWING_PEG.to_string(), "peg"));
        assert_eq!(press(&mut open, Key::B), stroke("brush"));
        for _ in 0..2 {
            assert_eq!(press(&mut open, Key::E), stroke("eraser"));
            assert_eq!(press(&mut open, Key::E), stroke("brush"));
        }
        // Other letters only pick their tool.
        assert_eq!([press(&mut open, Key::B), press(&mut open, Key::P), press(&mut open, Key::E), press(&mut open, Key::E)], [stroke("brush"), peg.clone(), stroke("eraser"), peg]);
        // It also goes back to another node.
        assert_eq!([press(&mut open, Key::L), press(&mut open, Key::E), press(&mut open, Key::E)], [fill("line"), stroke("eraser"), fill("line")]);
        // But not to another layer.
        press(&mut open, Key::E);
        open.new_row(NewRow::Layer, open.selected.clone());
        open.new_drawing();
        assert_ne!(open.selected.as_ref(), Some(&layer));
        assert_eq!(press(&mut open, Key::E), stroke("brush"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_brush_from_the_graph_is_drawn_with_before_it_is_on_the_timeline() {
        for preset in [false, true] {
            let (dir, mut open) = fresh();
            let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
            for _ in 0..3 {
                screen.redraw(&mut open, vec![]);
            }
            let scene = open.editor.scene().clone();
            let root = Id::root();
            let (change, item) = if preset { cmd::add_free_preset(&scene, &root, &Preset::drawing_id(), "legs", None) } else { cmd::add_free_drawing(&scene, &root, Node::new(STROKE), None) }.unwrap();
            assert!(open.apply(Ok::<_, String>(change)));
            // It isn't in the picture yet, and says so.
            if preset { open.select_row(item.clone()) } else { open.select_node(item.clone(), None) }
            screen.key(&mut open, Key::B);
            screen.redraw(&mut open, vec![]);
            screen.drag(&mut open, &[[400.0, 500.0], [700.0, 600.0]]);
            assert!(open.hint.take().unwrap().0.contains("connected"));
            let shown = cmd::show(open.editor.scene(), &item);
            assert!(open.apply(shown));
            if preset { open.select_row(item.clone()) } else { open.select_node(item.clone(), None) }
            let layers = open.editor.scene().layers.len();
            let brush = open.editor.scene().main_node(&item).unwrap().clone();
            let strokes = |open: &Open, frame| {
                let scene = open.editor.scene();
                scene.effect_at(&brush, frame).and_then(|e| e.cel).map(|c| scene.cels[c].art.as_ref().unwrap().strokes.len())
            };
            screen.key(&mut open, Key::B);
            open.player.seek(5);
            screen.redraw(&mut open, vec![]);
            screen.drag(&mut open, &[[400.0, 500.0], [700.0, 600.0], [1000.0, 500.0]]);
            assert_eq!((strokes(&open, 0), strokes(&open, 30), open.editor.scene().layers.len()), (Some(1), Some(1), layers), "{:?}", open.hint);
            // The next drawing gives both of them frames.
            screen.key(&mut open, Key::N);
            assert_eq!((strokes(&open, 4), strokes(&open, 5), open.editor.scene().layers.len()), (Some(1), Some(0), layers + 1), "{:?}", open.hint);
            screen.drag(&mut open, &[[400.0, 300.0], [700.0, 200.0]]);
            assert_eq!((strokes(&open, 4), strokes(&open, 5)), (Some(1), Some(1)));
            open.undo(false);
            open.undo(false);
            assert_eq!((strokes(&open, 30), open.editor.scene().layers.len()), (Some(1), layers));
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn layers_and_groups_have_shortcuts() {
        let (dir, mut open) = fresh();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let mut press = |open: &mut Open, key| {
            let modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
            let event = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            screen.redraw(open, vec![egui::Event::ModifiersChanged(modifiers), event(true)]);
            screen.redraw(open, vec![event(false), egui::Event::ModifiersChanged(Modifiers::NONE)]);
            open.selected.clone().unwrap()
        };
        let rows = |open: &Open, group: &Id| open.editor.scene().groups[group].rows.clone();
        let old = rows(&open, &Id::root());
        // Above what is selected, and into a group.
        let group = press(&mut open, Key::G);
        assert_eq!(rows(&open, &Id::root()), [vec![group.clone()], old.clone()].concat());
        let first = press(&mut open, Key::N);
        let second = press(&mut open, Key::N);
        let inner = press(&mut open, Key::G);
        assert_eq!(rows(&open, &group), [inner.clone(), second, first]);
        assert!(open.editor.scene().groups.contains_key(&inner));
        for _ in 0..4 {
            open.undo(false);
        }
        assert_eq!(rows(&open, &Id::root()), old);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn brackets_always_change_the_size_of_a_brush() {
        let (dir, mut open) = fresh();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let size = |open: &Open, name: &str| open.tool_values[STROKE].iter().find(|(k, _)| k == name).map(|v| v.1.as_float().unwrap());
        screen.key(&mut open, Key::B);
        screen.key(&mut open, Key::CloseBracket);
        assert_eq!((size(&open, "size"), size(&open, "eraser")), (Some(9.0), None));
        screen.key(&mut open, Key::E);
        screen.key(&mut open, Key::OpenBracket);
        assert_eq!((size(&open, "size"), size(&open, "eraser")), (Some(9.0), Some(26.0)));
        // A tool without a size, and a node without one.
        for key in [Key::P, Key::G] {
            let before = size(&open, "size").unwrap();
            screen.key(&mut open, key);
            screen.key(&mut open, Key::CloseBracket);
            assert!(size(&open, "size").unwrap() > before);
            assert!(open.hint.as_ref().unwrap().0.starts_with("Brush size: "));
        }
        assert_eq!(size(&open, "eraser"), Some(26.0));
        for _ in 0..40 {
            screen.key(&mut open, Key::OpenBracket);
        }
        assert_eq!(size(&open, "size"), Some(0.5));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_space_bar_moves_the_view_or_plays() {
        let (dir, mut open) = fresh();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let space = |pressed| egui::Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        let strokes = |open: &Open| current_cel(open).map_or(0, |c| c.art.as_ref().map_or(0, |a| a.strokes.len()));
        screen.key(&mut open, Key::B);
        let center = |open: &Open| open.viewport.center();
        let before = center(&open);
        screen.redraw(&mut open, vec![space(true)]);
        assert!(!open.player.playing());
        screen.drag(&mut open, &[[400.0, 400.0], [500.0, 400.0], [700.0, 400.0]]);
        // Holding the key repeats it.
        screen.redraw(&mut open, vec![space(true)]);
        screen.redraw(&mut open, vec![space(false)]);
        assert!(center(&open)[0] < before[0] - 100.0, "{:?}", center(&open));
        assert!(!open.player.playing() && strokes(&open) == 0 && !open.moving);
        // Drawing works again after that.
        screen.drag(&mut open, &[[400.0, 400.0], [500.0, 400.0], [700.0, 400.0]]);
        assert_eq!(strokes(&open), 1);
        // A tap plays and pauses.
        screen.key(&mut open, Key::Space);
        assert!(open.player.playing());
        screen.key(&mut open, Key::Space);
        assert!(!open.player.playing());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_side_button_of_a_pen_opens_the_menu() {
        use pen::Phase::{Down, Hover, Up};
        let (dir, mut open) = fresh();
        let mut screen = Screen { ctx: egui::Context::default(), time: 0.0 };
        let mut side = pen::Side::default();
        for reports in [&[(Hover, 400.0, true), (Hover, 400.0, false)][..], &[(Hover, 500.0, true), (Down, 500.0, true), (Up, 500.0, false)]] {
            for _ in 0..2 {
                screen.redraw(&mut open, vec![egui::Event::PointerMoved(pos2(reports[0].1, 300.0))]);
            }
            pen::tests::send(&mut side, reports);
            for _ in 0..3 {
                let mut input = egui::RawInput::default();
                side.add_to(&mut input, 1.0, Modifiers::NONE);
                screen.redraw(&mut open, input.events);
            }
            assert!(open.menu.is_some(), "{reports:?}");
            open.menu = None;
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_layer_moves_in_steps_from_the_menu() {
        let (dir, mut open) = fresh();
        let layer = open.selected.clone().unwrap();
        let ctx = egui::Context::default();
        let count = |open: &Open, kind: &str| open.editor.scene().nodes.values().filter(|n| n.kind == kind).count();
        let block = open.editor.scene().layers[&layer].blocks[0].clone();
        assert!(open.apply(cmd::resize_block(open.editor.scene(), &block, 20)));
        assert!(open.apply(cmd::cel_for_stroke(open.editor.scene(), &layer, 4, true).map(|c| c.0)));
        open.run(&ctx, menu::Command::Step { marks: false });
        assert_eq!((count(&open, cmd::TIMED_TRANSFORM), count(&open, cmd::PEG), count(&open, cmd::TIMING_MARKS)), (1, 1, 0));
        // The peg is selected, and its handles work on what is selected after that.
        assert_eq!(open.target().unwrap().effect(open.editor.scene(), 0).unwrap().node.kind, cmd::PEG);
        let peg = open.node.clone().unwrap();
        assert!(open.apply(cmd::set_param(open.editor.scene(), &peg, "x", Value::float(30.0))));
        let at = |open: &Open, frame: i32| {
            let scene = open.editor.scene();
            open.compiler.to_picture(&open.compiler.route(scene, &layer, frame).unwrap(), [0.0; 2]).unwrap()[0]
        };
        assert_eq!([at(&open, 3), at(&open, 4)], [0.0, 30.0]);
        // One step back takes all of it away.
        open.editor.undo();
        open.editor.undo();
        assert_eq!(count(&open, cmd::TIMED_TRANSFORM), 0);
        // A mark counts on the frame it is made on, so there is something to see.
        open.player.seek(6);
        (open.selected, open.node) = (Some(layer.clone()), None);
        open.run(&ctx, menu::Command::Step { marks: true });
        let peg = open.node.clone().unwrap();
        assert!(open.apply(cmd::set_param(open.editor.scene(), &peg, "x", Value::float(30.0))));
        assert_eq!([at(&open, 5), at(&open, 6)], [0.0, 30.0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_layer_can_be_attached_to_a_peg_from_the_menu() {
        let (dir, mut open) = fresh();
        let arm = open.selected.clone().unwrap();
        // P adds the node that has them.
        assert!(open.tool_key('P'));
        assert_eq!(parts(&open), [STROKE, FILL, cmd::DRAWING_PEG, cmd::COMPOSITE]);
        draw(&mut open, cmd::DRAWING_PEG, "peg", &[([100.0, 100.0], Some(0.5)), ([120.0, 90.0], Some(0.5))], false);
        let pegs = |open: &Open| current_cel(open).unwrap().art.as_ref().unwrap().pegs.clone();
        assert_eq!((pegs(&open).len(), pegs(&open)[0].at), (1, [120.0, 90.0]));
        // Pressing on it takes it along instead of making another one.
        open.new_row(NewRow::Layer, open.selected.clone());
        open.new_drawing();
        let sword = open.selected.clone().unwrap();
        assert_eq!(crate::fields::pegs(open.editor.scene())[0].0, "layer 1 / peg-1");
        let ctx = egui::Context::default();
        open.run(&ctx, menu::Command::Follow { kind: "core.twoPoints".into(), pegs: vec![("first", cmd::peg_reference(&arm, "peg-1")), ("second", cmd::peg_reference(&arm, "peg-1"))] });
        assert_eq!(open.kind().unwrap().0, "core.twoPoints");
        open.undo(false);
        open.pick(Pick::Row(sword.clone()));
        open.run(&ctx, menu::Command::Follow { kind: cmd::FOLLOW_PEG.into(), pegs: vec![("peg", cmd::peg_reference(&arm, "peg-1"))] });
        let node = open.target().unwrap();
        assert_eq!(node.effect(open.editor.scene(), 0).unwrap().node.kind, cmd::FOLLOW_PEG);
        open.pick(Pick::Row(arm));
        draw(&mut open, cmd::DRAWING_PEG, "peg", &[([120.0, 90.0], None)], false);
        // Without the handles that the window finds, that is a second peg.
        assert_eq!(pegs(&open).len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn strokes_can_be_copied_to_another_drawing_or_window() {
        let (dir, mut open) = fresh();
        let ctx = egui::Context::default();
        let strokes = |open: &Open| current_cel(open).unwrap().art.as_ref().unwrap().strokes.clone();
        draw(&mut open, STROKE, "brush", &LINE, false);
        let before = strokes(&open);
        open.copy(&ctx, true);
        assert!(strokes(&open).is_empty());
        open.copy(&ctx, false);
        assert!(open.hint.take().unwrap().0.contains("nothing here to copy"));
        // On an empty frame, pasting can start a drawing, like the brush.
        open.player.seek(6);
        open.paste(None);
        assert!(open.hint.take().is_some());
        open.auto_create = true;
        open.paste(Some("some other text"));
        assert_eq!((strokes(&open).len(), &strokes(&open)[0].points), (1, &before[0].points));
        assert_ne!(strokes(&open)[0].id, before[0].id);
        open.undo(false);
        assert!(current_cel(&open).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn presets_can_be_kept_changed_and_reset() {
        let (dir, mut open) = fresh();
        let layer = open.selected.clone().unwrap();
        let group = open.editor.scene().blocks.values().next().unwrap().places.clone();
        let added = cmd::add_graph_node(open.editor.scene(), &group, Node::new("core.boil"), [0.0; 2]).map(|t| t.0);
        assert!(open.apply(added));
        open.keep_preset(&layer, "Rough");
        // New drawings on this layer are made the same way, but not elsewhere.
        open.auto_create = true;
        open.player.seek(9);
        draw(&mut open, STROKE, "brush", &LINE, false);
        assert_eq!(parts(&open).len(), 4);
        open.new_row(NewRow::Layer, open.selected.clone());
        open.new_drawing();
        assert_eq!(parts(&open).len(), 3);
        // Changing the usual drawing. It is there after opening the project again.
        let id = Preset::drawing_id();
        open.change_preset(&id);
        assert!(open.presets.is_open());
        open.finish_preset();
        open.keep_preset(&layer, "drawing");
        assert!(!open.presets.is_open() && open.editor.scene().presets.len() == 2);
        open.save().unwrap();
        let mut again = Open::load(&dir, 0, Registry::builtin()).unwrap();
        again.new_row(NewRow::Layer, again.selected.clone());
        again.new_drawing();
        assert_eq!(parts(&again).len(), 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
