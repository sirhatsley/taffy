use crate::area::Area;
use crate::geometry::Geometry;
use crate::color::{Image, MISSING, Swatches};
use crate::media::Media;
use crate::graph::{Expr, Files, Item, Known, Live, NOTHING, Place, Step, Tools, View, Walker};
use crate::node::{
    Changes, Data, Drag, Eval, Field, FieldInput, Gesture, GpuValue, MapResult, NodeType, Overlay, Pointer, Preview, Registry, Role, checked_output,
};
use crate::shader::Programs;
use crate::shape::{Kind, Shape, ShapeSet};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::cell::RefCell;
use std::sync::{Arc, LazyLock};
use studio_model::json::{Object, Value};
use studio_model::commands as cmd;
use studio_model::{Art, Cel, Color, ColorModel, Effect, Id, PathPoint, Problem, Scene, Stroke};

/// One frame, ready to upload. Together with the compiler's [`Geometry`], the
/// fields match the buffers in `host.wgsl`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Frames since the start of the scene.
    pub time: f32,
    /// Whether a shader uses the time, so that the picture can change without anything
    /// else here changing.
    pub moves: bool,
    /// The WGSL that draws this frame. Frames that need the same one share it.
    pub shader: Arc<str>,
    /// The generation of the geometry that this frame refers to.
    pub generation: u64,
    /// Front to back.
    pub layers: Vec<GpuLayer>,
    /// The area each layer can draw in. See `Frame::tiles`.
    pub areas: Vec<Area>,
    /// For each node of each layer, where its values start in `params`.
    pub slots: Vec<u32>,
    pub params: Vec<u32>,
    pub shapes: Vec<GpuShape>,
    /// Pictures from files, with the places of their three values in `params`. The
    /// renderer fills those in, since it decides where a picture goes.
    pub pictures: Vec<(u32, Arc<Image>)>,
    /// Things that couldn't be drawn. Everything else still is.
    pub problems: Vec<Problem>,
}

impl Frame {
    /// Whether this is the same picture as that of another frame, as where it is held.
    pub fn is_same_picture(&self, other: &Frame) -> bool {
        (self.time == other.time || !self.moves && !other.moves)
            && self.shader == other.shader
            && self.generation == other.generation
            && self.layers == other.layers
            && self.areas == other.areas
            && self.slots == other.slots
            && self.params == other.params
            && self.shapes == other.shapes
            && self.pictures.len() == other.pictures.len()
            && self.pictures.iter().zip(&other.pictures).all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuLayer {
    pub program: u32,
    pub slot: u32,
    /// For a layer from another frame, its color and opacity, from 0 to 255 each,
    /// with red in the lowest bits. Otherwise 0.
    pub tint: u32,
}

impl GpuLayer {
    /// The words for the shader.
    pub fn words(&self) -> [u32; 3] {
        [self.program, self.slot, self.tint]
    }
}

/// The onion skin: other frames that show behind the drawings on this one. It is
/// only for editing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Onion {
    /// The nearest first, since that one is in front.
    pub ghosts: Vec<Ghost>,
    /// Shows only what is in this row, which is a layer or a group.
    pub only: Option<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub frame: i32,
    /// Linear color, and opacity.
    pub tint: [f32; 4],
}

/// Which frames show the same picture, from [`Compiler::pictures`]: for each frame, the
/// first one that does. It is empty if every frame can have another one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pictures(Arc<[i32]>);

impl Pictures {
    /// The first frame that shows the same picture as this one.
    pub fn first(&self, frame: i32) -> i32 {
        usize::try_from(frame).ok().and_then(|i| self.0.get(i)).copied().unwrap_or(frame)
    }
    /// The first frame of the picture that comes some pictures later, or earlier.
    pub fn after(&self, frame: i32, pictures: i32) -> i32 {
        let mut at = self.first(frame);
        for _ in 0..pictures.unsigned_abs() {
            at = if pictures < 0 {
                self.first(at.saturating_sub(1))
            } else {
                // One past the end is no frame of the scene.
                let rest = usize::try_from(at).ok().and_then(|i| self.0.get(i..)).unwrap_or_default();
                at.saturating_add(rest.iter().take_while(|f| **f == at).count().max(1) as i32)
            };
        }
        at
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuShape {
    /// Premultiplied linear color.
    pub color: [f32; 4],
    pub kind: Kind,
    /// The shape's first curve.
    pub first: u32,
    /// Half the width of a pencil stroke.
    pub radius: f32,
    /// How many curves it has.
    pub count: u32,
}

impl GpuShape {
    /// The words for the shader.
    pub fn words(&self) -> [u32; 8] {
        let [r, g, b, a] = self.color.map(f32::to_bits);
        [r, g, b, a, self.kind as u32, self.first, self.radius.to_bits(), self.count]
    }
}

/// Converted shapes for each cel, kept while the cel doesn't change.
#[derive(Default)]
pub(crate) struct Shapes(HashMap<(Id, Option<String>), (Arc<Cel>, CelShapes)>);

#[derive(Clone, Default)]
pub(crate) struct CelShapes {
    pub strokes: Arc<ShapeSet>,
    pub fills: Arc<ShapeSet>,
}

impl CelShapes {
    pub fn none() -> &'static CelShapes {
        static NONE: LazyLock<CelShapes> = LazyLock::new(CelShapes::default);
        &NONE
    }
}

/// How the interface uses an effect or a drawing node.
#[derive(Clone, Copy)]
pub struct Use<'a> {
    pub scene: &'a Scene,
    pub colors: &'a BTreeMap<Id, ColorModel>,
    /// The size of a point on the screen, in the node's output.
    pub unit: f32,
    /// How much larger things are in the node's output than in the picture.
    pub scale: f32,
    /// The size of a pixel on the screen, in the picture.
    pub pixel: f32,
    /// Where the pointer is, in the node's output.
    pub pointer: Option<[f32; 2]>,
    /// The settings of the node's tools.
    pub tool_values: &'a Object,
    /// The tool being used, if that isn't the one from `Compiler::set_tool`.
    pub tool: Option<&'a str>,
}

static NO_MODELS: BTreeMap<Id, ColorModel> = BTreeMap::new();

impl<'a> Use<'a> {
    pub fn new(scene: &'a Scene) -> Use<'a> {
        Use { scene, colors: &NO_MODELS, unit: 1.0, scale: 1.0, pixel: 1.0, pointer: None, tool_values: &NOTHING, tool: None }
    }
}

impl Shapes {
    /// What a node shows of a cel, given its [`Node::own`](studio_model::Node::own).
    pub fn of(&mut self, id: &Id, cel: &Arc<Cel>, own: Option<&str>) -> CelShapes {
        let key = (id.clone(), own.map(String::from));
        if let Some((from, shapes)) = self.0.get(&key)
            && Arc::ptr_eq(from, cel)
        {
            return shapes.clone();
        }
        let shapes = cel.art.as_ref().map(|art| art.own(own)).map(|art| CelShapes {
            strokes: Arc::new(ShapeSet::strokes(art)),
            fills: Arc::new(ShapeSet::fills(art)),
        });
        let shapes = shapes.unwrap_or_default();
        self.0.insert(key, (cel.clone(), shapes.clone()));
        shapes
    }
}

/// The nodes between a drawing and the output on one frame. Tools use it to work
/// on what is seen. See [`Compiler::route`].
#[derive(Clone, Debug)]
pub struct Route(Vec<Step>);

fn mapped(result: MapResult, node: &str) -> Result<[f32; 2], (MapResult, &str)> {
    match result {
        MapResult::Point(p) if p.iter().all(|n| n.is_finite()) => Ok(p),
        MapResult::Point(_) => Err((MapResult::Outside, node)),
        other => Err((other, node)),
    }
}

/// A stroke alone, as the shapes of a cel.
fn only(stroke: &Stroke) -> CelShapes {
    CelShapes { strokes: Arc::new(ShapeSet::new(Shape::line(stroke).into_iter().collect())), ..CelShapes::default() }
}

/// Compiles frames. Keep one for as long as a project is open, so shaders and
/// converted shapes are reused.
pub struct Compiler {
    registry: Registry,
    programs: Programs,
    shapes: RefCell<Shapes>,
    known: RefCell<Known>,
    images: BTreeMap<Id, Arc<Image>>,
    geometry: Geometry,
    bypassed: HashSet<Id>,
    tool: Option<(Id, String)>,
    /// What the user shows and hides, if this is for the editor.
    editing: Option<BTreeMap<String, bool>>,
    onion: Option<Onion>,
    media: Option<Arc<dyn Media>>,
    page: [f32; 2],
    rate: [u32; 2],
}

impl Compiler {
    pub fn new(registry: Registry) -> Compiler {
        Compiler { registry, programs: Programs::default(), shapes: RefCell::default(), known: RefCell::default(), images: BTreeMap::new(), geometry: Geometry::default(), bypassed: HashSet::new(), tool: None, editing: None, onion: None, media: None, page: [1920.0, 1080.0], rate: [24, 1] }
    }

    /// The WGSL for the frames compiled now. It has one entry point, `studio_main`.
    pub fn shader(&mut self) -> Arc<str> {
        self.programs.shader()
    }

    /// How many different chains of nodes the shader can draw.
    pub fn program_count(&self) -> usize {
        self.programs.count()
    }

    /// The node types that scenes can use.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Uses other node types from now on, such as after a plugin was added, changed or
    /// removed. Shapes that were converted are kept. Call `prepare` again afterwards,
    /// and don't use a `Route` or a `Gesture` from before.
    pub fn set_registry(&mut self, registry: Registry) {
        // Both refer to types by their place in the registry.
        self.programs = Programs::default();
        self.known.get_mut().forget();
        self.registry = registry;
    }

    /// Leaves layers, groups and nodes out of the picture. This is for editing:
    /// it isn't part of the scene, and exports ignore it. An effect that is left
    /// out passes on its input, and anything else isn't shown.
    pub fn set_bypassed(&mut self, bypassed: HashSet<Id>) {
        self.known.get_mut().forget();
        self.bypassed = bypassed;
    }

    /// Shows what is only for the editor, such as sketches. Without this, frames
    /// are what the finished picture is. `options` has the values of
    /// `NodeType::view_options` that aren't the default.
    pub fn set_editing(&mut self, options: BTreeMap<String, bool>) {
        self.known.get_mut().forget();
        self.editing = Some(options);
    }

    /// Shows other frames behind the drawings. Exports never do this.
    pub fn set_onion(&mut self, onion: Option<Onion>) {
        self.onion = onion;
    }

    /// Where pictures and videos come from. Without this, they don't show.
    pub fn set_media(&mut self, media: Arc<dyn Media>) {
        self.media = Some(media);
    }

    /// The size of the page, and the frames per second as a fraction.
    pub fn set_page(&mut self, resolution: [u32; 2], rate: [u32; 2]) {
        self.known.get_mut().forget();
        (self.page, self.rate) = (resolution.map(|n| n as f32), rate);
    }
    fn files(&self) -> Files<'_> {
        Files { media: self.media.as_deref(), page: self.page, rate: self.rate }
    }

    /// The pictures that colors can come from. Call it again when they change.
    pub fn set_images(&mut self, images: BTreeMap<Id, Arc<Image>>) {
        self.known.get_mut().forget();
        self.images = images;
    }

    /// Call after the project's named colors changed.
    pub fn colors_changed(&mut self) {
        self.known.get_mut().forget();
    }

    /// The colors of the project, for color pickers.
    pub fn swatches<'a>(&'a self, models: &'a BTreeMap<Id, ColorModel>) -> Swatches<'a> {
        Swatches::new(&self.registry, models, &self.images)
    }

    /// The curves that compiled frames refer to.
    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// Generates every program the timeline will need, so playback never waits
    /// for a shader. Chains only change where a block starts or ends.
    ///
    /// When something is missing, programs that the scene no longer uses are
    /// left out, since a long shader takes the graphics driver long to build.
    pub fn prepare(&mut self, scene: &Scene) {
        let blocks = |l: &'_ studio_model::Layer| l.blocks.iter().filter_map(|b| scene.blocks.get(b)).flat_map(|b| [b.start, b.end()]).collect::<Vec<_>>();
        let on = |(id, layer): (&Id, &Arc<studio_model::Layer>)| scene.origins(id).into_iter().flat_map(|o| blocks(layer).into_iter().map(move |f| f.saturating_add(o))).collect::<Vec<_>>();
        let edges: BTreeSet<i32> = scene.layers.iter().flat_map(on).chain([0]).collect();
        // Something that is held changes later than that.
        let mut edges = edges;
        for hold in crate::graph::retimers(scene, &self.registry) {
            let late = self.walk(scene, |walker| {
                let past = |walker: &mut Walker, edge: i32| (edge..scene.info.length).take(1000).find(|f| walker.input_on(hold, *f) >= edge);
                edges.iter().filter_map(|edge| past(walker, *edge)).collect::<Vec<_>>()
            });
            edges.extend(late);
        }
        let mut needed = vec![];
        for frame in edges.into_iter().filter(|f| (0..scene.info.length).contains(f)) {
            let colors = Swatches::new(&self.registry, &NO_MODELS, &self.images);
            let (shapes, known) = (self.shapes.get_mut(), self.known.get_mut());
            // Shaders don't depend on what is in a file.
            let files = Files { media: None, page: self.page, rate: self.rate };
            let tools = Tools { registry: &self.registry, shapes, known, bypassed: &self.bypassed, tool: self.tool.as_ref(), editing: self.editing.as_ref(), colors, files };
            let mut walker = Walker::new(scene, tools);
            needed.extend(walker.frame(frame).into_iter().map(|item| item.expr));
        }
        if needed.iter().all(|expr| self.programs.has(expr)) {
            return;
        }
        self.programs = Programs::default();
        for expr in &needed {
            self.programs.program(&self.registry, expr);
        }
    }

    /// The node whose own tool is being used, and which one. Like bypassing,
    /// this is only for editing.
    pub fn set_tool(&mut self, tool: Option<(Id, String)>) {
        self.known.get_mut().forget();
        self.tool = tool;
    }

    /// Lets a node look at its values and inputs.
    fn eval<R>(&self, with: &Use, effect: &Effect, f: impl FnOnce(&dyn NodeType, &Eval) -> R) -> Option<R> {
        let colors = self.swatches(with.colors);
        let (mut shapes, mut known) = (self.shapes.borrow_mut(), self.known.borrow_mut());
        // The effect may come from the same scene, or from a copy of it.
        let (id, _) = with.scene.nodes.get_key_value(effect.id)?;
        let layer = effect.layer.and_then(|l| with.scene.layers.get_key_value(l)).map(|l| l.0);
        let effect = Effect { id, layer, ..*effect };
        let own = effect.cel.and_then(|c| with.scene.cels.get_key_value(c)).map(|(id, cel)| shapes.of(id, cel, effect.node.own.as_deref())).unwrap_or_default();
        let view = View { unit: with.unit, scale: with.scale, pixel: with.pixel, pointer: with.pointer, tool_values: with.tool_values, tool: with.tool };
        let tools = Tools { registry: &self.registry, shapes: &mut shapes, known: &mut known, bypassed: &self.bypassed, tool: self.tool.as_ref(), editing: self.editing.as_ref(), colors, files: self.files() };
        let place = Place::of(with.scene, &Effect { node: &with.scene.nodes[id], cel: None, ..effect });
        Walker::new(with.scene, tools).eval(id, place, view, &own, f)
    }

    /// The value of a number on the frame that an effect is on.
    pub fn number(&self, with: &Use, effect: &Effect, name: &str, default: f32) -> f32 {
        self.eval(with, effect, |_, eval| eval.number(name, default)).unwrap_or(default)
    }

    /// What is connected to an input, or the peg that is picked for it.
    pub fn input(&self, with: &Use, effect: &Effect, name: &str) -> Option<Data> {
        self.eval(with, effect, |_, eval| eval.input(name))?
    }

    /// The value of one of a node's outputs.
    pub fn output(&self, with: &Use, effect: &Effect, name: &str) -> Option<Data> {
        self.eval(with, effect, |kind, eval| checked_output(kind, eval, name))?.ok()?
    }

    /// What a node draws over the picture, in its output.
    pub fn overlay(&self, with: &Use, effect: &Effect) -> Overlay {
        let mut overlay = self.eval(with, effect, |kind, eval| kind.overlay(eval)).unwrap_or_default();
        let finite = |p: &[f32; 2]| p.iter().all(|n| n.is_finite());
        overlay.handles.retain(|h| finite(&h.at));
        overlay.lines.retain(|l| l.points.iter().all(finite));
        overlay
    }

    /// The tool to start with, if a node says so.
    pub fn first_tool(&self, with: &Use, effect: &Effect) -> Option<&'static str> {
        self.eval(with, effect, |kind, eval| kind.first_tool(eval))?
    }

    fn change(&self, with: &Use, effect: &Effect, f: impl FnOnce(&dyn NodeType, &Eval) -> Changes) -> Changes {
        self.eval(with, effect, f).filter(Changes::is_valid).unwrap_or_default()
    }

    /// What dragging a handle of a node changes.
    pub fn drag(&self, with: &Use, effect: &Effect, drag: &Drag) -> Changes {
        self.change(with, effect, |kind, eval| kind.drag(eval, drag))
    }

    /// What a node's own tool changes.
    pub fn pointer(&self, with: &Use, effect: &Effect, pointer: &Pointer) -> Changes {
        self.change(with, effect, |kind, eval| kind.pointer(eval, pointer))
    }

    /// Starts using a node's tool, if it wants the whole gesture.
    pub fn gesture(&self, with: &Use, effect: &Effect) -> Option<Box<dyn Gesture>> {
        self.eval(with, effect, |kind, eval| kind.gesture(eval))?
    }
    pub fn gesture_pen(&self, with: &Use, effect: &Effect, gesture: &mut dyn Gesture, pointers: &[Pointer]) {
        self.eval(with, effect, |_, eval| pointers.iter().for_each(|p| gesture.pen(eval, p)));
    }
    pub fn gesture_preview(&self, with: &Use, effect: &Effect, gesture: &mut dyn Gesture) -> Preview {
        self.eval(with, effect, |_, eval| gesture.preview(eval)).unwrap_or_default()
    }
    pub fn gesture_finish(&self, with: &Use, effect: &Effect, gesture: Box<dyn Gesture>) -> Changes {
        self.change(with, effect, |_, eval| gesture.finish(eval))
    }

    /// Gives a node the result of a job that it asked for.
    pub fn done(&self, with: &Use, effect: &Effect, done: &crate::node::Done) -> Changes {
        self.change(with, effect, |kind, eval| kind.done(eval, done))
    }

    pub fn fields(&self, with: &Use, effect: &Effect) -> Vec<Field> {
        self.eval(with, effect, |kind, eval| kind.fields(eval)).unwrap_or_default()
    }
    pub fn field(&self, with: &Use, effect: &Effect, id: &str, input: &FieldInput) -> Changes {
        self.change(with, effect, |kind, eval| kind.field(eval, id, input))
    }

    pub fn copy(&self, with: &Use, effect: &Effect) -> Option<Value> {
        self.eval(with, effect, |kind, eval| kind.copy(eval))?
    }
    pub fn paste(&self, with: &Use, effect: &Effect, copied: &Value) -> Changes {
        self.change(with, effect, |kind, eval| kind.paste(eval, copied))
    }
    pub fn clear(&self, with: &Use, effect: &Effect) -> Changes {
        self.change(with, effect, |kind, eval| kind.clear(eval))
    }

    /// Finds out how to get from the picture to the drawing on a layer. For
    /// an effect, or a node, this goes to its output. Fails with a message for the
    /// user if it isn't part of the picture.
    pub fn route(&self, scene: &Scene, layer: &Id, frame: i32) -> Result<Route, String> {
        self.find_route(scene, layer, None, frame)
    }

    /// The frame that a layer, a group or a node is asked for while the scene shows
    /// `frame`. That is an earlier one where something after it holds the picture.
    /// Tools and keyframes go by this one, but [`Compiler::route`] by that of the scene.
    pub fn shown_frame(&self, scene: &Scene, id: &Id, frame: i32) -> i32 {
        if crate::graph::retimers(scene, &self.registry).next().is_none() {
            return frame;
        }
        let key = (id.clone(), frame);
        if let Some(known) = self.known.borrow_mut().asked(scene).frames.get(&key) {
            return *known;
        }
        let shown = self.walk(scene, |walker| walker.shown(id, frame));
        self.known.borrow_mut().asked(scene).frames.insert(key, shown);
        shown
    }

    /// When a layer, a group or a node gets another picture, or without one, any of the
    /// drawings.
    pub fn pictures(&self, scene: &Scene, id: Option<&Id>) -> Pictures {
        if crate::graph::retimers(scene, &self.registry).next().is_none() {
            return Pictures::default();
        }
        let key = id.cloned();
        if let Some(known) = self.known.borrow_mut().asked(scene).pictures.get(&key) {
            return known.clone();
        }
        let pictures = Pictures(self.walk(scene, |walker| walker.pictures(id)).into());
        self.known.borrow_mut().asked(scene).pictures.insert(key, pictures.clone());
        pictures
    }

    /// The same for the output of a node inside the drawing on a layer.
    pub fn route_inside(&self, scene: &Scene, layer: &Id, node: &Id, frame: i32) -> Result<Route, String> {
        self.find_route(scene, layer, Some(node), frame)
    }

    fn find_route(&self, scene: &Scene, layer: &Id, node: Option<&Id>, frame: i32) -> Result<Route, String> {
        self.walk(scene, |walker| walker.route(layer, node, frame)).map(Route)
    }

    fn walk<R>(&self, scene: &Scene, f: impl FnOnce(&mut Walker) -> R) -> R {
        let (mut shapes, mut known) = (self.shapes.borrow_mut(), self.known.borrow_mut());
        let colors = self.swatches(&NO_MODELS);
        let tools = Tools { registry: &self.registry, shapes: &mut shapes, known: &mut known, bypassed: &self.bypassed, tool: self.tool.as_ref(), editing: self.editing.as_ref(), colors, files: self.files() };
        f(&mut Walker::new(scene, tools))
    }

    /// Maps a point in the picture to the drawing. If a node can't, returns its
    /// type as well.
    pub fn to_drawing(&self, route: &Route, point: [f32; 2]) -> Result<[f32; 2], (MapResult, &str)> {
        route.0.iter().rev().try_fold(point, |point, step| {
            let node = &self.registry.types[step.kind].node;
            mapped(node.to_input(&step.values, point), node.id())
        })
    }

    /// Maps a point in the drawing to where it shows in the picture.
    pub fn to_picture(&self, route: &Route, point: [f32; 2]) -> Result<[f32; 2], (MapResult, &str)> {
        route.0.iter().try_fold(point, |point, step| {
            let node = &self.registry.types[step.kind].node;
            mapped(node.to_output(&step.values, point), node.id())
        })
    }

    /// Changes art from the drawing at the start of one route so that it shows in
    /// the same place in the picture from the start of another. `None` if a node on
    /// the way can't tell where that is.
    pub fn carry(&self, from: &Route, to: &Route, art: &Art) -> Option<Art> {
        let map = |p: [f32; 2]| self.to_drawing(to, self.to_picture(from, p).ok()?).ok();
        let mut same = true;
        let mut out = art.clone();
        let mut moved = |point: &mut PathPoint| {
            let p = point.position;
            let new = map(p)?;
            let close = 1e-3 + 1e-5 * p[0].abs().max(p[1].abs());
            let mut handle = |h: [f32; 2]| {
                let end = map([p[0] + h[0], p[1] + h[1]])?;
                same &= (end[0] - p[0] - h[0]).abs().max((end[1] - p[1] - h[1]).abs()) < close;
                Some([end[0] - new[0], end[1] - new[1]])
            };
            // One of no length says whether the point itself has moved.
            handle([0.0; 2])?;
            *point = PathPoint { position: new, handle_in: handle(point.handle_in)?, handle_out: handle(point.handle_out)? };
            Some(())
        };
        for stroke in out.strokes.iter_mut().chain(&mut out.lines) {
            let Some(p) = stroke.points.first().map(|p| p.path.position) else { continue };
            let [o, x, y] = [map(p)?, map([p[0] + 1.0, p[1]])?, map([p[0], p[1] + 1.0])?];
            let grown = ((x[0] - o[0]) * (y[1] - o[1]) - (x[1] - o[1]) * (y[0] - o[0])).abs().sqrt();
            stroke.points.iter_mut().try_for_each(|p| moved(&mut p.path))?;
            if grown.is_finite() && grown > 0.0 {
                crate::ink::widen(stroke, grown);
            }
        }
        out.fills.iter_mut().flat_map(|f| &mut f.contours).flatten().try_for_each(moved)?;
        // Nothing gets lost to rounding if there is nothing to do.
        Some(if same { art.clone() } else { out })
    }

    /// Compiles what shows on a frame.
    pub fn compile(&mut self, scene: &Scene, colors: &BTreeMap<Id, ColorModel>, frame: i32) -> Frame {
        self.compile_with(scene, colors, frame, None)
    }

    /// Compiles a frame with an unfinished stroke in front of a cel's others.
    /// Only the stroke is converted each time, so it stays quick on a detailed cel.
    pub fn compile_live(
        &mut self,
        scene: &Scene,
        colors: &BTreeMap<Id, ColorModel>,
        frame: i32,
        cel: &Id,
        stroke: &Stroke,
    ) -> Frame {
        let node = self.tool.as_ref().and_then(|t| scene.nodes.get(&t.0)).filter(|n| n.draws());
        let own = node.and_then(|n| n.own.clone());
        self.compile_with(scene, colors, frame, Some(Live { cel: cel.clone(), own, shapes: only(stroke) }))
    }

    fn compile_with(
        &mut self,
        scene: &Scene,
        colors: &BTreeMap<Id, ColorModel>,
        frame: i32,
        live: Option<Live>,
    ) -> Frame {
        let colors = Swatches::new(&self.registry, colors, &self.images);
        let (shapes, known) = (self.shapes.get_mut(), self.known.get_mut());
        let files = Files { media: self.media.as_deref(), page: self.page, rate: self.rate };
        let tools = Tools { registry: &self.registry, shapes, known, bypassed: &self.bypassed, tool: self.tool.as_ref(), editing: self.editing.as_ref(), colors, files };
        let mut walker = Walker::new(scene, tools);
        walker.live = live;
        let mut items: Vec<(Item, u32)> = walker.frame(frame).into_iter().map(|item| (item, 0)).collect();
        // What is wrong on other frames shows there.
        let problems = std::mem::take(&mut walker.problems);
        if let Some(onion) = self.onion.as_ref().filter(|o| !o.ghosts.is_empty()) {
            let rows = onion.only.as_ref().map(|row| cmd::layers_in(scene, row));
            let shown = |id: &&Id| scene.layers[*id].onion_skin && rows.as_ref().is_none_or(|rows| rows.contains(id));
            let layers: HashSet<&Id> = scene.layers.keys().filter(shown).collect();
            add_ghosts(&mut walker, &mut items, onion, &layers);
        }
        self.geometry.tidy();
        let start = Frame { time: frame as f32, generation: self.geometry.generation(), ..Frame::default() };
        let geometry = &mut self.geometry;
        let mut out = Builder { frame: start, geometry, colors, sets: HashMap::new(), problems };
        // Borrowed, not consumed: `Builder::sets` relies on the shapes staying alive.
        for (item, tint) in &items {
            let program = self.programs.program(&self.registry, &item.expr);
            let slot = out.frame.slots.len() as u32;
            out.expr(&item.expr);
            out.frame.layers.push(GpuLayer { program, slot, tint: *tint });
            out.frame.areas.push(area(&self.registry, &item.expr));
        }
        out.frame.moves = items.iter().any(|(item, _)| moves(&self.registry, &item.expr));
        out.frame.shader = self.programs.shader();
        out.frame.problems = out.problems.into_iter().collect();
        out.frame
    }
}

/// Puts what the layers show on other frames behind what they show now.
fn add_ghosts<'a>(walker: &mut Walker<'a>, items: &mut Vec<(Item, u32)>, onion: &Onion, layers: &'a HashSet<&'a Id>) {
    let order = walker.order();
    let place = |item: &Item| (std::cmp::Reverse(item.z), item.layer.as_ref().and_then(|l| order.get(l)).copied());
    walker.live = None;
    walker.only = Some(layers);
    for ghost in &onion.ghosts {
        let tint = ghost.tint.map(|n| (n.clamp(0.0, 1.0) * 255.0).round() as u8);
        if tint[3] == 0 {
            continue;
        }
        for item in walker.frame(ghost.frame) {
            // The same drawing in the same place would be hidden anyway.
            if items.iter().any(|(other, _)| other.layer == item.layer && other.expr.is_same(&item.expr)) {
                continue;
            }
            let behind = items.iter().rposition(|(other, _)| other.layer == item.layer).map(|i| i + 1);
            let at = behind.or_else(|| items.iter().position(|(other, _)| place(other) > place(&item)));
            items.insert(at.unwrap_or(items.len()), (item, u32::from_le_bytes(tint)));
        }
    }
}

/// Whether an expression uses the time of the frame. What is held has a time of its
/// own, which is one of its values.
fn moves(registry: &Registry, expr: &Expr) -> bool {
    match expr {
        Expr::Flat(items) => items.iter().any(|e| moves(registry, e)),
        Expr::Node { kind, input, matte, .. } => {
            let kind = &registry.types[*kind];
            kind.node.role() != Role::Retime && (kind.kernel.uses_time() || [input, matte].into_iter().flatten().any(|e| moves(registry, e)))
        }
    }
}

/// The area an expression can draw in.
fn area(registry: &Registry, expr: &Expr) -> Area {
    match expr {
        Expr::Flat(items) => items.iter().fold(Area::EMPTY, |all, e| all.union(area(registry, e))),
        Expr::Node { kind, values, live, input, matte } => {
            let input = [input, matte].into_iter().flatten().fold(Area::EMPTY, |all, e| all.union(area(registry, e)));
            let node = &registry.types[*kind].node;
            let area = [values].into_iter().chain(live).map(|v| node.area(v, input)).reduce(Area::union).unwrap_or(input);
            if area.has_nan() { Area::EVERYWHERE } else { area }
        }
    }
}

struct Builder<'a> {
    frame: Frame,
    geometry: &'a mut Geometry,
    colors: Swatches<'a>,
    /// Shape sets already in the frame, by address. The expressions being
    /// compiled keep them alive.
    sets: HashMap<*const ShapeSet, [u32; 2]>,
    problems: BTreeSet<Problem>,
}

impl Builder<'_> {
    /// Adds an expression's values, in the slot order the shader expects.
    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Flat(items) => items.iter().for_each(|e| self.expr(e)),
            Expr::Node { values, live, input, matte, .. } => {
                self.frame.slots.push(self.frame.params.len() as u32);
                // Lists go after the node's own values, which point to them.
                let mut lists = vec![];
                for (i, value) in values.iter().enumerate() {
                    match value {
                        GpuValue::Float(n) => self.floats(&[*n]),
                        GpuValue::Vec2(v) => self.floats(v),
                        GpuValue::Vec4(v) => self.floats(v),
                        GpuValue::Shapes(set) => {
                            // A stroke that is being drawn is a list of its own in front.
                            let front = live.as_ref().and_then(|l| match &l[i] {
                                GpuValue::Shapes(front) => Some(self.shapes(front)),
                                _ => None,
                            });
                            let all: Vec<u32> = front.into_iter().chain([self.shapes(set)]).flatten().collect();
                            self.frame.params.extend([0, all.len() as u32 / 2]);
                            lists.push((self.frame.params.len() - 2, all));
                        }
                        GpuValue::Picture(picture) => {
                            self.frame.pictures.extend(picture.image.iter().map(|i| (self.frame.params.len() as u32, i.clone())));
                            self.frame.params.extend([0; 3]);
                        }
                        GpuValue::Numbers(list) => {
                            lists.push((self.frame.params.len(), list.iter().map(|n| n.to_bits()).collect()));
                            self.frame.params.extend([0, list.len() as u32]);
                        }
                    }
                }
                for (at, list) in lists {
                    self.frame.params[at] = self.frame.params.len() as u32;
                    self.frame.params.extend(list);
                }
                [input, matte].into_iter().flatten().for_each(|e| self.expr(e));
            }
        }
    }

    fn floats(&mut self, values: &[f32]) {
        self.frame.params.extend(values.iter().map(|n| n.to_bits()));
    }

    fn shapes(&mut self, set: &Arc<ShapeSet>) -> [u32; 2] {
        if let Some(range) = self.sets.get(&Arc::as_ptr(set)) {
            return *range;
        }
        let place = self.geometry.place(set);
        let range = [place.grid, self.frame.shapes.len() as u32];
        let mut first = place.curve;
        for shape in set.shapes() {
            let [r, g, b, a] = self.color(&shape.color);
            self.frame.shapes.push(GpuShape {
                color: [r * a, g * a, b * a, a],
                kind: shape.kind,
                first,
                radius: shape.radius,
                count: shape.curves.len() as u32,
            });
            first += shape.rows() as u32;
        }
        self.sets.insert(Arc::as_ptr(set), range);
        range
    }

    fn color(&mut self, color: &Color) -> [f32; 4] {
        let [r, g, b, a] = self.colors.resolve(color).unwrap_or_else(|e| {
            self.problems.insert(Problem::new("colors", e));
            MISSING
        });
        [r, g, b, a.clamp(0.0, 1.0)]
    }
}
