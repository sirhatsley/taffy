//! What the types of nodes say about themselves, as far as changing a scene needs
//! it. The registry of the node types fills this in, so that commands treat a plugin
//! like a node that comes with the program.

use crate::commands::{BITMAP, DRAWING_PEG, FILL, PEGS, STROKE};
use crate::{IMAGE, Id, Node, Scene, TIMING, Upgrade};
use std::collections::BTreeMap;

/// What a wire carries. Apart from images, everything is worked out on the CPU
/// once per frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValueType {
    Image,
    Number,
    Point,
    /// Linear RGBA, not multiplied by alpha.
    Color,
    /// A place that other things can follow, with its angle and size.
    Peg,
    /// All pegs of a layer's drawings. An input for a peg can take it, and then
    /// the user chooses one of them.
    Pegs,
    /// A movement with a turn, a size and a point to do that around. A peg isn't one,
    /// since it is a place.
    Transformation,
    /// The strokes of a drawing, as curves.
    Shapes,
    /// Which drawing to show on each frame. A node gives this by saving a list
    /// called `timing`, which [`Node::timing`] describes, so that everything else in
    /// the program can follow it too.
    Timing,
    /// Moments when something happens. An input for these takes a timing as well, and
    /// then every new drawing is one. It doesn't go the other way round, since marks
    /// have no drawings to show.
    Marks,
}

impl ValueType {
    /// Whether an input of this type can take a value of another type. A picture
    /// brings the pegs of what is in it.
    pub fn accepts(self, from: ValueType) -> bool {
        use ValueType::{Image, Marks, Peg, Pegs, Point, Timing};
        self == from || matches!((self, from), (Point, Peg) | (Peg, Image | Point | Pegs) | (Marks, Timing))
    }
    pub fn label(self) -> &'static str {
        match self {
            ValueType::Image => "picture",
            ValueType::Number => "number",
            ValueType::Point => "point",
            ValueType::Color => "color",
            ValueType::Peg => "peg",
            ValueType::Pegs => "list of pegs",
            ValueType::Transformation => "transformation",
            ValueType::Shapes => "list of strokes",
            ValueType::Timing => "timing",
            ValueType::Marks => "list of marks",
        }
    }
}

/// What the types of nodes that come with the program start with, as in
/// `core.blur`.
pub const CORE: &str = "core";

/// The plugin that a type of node is from, which is the part of its ID before the
/// dot. `None` for one that comes with the program.
pub fn plugin_of(kind: &str) -> Option<&str> {
    kind.split_once('.').map(|(plugin, _)| plugin).filter(|p| *p != CORE)
}

/// Whether something can be the ID of a plugin: lowercase letters, digits and single
/// `-`, starting with a letter. It is also the name of a folder.
pub fn is_plugin_id(id: &str) -> bool {
    let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    // Windows can't have files with these names.
    let reserved = ["con", "prn", "aux", "nul"].contains(&id) || id.strip_prefix("com").or(id.strip_prefix("lpt")).is_some_and(|n| n.len() == 1 && n != "0" && n.as_bytes()[0].is_ascii_digit());
    id.starts_with(|c: char| c.is_ascii_lowercase()) && !id.ends_with('-') && !id.contains("--") && id.len() <= 40 && id.chars().all(fits) && !reserved
}

/// What one type of node says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeInfo {
    /// Everything that a value can be connected to, which includes settings.
    pub inputs: Vec<(String, ValueType)>,
    /// Everything besides the picture.
    pub outputs: Vec<(String, ValueType)>,
    /// Whether it changes a picture, or puts several together.
    pub takes_picture: bool,
    pub makes_picture: bool,
    /// Whether it has drawings, or shows those of another node.
    pub in_drawing: bool,
    /// The settings whose keyframes are markers. Each one lasts until the next, so
    /// they have no types.
    pub marked: Vec<String>,
    /// Where it goes in a drawing that it is added to.
    pub goes: Goes,
    /// How nodes of older versions become this one.
    pub upgrades: Vec<Upgrade>,
}

/// Where a node goes in a drawing when it is added to one that has something already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goes {
    /// In front of everything, like lines.
    Front,
    /// Right behind the first lines.
    #[default]
    BehindLines,
    /// Behind everything except for what is at the back, like colors.
    BehindAll,
    /// At the back, like a picture to draw on.
    Back,
}

impl NodeInfo {
    pub fn input(&self, name: &str) -> Option<ValueType> {
        self.inputs.iter().find(|i| i.0 == name).map(|i| i.1)
    }
    pub fn output(&self, name: &str) -> Option<ValueType> {
        if name == IMAGE {
            return self.makes_picture.then_some(ValueType::Image);
        }
        self.outputs.iter().find(|o| o.0 == name).map(|o| o.1)
    }
}

/// The types of nodes that are installed, by ID and version. It is empty in a program
/// that only reads scenes, and then nothing is checked against it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog(BTreeMap<String, BTreeMap<u32, NodeInfo>>);

impl Catalog {
    pub fn add(&mut self, kind: &str, version: u32, info: NodeInfo) {
        self.0.entry(kind.into()).or_default().insert(version, info);
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn of(&self, node: &Node) -> Option<&NodeInfo> {
        self.0.get(&node.kind)?.get(&node.kind_version)
    }
    pub(crate) fn versions(&self, kind: &str) -> impl DoubleEndedIterator<Item = (u32, &NodeInfo)> {
        self.0.get(kind).into_iter().flatten().map(|(version, info)| (*version, info))
    }
    /// The newest version of a type.
    pub fn newest(&self, kind: &str) -> Option<&NodeInfo> {
        self.0.get(kind)?.last_key_value().map(|(_, info)| info)
    }
}

/// These go by the catalog. For a type that isn't in it, only the nodes that the
/// format of a drawing depends on are known.
impl Scene {
    /// Whether a type of node has drawings and hands their timing on, as a Brush does.
    pub fn gives_timing(&self, kind: &str) -> bool {
        self.catalog.newest(kind).map_or(kind == STROKE, |i| i.in_drawing && i.output(TIMING) == Some(ValueType::Timing))
    }
    /// Whether a type of node has the pegs of drawings.
    pub fn has_drawing_pegs(&self, kind: &str) -> bool {
        self.catalog.newest(kind).map_or(kind == DRAWING_PEG, |i| i.in_drawing && i.output(PEGS) == Some(ValueType::Pegs))
    }
    /// Where a type of node goes in a drawing.
    pub fn goes(&self, kind: &str) -> Goes {
        self.catalog.newest(kind).map_or_else(
            || match kind {
                STROKE => Goes::Front,
                FILL => Goes::BehindAll,
                BITMAP => Goes::Back,
                _ => Goes::BehindLines,
            },
            |i| i.goes,
        )
    }
    /// Whether the keyframes of a setting are markers.
    pub fn is_marked(&self, node: &Node, setting: &str) -> bool {
        self.catalog.of(node).is_some_and(|i| i.marked.iter().any(|m| m == setting))
    }
    /// Whether something is an effect, which changes the picture that it gets.
    pub fn is_effect(&self, id: &Id) -> bool {
        let node = self.nodes.get(id).filter(|n| !n.draws() && n.kind != crate::commands::COMPOSITE);
        node.is_some_and(|n| self.catalog.newest(&n.kind).is_some_and(|i| i.takes_picture))
    }
    /// Whether a type of node makes a picture. If it isn't known, the nodes that are
    /// there already tell.
    pub fn makes_picture(&self, kind: &str) -> bool {
        if let Some(info) = self.catalog.newest(kind) {
            return info.makes_picture;
        }
        let mut like = self.nodes.iter().filter(|(_, n)| n.kind == kind && n.drawing.is_some()).peekable();
        let known = like.peek().is_some();
        kind != DRAWING_PEG && (!known || like.any(|(id, _)| self.wires.values().any(|w| w.is_picture() && w.from == *id)))
    }
}
