//! The records that make up a scene. Each keeps fields it doesn't know in `extra`.

use crate::{Id, Tag};
use crate::commands::{SKETCH, STROKE};
use crate::keys::{self, Key};
use std::collections::BTreeMap;
use crate::json::{self, Fields, Object, Result, Value, err};

/// Reading and writing one kind of record.
pub trait Record: Sized {
    fn read(value: Value) -> Result<Self>;
    fn write(&self) -> Value;
}

fn object(known: Vec<(&str, Value)>, extra: &Object) -> Value {
    let mut out: Object = known.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    out.extend(extra.iter().cloned());
    Value::Object(out)
}

fn ids(value: Value) -> Result<Vec<Id>> {
    json::list(&value, Value::as_id)
}
fn write_ids(ids: &[Id]) -> Value {
    Value::Array(ids.iter().map(Value::id).collect())
}

/// A node placed in the graph. Its type may belong to a plugin that isn't installed.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// What someone called it. Without this, it goes by its type.
    pub name: Option<String>,
    pub kind: String,
    pub kind_version: u32,
    pub drawing: Option<Id>,
    /// Which part of the art of each drawing is the node's own, so that a drawing
    /// can have several nodes of a type. Without this, it is the art itself. See
    /// [`Art::own`]. A node with this but without a drawing uses the drawings of
    /// the Brush node that it gets its timing from.
    pub own: Option<String>,
    /// What is tagged stays on the timeline while its group is closed there. See
    /// [`Scene::main_node`](crate::Scene::main_node).
    pub tag: Option<Tag>,
    pub params: Object,
    /// The settings that are animated, with their keys in frame order. These
    /// replace the values in `params`.
    pub keys: BTreeMap<String, Vec<Key>>,
    /// Where it is in the graph view. `None` until someone arranges it.
    pub position: Option<[f32; 2]>,
    /// Whether it works on frames where no block shows it. If that was never
    /// set, only a node that isn't on the timeline does.
    pub always_active: Option<bool>,
    pub extra: Object,
}

impl Node {
    pub fn new(kind: &str) -> Node {
        Node { name: None, kind: kind.into(), kind_version: 1, drawing: None, own: None, tag: None, params: vec![], keys: BTreeMap::new(), position: None, always_active: None, extra: vec![] }
    }
}

impl Node {
    /// Whether it is a Brush whose strokes are only a sketch.
    pub fn is_sketch(&self) -> bool {
        self.kind == STROKE && self.params.iter().any(|(key, v)| key == SKETCH && v.as_bool() == Ok(true))
    }

    /// Whether it shows something that was drawn.
    pub fn draws(&self) -> bool {
        self.drawing.is_some() || self.own.is_some()
    }

    /// Which one of its type in a drawing it is, if that is not the first.
    pub fn number(&self) -> Option<u32> {
        let kind = self.kind.rsplit('.').next().unwrap_or(&self.kind);
        self.own.as_ref()?.strip_prefix(kind)?.parse().ok()
    }

    /// What tells it from the other nodes of its drawing: its type, and which art
    /// it has if that isn't the usual one.
    pub fn part(&self) -> String {
        self.own.as_ref().map_or(self.kind.clone(), |own| format!("{}#{own}", self.kind))
    }

    /// The value of an animated setting. See [`value_at`](crate::value_at).
    pub fn animated(&self, setting: &str, when: keys::When) -> Option<f32> {
        keys::value_at(self.keys.get(setting)?, when)
    }

    /// For a node that is connected to the `timing` of a drawing: the name of the
    /// cel to show on a frame of the scene. The node saves this as `timing`, a
    /// list of `[frame, name]` in frame order, where each stays until the next.
    pub fn timing(&self, frame: i32) -> Option<&str> {
        timing_at(&self.params, frame)
    }
    /// All of them, with the frames that they start on.
    pub fn timings(&self) -> &[Value] {
        timings(&self.params)
    }
}

fn timings(params: &Object) -> &[Value] {
    let saved = params.iter().find(|(key, _)| key == TIMING).map(|(_, v)| v);
    saved.and_then(|v| v.as_array().ok()).unwrap_or_default()
}

/// The name of the cel to show on a frame, from what a node saved. See
/// [`Node::timing`].
pub fn timing_at(params: &Object, frame: i32) -> Option<&str> {
    let all = timings(params);
    let after = all.partition_point(|t| timing(t).is_some_and(|(from, _)| from <= frame));
    Some(timing(all.get(after.checked_sub(1)?)?)?.1)
}

/// One entry of the timing that a node saved.
pub fn timing(entry: &Value) -> Option<(i32, &str)> {
    match entry.as_array().ok()? {
        [frame, name] => Some((frame.as_int().ok()?, name.as_str().ok()?)),
        _ => None,
    }
}

/// The type and the own art of a node, from what [`Node::part`] gives.
pub fn split_part(part: &str) -> (&str, Option<&str>) {
    part.split_once('#').map_or((part, None), |(kind, own)| (kind, Some(own)))
}

impl Record for Node {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        let mut node = Node {
            name: f.read_or("name", None, |v| Ok(Some(v.as_str()?.to_string())))?,
            kind: f.string("type")?,
            kind_version: f.read("typeVersion", |v| v.as_int())?,
            drawing: f.read_or("drawing", None, |v| v.as_id().map(Some))?,
            own: f.read_or("own", None, |v| Ok(Some(v.as_str()?.to_string())))?,
            tag: Tag::read(&mut f)?,
            params: f.read_or("params", vec![], Value::into_object)?,
            keys: f.read_or("keyframes", BTreeMap::new(), |v| {
                v.into_object()?.into_iter().map(|(name, keys)| Ok((name, keys::read(keys)?))).collect()
            })?,
            position: read_position(&mut f, "position")?,
            always_active: f.read_or("alwaysActive", None, |v| v.as_bool().map(Some))?,
            extra: f.rest(),
        };
        node.take_sketch();
        Ok(node)
    }
    fn write(&self) -> Value {
        let mut known = vec![
            ("type", Value::text(&self.kind)),
            ("typeVersion", Value::int(self.kind_version.into())),
        ];
        known.extend(self.name.as_ref().map(|n| ("name", Value::text(n))));
        if let Some(d) = &self.drawing {
            known.push(("drawing", Value::id(d)));
        }
        known.extend(self.own.as_ref().map(|o| ("own", Value::text(o))));
        known.extend(Tag::write(self.tag));
        known.push(("params", Value::Object(self.params.clone())));
        if !self.keys.is_empty() {
            let keys = self.keys.iter().map(|(name, keys)| (name.clone(), keys::write(keys)));
            known.push(("keyframes", Value::Object(keys.collect())));
        }
        known.extend(self.position.map(|p| ("position", write_numbers(&p))));
        known.extend(self.always_active.map(|on| ("alwaysActive", Value::Bool(on))));
        object(known, &self.extra)
    }
}

/// A connection between nodes or groups. Layers have none: they only decide when
/// something is active.
#[derive(Clone, Debug, PartialEq)]
pub struct Wire {
    pub from: Id,
    pub to: Id,
    /// Which output of `from` it carries. The picture is called `image`.
    pub output: String,
    /// Which input of `to` it goes to.
    pub socket: String,
    /// Added by the program, and removed when `from` is wired somewhere else.
    pub automatic: bool,
    pub extra: Object,
}

/// The name of the input and the output that carry the picture.
pub const IMAGE: &str = "image";
/// The name of the input for a second picture, that a node uses without passing
/// it on, such as the shape to cut something with.
pub const MATTE: &str = "matte";
/// The name of the input of a drawing that decides which of its cels shows on
/// each frame. See [`Node::timing`].
pub const TIMING: &str = "timing";

impl Wire {
    /// Whether this is part of the way from a drawing to the picture. Any other
    /// wire hands a value to something, and leaves the picture alone.
    pub fn is_image(&self) -> bool {
        self.socket == IMAGE
    }
    /// Whether it carries a picture, also one that is only used on the way.
    pub fn is_picture(&self) -> bool {
        self.is_image() || self.socket == MATTE
    }
}

impl Record for Wire {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Wire {
            from: f.read("from", |v| v.as_id())?,
            to: f.read("to", |v| v.as_id())?,
            output: f.read_or("output", IMAGE.into(), |v| v.as_str().map(String::from))?,
            socket: f.string("socket")?,
            automatic: f.read_or("automatic", false, |v| v.as_bool())?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let mut known = vec![("from", Value::id(&self.from))];
        if self.output != IMAGE {
            known.push(("output", Value::text(&self.output)));
        }
        known.extend([
            ("to", Value::id(&self.to)),
            ("socket", Value::text(&self.socket)),
            ("automatic", Value::Bool(self.automatic)),
        ]);
        object(known, &self.extra)
    }
}

/// Timeline rows, graph nodes, or both, shown as one item. What it shows is
/// whatever is wired to its own ID, normally a composite node inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    /// Groups and layers, front to back.
    pub rows: Vec<Id>,
    /// Nodes directly inside the group, front to back. Also groups that are only in
    /// the graph, so that they have no row on the timeline.
    pub nodes: Vec<Id>,
    /// Added to the depth of everything in the group. Higher is in front.
    pub z: i32,
    /// Where it is in the graph view. `None` until someone arranges it.
    pub position: Option<[f32; 2]>,
    /// Where the group's output is, when looking inside it.
    pub output_position: Option<[f32; 2]>,
    /// The same as for a node.
    pub tag: Option<Tag>,
    pub extra: Object,
}

impl Group {
    pub fn new(name: &str) -> Group {
        Group { name: name.into(), rows: vec![], nodes: vec![], z: 0, position: None, output_position: None, tag: None, extra: vec![] }
    }
}

impl Record for Group {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Group {
            name: f.string("name")?,
            rows: f.read_or("rows", vec![], ids)?,
            nodes: f.read_or("nodes", vec![], ids)?,
            z: f.read_or("z", 0, |v| v.as_int())?,
            position: read_position(&mut f, "position")?,
            output_position: read_position(&mut f, "outputPosition")?,
            tag: Tag::read(&mut f)?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let mut known = vec![
            ("name", Value::text(&self.name)),
            ("rows", write_ids(&self.rows)),
            ("nodes", write_ids(&self.nodes)),
        ];
        if self.z != 0 {
            known.push(("z", Value::int(self.z.into())));
        }
        known.extend(self.position.map(|p| ("position", write_numbers(&p))));
        known.extend(self.output_position.map(|p| ("outputPosition", write_numbers(&p))));
        known.extend(Tag::write(self.tag));
        object(known, &self.extra)
    }
}

/// A timeline row that holds blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub blocks: Vec<Id>,
    /// Added to the depth of everything on the layer. Higher is in front.
    pub z: i32,
    /// Where it is in the graph view. `None` until someone arranges it.
    pub position: Option<[f32; 2]>,
    /// The preset that new drawings on this layer are made from, if it isn't
    /// the usual one.
    pub preset: Option<Id>,
    /// The type of the node that each new drawing is, if that isn't a group of them.
    pub node: Option<String>,
    /// Whether its drawings on other frames can show in the onion skin.
    pub onion_skin: bool,
    /// Sounds don't depend on the blocks, so any layer can have them.
    pub sounds: Vec<Sound>,
    pub extra: Object,
}

impl Layer {
    pub fn new(name: &str) -> Layer {
        Layer { name: name.into(), blocks: vec![], z: 0, position: None, preset: None, node: None, onion_skin: true, sounds: vec![], extra: vec![] }
    }
}

impl Record for Layer {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        // Until format 9, a layer said what each of its drawings had.
        for old in ["parts", "without"] {
            f.read_or(old, (), |_| Ok(()))?;
        }
        Ok(Layer {
            name: f.string("name")?,
            blocks: f.read_or("blocks", vec![], ids)?,
            z: f.read_or("z", 0, |v| v.as_int())?,
            position: read_position(&mut f, "position")?,
            preset: f.read_or("preset", None, |v| v.as_id().map(Some))?,
            node: f.read_or("node", None, |v| Ok(Some(v.as_str()?.to_string())))?.map(|kind| if kind == OLD_SKETCH { STROKE.into() } else { kind }),
            onion_skin: f.read_or("onionSkin", true, |v| v.as_bool())?,
            sounds: f.read_or("sounds", vec![], |v| json::list(&v, |s| Sound::read(s.clone())))?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let mut known = vec![("name", Value::text(&self.name)), ("blocks", write_ids(&self.blocks))];
        known.extend(self.preset.as_ref().map(|p| ("preset", Value::id(p))));
        known.extend(self.node.as_ref().map(|n| ("node", Value::text(n))));
        if !self.onion_skin {
            known.push(("onionSkin", Value::Bool(false)));
        }
        if !self.sounds.is_empty() {
            known.push(("sounds", Value::Array(self.sounds.iter().map(Record::write).collect())));
        }
        if self.z != 0 {
            known.push(("z", Value::int(self.z.into())));
        }
        known.extend(self.position.map(|p| ("position", write_numbers(&p))));
        object(known, &self.extra)
    }
}

/// A node or group placed on a layer for a range of frames.
/// Part of a sound file on the timeline. Its frames are those of the project's
/// frame rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub id: Id,
    pub name: String,
    /// The file, from the folder of the project, such as `sounds/steps.wav`.
    pub file: String,
    pub start: i32,
    /// How many frames of the file are skipped.
    pub from: i32,
    pub length: i32,
    /// 1 leaves it as it is.
    pub volume: f32,
    pub extra: Object,
}

impl Sound {
    pub fn new(name: &str, file: &str, start: i32, length: i32) -> Sound {
        Sound { id: Id::new("a"), name: name.into(), file: file.into(), start, from: 0, length, volume: 1.0, extra: vec![] }
    }
    /// One past its last frame.
    pub fn end(&self) -> i32 {
        self.start.saturating_add(self.length)
    }
}

impl Record for Sound {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Sound {
            id: f.read("id", |v| v.as_id())?,
            name: f.string("name")?,
            file: f.string("file")?,
            start: f.read("start", |v| v.as_int())?,
            from: f.read_or("from", 0, |v| v.as_int())?,
            length: f.read("length", |v| v.as_int())?,
            volume: f.read_or("volume", 1.0, |v| v.as_float())?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let known = vec![
            ("id", Value::id(&self.id)),
            ("name", Value::text(&self.name)),
            ("file", Value::text(&self.file)),
            ("start", Value::int(self.start.into())),
            ("from", Value::int(self.from.into())),
            ("length", Value::int(self.length.into())),
            ("volume", Value::float(self.volume)),
        ];
        object(known, &self.extra)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub places: Id,
    pub start: i32,
    /// Frames before the content repeats or holds.
    pub content_length: i32,
    /// Frames shown on the timeline.
    pub visible_length: i32,
    pub looping: bool,
    /// How many frames are skipped of a video or a series of pictures. Below 0,
    /// it starts later.
    pub from: i32,
    /// Which cel starts on which frame, counted from the start of the block.
    pub cels: Vec<(i32, Id)>,
    pub extra: Object,
}

impl Block {
    pub fn new(places: Id, start: i32, length: i32) -> Block {
        Block {
            places,
            start,
            content_length: length,
            visible_length: length,
            looping: false,
            from: 0,
            cels: vec![],
            extra: vec![],
        }
    }

    /// The length of the content, if it repeats.
    pub fn repeats(&self) -> Option<i32> {
        self.looping.then_some(self.content_length)
    }

    /// One past the last frame shown.
    pub fn end(&self) -> i32 {
        self.start.saturating_add(self.visible_length)
    }

    /// Converts a scene frame to a frame within the content, if the block is active.
    pub fn local_frame(&self, frame: i32) -> Option<i32> {
        if frame < self.start || frame >= self.end() || self.content_length < 1 {
            return None;
        }
        let local = frame - self.start;
        Some(if self.looping { local % self.content_length } else { local.min(self.content_length - 1) })
    }

    /// The cel shown on a frame within the content, and the frame it starts on.
    pub fn cel_at(&self, local: i32) -> Option<(i32, &Id)> {
        self.cels.iter().rev().find(|(start, _)| *start <= local).map(|(s, id)| (*s, id))
    }
}

impl Record for Block {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Block {
            places: f.read("places", |v| v.as_id())?,
            start: f.read("start", |v| v.as_int())?,
            content_length: f.read("contentLength", |v| v.as_int())?,
            visible_length: f.read("visibleLength", |v| v.as_int())?,
            looping: f.read_or("loop", false, |v| v.as_bool())?,
            from: f.read_or("from", 0, |v| v.as_int())?,
            cels: f.read_or("cels", vec![], |v| {
                json::list(&v, |pair| match pair.as_array()? {
                    [frame, cel] => Ok((frame.as_int()?, cel.as_id()?)),
                    _ => err("expected [frame, cel]"),
                })
            })?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let cels = self.cels.iter().map(|(frame, id)| Value::Array(vec![Value::int((*frame).into()), Value::id(id)]));
        let mut known = vec![
            ("places", Value::id(&self.places)),
            ("start", Value::int(self.start.into())),
            ("contentLength", Value::int(self.content_length.into())),
            ("visibleLength", Value::int(self.visible_length.into())),
            ("loop", Value::Bool(self.looping)),
            ("cels", Value::Array(cels.collect())),
        ];
        if self.from != 0 {
            known.push(("from", Value::int(self.from.into())));
        }
        object(known, &self.extra)
    }
}

/// The set of cels shared by the Brush node, the Fill node and the other parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub cels: Vec<Id>,
    pub extra: Object,
}

impl Record for Drawing {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Drawing { cels: f.read_or("cels", vec![], ids)?, extra: f.rest() })
    }
    fn write(&self) -> Value {
        object(vec![("cels", write_ids(&self.cels))], &self.extra)
    }
}

/// One picture. The name lives in the scene file and the art in its own file.
#[derive(Clone, Debug, PartialEq)]
pub struct Cel {
    pub name: String,
    /// `None` when the file is missing or unreadable. Such a cel can't be
    /// edited, and saving leaves its file alone.
    pub art: Option<Art>,
    pub extra: Object,
}

impl Cel {
    pub fn new(name: &str) -> Cel {
        Cel { name: name.into(), art: Some(Art::default()), extra: vec![] }
    }
}

/// Reads and writes the scene file's part of a cel. The art is stored separately.
impl Record for Cel {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Cel { name: f.string("name")?, art: None, extra: f.rest() })
    }
    fn write(&self) -> Value {
        object(vec![("name", Value::text(&self.name))], &self.extra)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Art {
    pub strokes: Vec<Stroke>,
    /// Boundary lines used by the fill tool. Never rendered.
    pub lines: Vec<Stroke>,
    pub fills: Vec<Fill>,
    pub pegs: Vec<Peg>,
    /// The file with a picture that belongs to the drawing. See [`files`](crate::files).
    pub picture: Option<String>,
    /// The art of the nodes that have their own, by the name of it.
    pub more: BTreeMap<String, Art>,
    pub extra: Object,
}

/// A named point on a drawing, for other things to follow. Drawings on the same
/// layer use the same name for the same thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Peg {
    pub name: String,
    pub at: [f32; 2],
    pub extra: Object,
}

impl Record for Peg {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Peg { name: f.string("name")?, at: f.read("at", |v| numbers(&v))?, extra: f.rest() })
    }
    fn write(&self) -> Value {
        object(vec![("name", Value::text(&self.name)), ("at", write_numbers(&self.at))], &self.extra)
    }
}

impl Art {
    /// The art of a node, given its [`Node::own`]. It is empty until something is
    /// drawn with that node.
    pub fn own(&self, own: Option<&str>) -> &Art {
        static NOTHING: std::sync::LazyLock<Art> = std::sync::LazyLock::new(Art::default);
        own.map_or(self, |own| self.more.get(own).unwrap_or(&NOTHING))
    }

    /// Replaces the art of a node, and leaves that of the others.
    pub fn set_own(&mut self, own: Option<&str>, art: Art) {
        match own {
            Some(own) => drop(self.more.insert(own.into(), Art { more: BTreeMap::new(), ..art })),
            None => *self = Art { more: std::mem::take(&mut self.more), ..art },
        }
    }

    /// The art of every node.
    pub fn all(&self) -> impl Iterator<Item = &Art> {
        std::iter::once(self).chain(self.more.values())
    }

    /// Replaces the generated boundary lines with ones along the middle of the
    /// strokes. Lines drawn by hand are kept.
    pub fn generate_lines(&mut self) {
        self.generate_lines_from(&self.strokes.clone());
    }

    /// The same along other strokes, such as those of another drawing.
    pub fn generate_lines_from(&mut self, strokes: &[Stroke]) {
        self.lines.retain(|l| !l.is_generated());
        let lines = strokes.iter().map(|s| Stroke {
            id: Id::new("s"),
            brush: vec![],
            extra: vec![(GENERATED.into(), Value::Bool(true))],
            ..s.clone()
        });
        self.lines.extend(lines);
    }

    /// Whether the generated lines still match the strokes.
    pub fn lines_are_current(&self) -> bool {
        self.lines_follow(&self.strokes)
    }
    pub fn lines_follow(&self, strokes: &[Stroke]) -> bool {
        let lines = self.lines.iter().filter(|l| l.is_generated());
        lines.map(|l| &l.points).eq(strokes.iter().map(|s| &s.points))
    }
}

/// Before format 10, sketches had a node of their own, and a list of their own beside
/// the strokes. Now they are the strokes of a Brush node that is marked as a sketch.
const OLD_SKETCH: &str = "core.sketch";
/// The art of the first one in a drawing, which had none of its own.
const OLD_SKETCH_ART: &str = "sketch";
/// What it drew with if nothing else was picked.
const OLD_SKETCH_COLOR: [f32; 4] = [0.03, 0.17, 0.65, 1.0];

impl Node {
    /// Makes a Brush node of an old Sketch node, which draws like it did.
    fn take_sketch(&mut self) {
        if self.kind != OLD_SKETCH {
            return;
        }
        self.kind = STROKE.into();
        if self.drawing.is_some() {
            self.own.get_or_insert(OLD_SKETCH_ART.into());
        }
        let color = Color::Fixed { space: "linear-srgb".into(), rgba: OLD_SKETCH_COLOR };
        let brush = Value::Object(vec![("name".into(), Value::text("Sketch pencil"))]);
        self.params.extend([(SKETCH.into(), Value::Bool(true)), ("color".into(), color.write()), ("brush".into(), brush)]);
    }
}

/// The art of a node that has its own, which can be that of an old sketch.
fn old_sketch(value: Value) -> Result<Art> {
    let mut art = Art::read(value)?;
    if let Some(sketch) = art.more.remove(OLD_SKETCH_ART) {
        art.strokes.extend(sketch.strokes);
    }
    Ok(art)
}

/// Marks a boundary line that was made from a stroke.
const GENERATED: &str = "generated";

impl Stroke {
    /// Whether this is a boundary line that was made from a stroke.
    pub fn is_generated(&self) -> bool {
        self.extra.iter().any(|(key, value)| key == GENERATED && *value == Value::Bool(true))
    }
}

impl Record for Art {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        let strokes = |v: Value| json::list_owned(v, Stroke::read);
        let sketches = f.read_or("sketches", vec![], strokes)?;
        let mut art = Art {
            strokes: f.read_or("strokes", vec![], strokes)?,
            lines: f.read_or("lines", vec![], strokes)?,
            fills: f.read_or("fills", vec![], |v| json::list_owned(v, Fill::read))?,
            pegs: f.read_or("pegs", vec![], |v| json::list_owned(v, Peg::read))?,
            picture: f.read_or("picture", None, |v| Ok(Some(v.as_str()?.to_string())))?,
            more: f.read_or("more", BTreeMap::new(), |v| v.into_object()?.into_iter().map(|(own, v)| Ok((own, old_sketch(v)?))).collect())?,
            extra: f.rest(),
        };
        if !sketches.is_empty() {
            art.more.entry(OLD_SKETCH_ART.into()).or_default().strokes.extend(sketches);
        }
        Ok(art)
    }
    fn write(&self) -> Value {
        let strokes = |s: &[Stroke]| Value::Array(s.iter().map(Record::write).collect());
        let mut known = vec![
            ("strokes", strokes(&self.strokes)),
            ("lines", strokes(&self.lines)),
            ("fills", Value::Array(self.fills.iter().map(Record::write).collect())),
        ];
        if !self.pegs.is_empty() {
            known.push(("pegs", Value::Array(self.pegs.iter().map(Record::write).collect())));
        }
        known.extend(self.picture.as_ref().map(|p| ("picture", Value::text(p))));
        if !self.more.is_empty() {
            known.push(("more", Value::Object(self.more.iter().map(|(own, art)| (own.clone(), art.write())).collect())));
        }
        object(known, &self.extra)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Color {
    /// A color in one of the project's color models.
    Named { model: Id, color: Id },
    /// Linear RGBA in the named color space, with color not multiplied by alpha.
    /// Channels may exceed 1.
    Fixed { space: String, rgba: [f32; 4] },
    /// Whatever a color picker makes of these values, each time it is shown. The
    /// picker may belong to a plugin that isn't installed.
    Picked { picker: String, version: u32, params: Object },
}

impl Record for Color {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        if let Some(picker) = f.optional("picker") {
            return Ok(Color::Picked {
                picker: picker.as_str()?.into(),
                version: f.read_or("version", 1, |v| v.as_int())?,
                params: f.read_or("params", vec![], Value::into_object)?,
            });
        }
        let color = match f.optional("model") {
            Some(model) => Color::Named { model: model.as_id()?, color: f.read("color", |v| v.as_id())? },
            None => Color::Fixed { space: f.string("space")?, rgba: f.read("rgba", |v| numbers(&v))? },
        };
        // There is nowhere to keep unknown fields, so refuse rather than drop them.
        match f.rest().first() {
            Some((key, _)) => err(format!("unknown color field \"{key}\"")),
            None => Ok(color),
        }
    }
    fn write(&self) -> Value {
        let known = match self {
            Color::Named { model, color } => vec![("model", Value::id(model)), ("color", Value::id(color))],
            Color::Fixed { space, rgba } => vec![("space", Value::text(space)), ("rgba", write_numbers(rgba))],
            Color::Picked { picker, version, params } => vec![
                ("picker", Value::text(picker)),
                ("version", Value::int((*version).into())),
                ("params", Value::Object(params.clone())),
            ],
        };
        object(known, &vec![])
    }
}

pub(crate) fn numbers<const N: usize>(value: &Value) -> Result<[f32; N]> {
    let list = value.as_array()?;
    if list.len() != N {
        return err(format!("expected {N} numbers, found {}", list.len()));
    }
    let mut out = [0.0; N];
    for (out, n) in out.iter_mut().zip(list) {
        *out = n.as_float()?;
    }
    Ok(out)
}
fn read_position(f: &mut Fields, key: &str) -> Result<Option<[f32; 2]>> {
    f.read_or(key, None, |v| numbers(&v).map(Some))
}
pub(crate) fn write_numbers(numbers: &[f32]) -> Value {
    Value::Array(numbers.iter().copied().map(Value::float).collect())
}

/// A point on a cubic Bézier path. Handles are relative to the position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PathPoint {
    pub position: [f32; 2],
    pub handle_in: [f32; 2],
    pub handle_out: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StrokePoint {
    pub path: PathPoint,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub id: Id,
    pub color: Color,
    pub points: Vec<StrokePoint>,
    /// The width of a pencil stroke, which is the same everywhere. The points of
    /// such a stroke have an opacity from 0 to 1 instead of a width.
    pub pencil: Option<f32>,
    /// How the brush that drew it looks, as the settings of that brush. Empty for
    /// a plain round line. What the settings mean is up to whoever draws them.
    pub brush: Object,
    pub extra: Object,
}

impl Stroke {
    /// How wide it is at one of its points.
    pub fn width_at(&self, point: &StrokePoint) -> f32 {
        self.pencil.unwrap_or(point.width)
    }
}

impl Record for Stroke {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        Ok(Stroke {
            id: f.read("id", |v| v.as_id())?,
            color: f.read("color", Color::read)?,
            points: f.read("points", |v| {
                json::list(&v, |p| {
                    let [x, y, ix, iy, ox, oy, width] = numbers(p)?;
                    let path = PathPoint { position: [x, y], handle_in: [ix, iy], handle_out: [ox, oy] };
                    Ok(StrokePoint { path, width })
                })
            })?,
            pencil: f.read_or("pencil", None, |v| v.as_float().map(Some))?,
            brush: f.read_or("brush", vec![], Value::into_object)?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let points = self.points.iter().map(|p| write_numbers(&[&p.path.numbers()[..], &[p.width]].concat()));
        let mut known = vec![("id", Value::id(&self.id)), ("color", self.color.write())];
        known.extend(self.pencil.map(|w| ("pencil", Value::float(w))));
        if !self.brush.is_empty() {
            known.push(("brush", Value::Object(self.brush.clone())));
        }
        known.push(("points", Value::Array(points.collect())));
        object(known, &self.extra)
    }
}

impl PathPoint {
    pub(crate) fn numbers(&self) -> [f32; 6] {
        let ([x, y], [ix, iy], [ox, oy]) = (self.position, self.handle_in, self.handle_out);
        [x, y, ix, iy, ox, oy]
    }
}

/// A filled shape. Each contour is a closed path; later contours can cut holes.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub id: Id,
    pub color: Color,
    pub contours: Vec<Vec<PathPoint>>,
    pub extra: Object,
}

impl Record for Fill {
    fn read(value: Value) -> Result<Self> {
        let mut f = Fields::new(value)?;
        let point = |p: &Value| {
            let [x, y, ix, iy, ox, oy] = numbers(p)?;
            Ok(PathPoint { position: [x, y], handle_in: [ix, iy], handle_out: [ox, oy] })
        };
        Ok(Fill {
            id: f.read("id", |v| v.as_id())?,
            color: f.read("color", Color::read)?,
            contours: f.read("contours", |v| json::list(&v, |c| json::list(c, point)))?,
            extra: f.rest(),
        })
    }
    fn write(&self) -> Value {
        let contour = |c: &Vec<PathPoint>| Value::Array(c.iter().map(|p| write_numbers(&p.numbers())).collect());
        let known = vec![
            ("id", Value::id(&self.id)),
            ("color", self.color.write()),
            ("contours", Value::Array(self.contours.iter().map(contour).collect())),
        ];
        object(known, &self.extra)
    }
}
