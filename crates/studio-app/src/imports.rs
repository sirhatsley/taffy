//! Getting pictures, sequences and videos into the project, and onto the timeline.

use crate::app::Open;
use crate::controls::{Target, changes_of};
use crate::timeline;
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use std::sync::mpsc;
use studio_compiler::{Done, MediaFile, MediaIs, MediaKind, Use};
use studio_media::{PICTURES, VIDEOS, classify};
use studio_model::{Id, Preset, Scene, Transaction, commands as cmd};

/// What to import, from a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Media { kind: MediaKind, folder: bool },
    Sound,
}

const CHOICES: [(&str, Choice); 5] = [
    ("Picture...", Choice::Media { kind: MediaKind::Picture, folder: false }),
    ("Picture sequence...", Choice::Media { kind: MediaKind::Series, folder: false }),
    ("Folder of pictures...", Choice::Media { kind: MediaKind::Series, folder: true }),
    ("Video...", Choice::Media { kind: MediaKind::Video, folder: false }),
    ("Sound...", Choice::Sound),
];

const REFER: &str = "The project then only knows where the files are. Without this, they are copied into the project folder, so that it can be moved and shared";

/// The switch for everything that is imported.
pub fn refer(ui: &mut Ui, on: &mut bool) {
    ui.checkbox(on, "Refer to files instead of copying").on_hover_text(REFER);
}

pub fn menu(ui: &mut Ui, refers: &mut bool) -> Option<Choice> {
    ui.set_min_width(220.0);
    let mut picked = None;
    for (name, choice) in CHOICES {
        if ui.button(name).clicked() {
            picked = Some(choice);
            ui.close();
        }
    }
    ui.separator();
    refer(ui, refers);
    picked
}

/// Where imported files go.
#[derive(Clone, Debug)]
pub enum To {
    /// On the timeline, beside what is on a layer already.
    Timeline { layer: Option<Id>, frame: i32 },
    /// To the node that asked for them, with the ID of its request.
    Node { target: Target, frame: i32, id: String },
}

struct Run {
    to: To,
    /// The scene that it is for.
    scene: Id,
    result: mpsc::Receiver<Result<Vec<MediaFile>, String>>,
}

#[derive(Default)]
pub struct Imports {
    /// Refers to files where they are, instead of copying them.
    pub refer: bool,
    running: Vec<Run>,
    /// What the library had when the picture was drawn last.
    seen: u64,
    /// The scene whose pictures were asked for already.
    prepared: Option<Scene>,
}

impl Imports {
    pub fn busy(&self) -> bool {
        !self.running.is_empty()
    }
}

/// Whether the drawings on a layer have a picture, so that more can go there.
fn takes_pictures(scene: &Scene, layer: &Id) -> bool {
    let placed = scene.placed_on(layer);
    let has = |id: &&Id| scene.nodes_in(id).into_iter().chain([*id]).any(|n| scene.nodes.get(n).is_some_and(|n| n.kind == cmd::BITMAP));
    !placed.is_empty() && placed.iter().all(has)
}

impl Open {
    pub fn import(&mut self, choice: Choice, layer: Option<Id>, frame: i32) {
        match choice {
            Choice::Sound => self.choose_sounds(layer, frame),
            Choice::Media { kind, folder } => self.choose_media(kind, folder, true, To::Timeline { layer, frame }),
        }
    }

    /// Lets the user pick files, and imports them.
    pub fn choose_media(&mut self, kind: MediaKind, folder: bool, several: bool, to: To) {
        let dialog = rfd::FileDialog::new();
        let paths = if folder {
            dialog.set_title("Choose a folder of pictures").pick_folder().map(|p| vec![p])
        } else {
            let (title, name, kinds) = match kind {
                MediaKind::Picture => ("Choose pictures", "Pictures", PICTURES),
                MediaKind::Series => ("Choose the first of a numbered series, or several pictures", "Pictures", PICTURES),
                MediaKind::Video => ("Choose a video", "Videos", VIDEOS),
            };
            let dialog = dialog.set_title(title).add_filter(name, kinds).add_filter("All files", &["*"]);
            if several { dialog.pick_files() } else { dialog.pick_file().map(|p| vec![p]) }
        };
        if let Some(paths) = paths {
            self.import_media(kind, paths, to);
        }
    }

    /// Files that were dropped on the window.
    pub fn import_dropped(&mut self, paths: Vec<PathBuf>) {
        let (layer, frame) = (self.layer().ok(), self.frame());
        match classify(&paths) {
            Some(kind) => self.import_media(kind, paths, To::Timeline { layer, frame }),
            None => {
                // Several videos, or a mix, one by one.
                let (media, others): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| classify(std::slice::from_ref(p)).is_some());
                for path in media {
                    if let Some(kind) = classify(std::slice::from_ref(&path)) {
                        self.import_media(kind, vec![path], To::Timeline { layer: None, frame });
                    }
                }
                if !others.is_empty() {
                    self.import_sounds(&others, layer, frame);
                }
            }
        }
    }

    pub fn import_media(&mut self, kind: MediaKind, paths: Vec<PathBuf>, to: To) {
        let (dir, copy) = (self.dir.clone(), !self.imports.refer);
        self.run_import(to, move || studio_media::import(&dir, kind, &paths, copy));
    }

    /// Copies files into the project that it only refers to now.
    pub fn keep_media(&mut self, kind: MediaKind, files: Vec<String>, to: To) {
        let dir = self.dir.clone();
        self.run_import(to, move || studio_media::keep(&dir, kind, &files));
    }

    fn run_import(&mut self, to: To, work: impl FnOnce() -> Result<Vec<MediaFile>, String> + Send + 'static) {
        let (send, result) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(work());
        });
        self.imports.running.push(Run { to, scene: self.editor.scene().info.id.clone(), result });
    }

    /// Takes in what was imported, and notices when files were read or changed.
    pub fn look_at_media(&mut self, ui: &Ui) {
        for run in std::mem::take(&mut self.imports.running) {
            match run.result.try_recv() {
                // It waits while another scene shows.
                Err(mpsc::TryRecvError::Empty) => self.imports.running.push(run),
                Err(mpsc::TryRecvError::Disconnected) => self.say("The files could not be imported"),
                Ok(Err(e)) => self.say(e),
                Ok(Ok(_)) if run.scene != self.editor.scene().info.id => self.say("The files were imported, but another scene is open now. Import them again to place them"),
                Ok(Ok(files)) => self.place_media(&run.to, files),
            }
        }
        if self.imports.busy() {
            ui.request_repaint_after(std::time::Duration::from_millis(60));
        }
        let version = self.library.version();
        if version != self.imports.seen {
            self.imports.seen = version;
            self.look_again();
        }
        let scene = self.editor.scene();
        if self.imports.prepared.as_ref().is_none_or(|s| !s.is_same(scene)) {
            self.imports.prepared = Some(scene.clone());
            self.library.prepare(cmd::pictures_in(scene));
        }
    }

    /// Puts imported files where they belong, as one step.
    pub fn place_media(&mut self, to: &To, files: Vec<MediaFile>) {
        match to {
            To::Node { target, frame, id } => {
                let change = self.media_change(self.editor.scene(), target, *frame, id, files);
                self.apply(change);
            }
            To::Timeline { layer, frame } => {
                let pictures: Vec<String> = files.iter().filter_map(|f| if let MediaIs::Picture { file } = &f.what { Some(file.clone()) } else { None }).collect();
                if let Some(first) = files.first().filter(|_| !pictures.is_empty()) {
                    return self.place_pictures(&first.name, &pictures, layer.as_ref(), *frame);
                }
                for file in files {
                    self.place_file(file, layer.as_ref(), *frame);
                }
            }
        }
    }

    fn media_change(&self, scene: &Scene, target: &Target, frame: i32, id: &str, files: Vec<MediaFile>) -> Result<Transaction, String> {
        let effect = target.effect(scene, frame).ok_or("The node that the files were for is gone")?;
        let with = Use { colors: &self.project.color_models, ..Use::new(scene) };
        let changes = self.compiler.done(&with, &effect, &Done::Files { id: id.into(), files });
        changes_of(&self.compiler, scene, target, frame, changes)
    }

    /// Pictures go on the selected layer if it is for pictures, or else on a new
    /// one. There, a single one stays until the end of the scene.
    fn place_pictures(&mut self, name: &str, files: &[String], layer: Option<&Id>, frame: i32) {
        let scene = self.editor.scene();
        if let Some(layer) = layer.filter(|l| takes_pictures(scene, l)) {
            let change = cmd::place_pictures(scene, layer, frame, files);
            if self.apply(change) {
                self.select_row(layer.clone());
            }
            return;
        }
        let (parent, place) = timeline::above(scene, layer.or(self.selected.as_ref()));
        let new = cmd::add_preset(scene, &parent, &Preset::bitmap_id(), &timeline::free_name(scene, name), frame);
        let change = new.and_then(|new| timeline::placed(scene, new, place)).and_then(|(t, layer)| {
            let t = t.then(scene, |s| cmd::place_pictures(s, &layer, frame, files))?;
            let last = scene.info.length - frame;
            let t = if files.len() == 1 && last > 1 {
                t.then(scene, |s| cmd::resize_block(s, &s.layers[&layer].blocks[0], last))?
            } else {
                t
            };
            Ok((Transaction { label: "Import picture".into(), ..t }, layer))
        });
        self.add_media_layer(change.map_err(|e| e.to_string()));
    }

    /// A sequence or a video gets a layer of its own.
    fn place_file(&mut self, file: MediaFile, layer: Option<&Id>, frame: i32) {
        let shows = if matches!(file.what, MediaIs::Video { .. }) { MediaKind::Video } else { MediaKind::Series };
        let scene = self.editor.scene();
        let Some(kind) = self.compiler.registry().newest_types().find(|k| k.files().contains(&shows)) else { return };
        let node = crate::search::new_node(kind, self.project.resolution, frame);
        let label = format!("Import {}", kind.label().to_lowercase());
        let name = file.name.clone();
        let make = || -> Result<(Transaction, Id), String> {
            let text = |e: cmd::Refused| e.to_string();
            let (parent, place) = timeline::above(scene, layer.or(self.selected.as_ref()));
            let new = cmd::add_layer(scene, &parent, &timeline::free_name(scene, &file.name)).map_err(text)?;
            let (t, layer) = timeline::placed(scene, new, place).map_err(text)?;
            let t = t.then(scene, |s| Ok(cmd::add_node(s, &layer, node, frame.max(0), 1)?.0)).map_err(text)?;
            let target = Target { id: layer.clone(), layer: None };
            let t = t.then(scene, |s| self.media_change(s, &target, frame.max(0), "files", vec![file]))?;
            Ok((Transaction { label, ..t }, layer))
        };
        let change = make();
        self.add_media_layer(change);
        let scene = self.editor.scene();
        let end = self.selected.iter().filter_map(|l| scene.layers.get(l)).flat_map(|l| &l.blocks).filter_map(|b| scene.blocks.get(b)).map(|b| b.end()).max();
        if self.hint.is_none() && end.is_some_and(|end| end > scene.info.length) {
            self.say(format!("\"{name}\" is longer than the scene. Only what is within the scene shows"));
        }
    }

    fn add_media_layer(&mut self, change: Result<(Transaction, Id), String>) {
        self.hint = None;
        match change {
            Ok((change, layer)) => {
                if self.apply(Ok::<_, String>(change)) {
                    self.select_row(layer);
                }
            }
            Err(e) => self.say(e),
        }
    }
}

/// What the status bar says while files are imported.
pub fn status(ui: &mut Ui) {
    ui.add(egui::Spinner::new().size(12.0));
    ui.weak("Importing...");
}
