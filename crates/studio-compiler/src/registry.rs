//! The node types that a compiler knows, and what it checks about them.

use crate::kernel::Kernel;
use std::collections::BTreeMap;
use std::sync::Arc;
use studio_api::host::Host;
use studio_api::{
    ColorPicker, Data, Description, Eval, Follow, GpuType, Input, Interact, MediaKind, NodeType, Pickers, Resize, Role, Setting, Socket, Tool, ToolPreset, ValueType, ViewOption,
};
use studio_model::json::{Object, Value};
use studio_model::{CORE, Catalog, Effect, IMAGE, MATTE, NodeInfo, plugin_of};

/// A type of node in a [`Registry`]: what it said about itself, and how it works. What
/// it does can be used like that of any [`NodeType`].
pub struct NodeKind {
    about: Description,
    node: Box<dyn NodeType>,
    pub(crate) kernel: Kernel,
}

impl std::ops::Deref for NodeKind {
    type Target = dyn NodeType;
    fn deref(&self) -> &Self::Target {
        &*self.node
    }
}

/// Everything in its [`Description`], and what depends on both that and the node.
impl NodeKind {
    pub fn id(&self) -> &str {
        &self.about.id
    }
    pub fn label(&self) -> &str {
        &self.about.label
    }
    pub fn group(&self) -> &str {
        &self.about.group
    }
    pub fn about(&self) -> &str {
        &self.about.about
    }
    pub fn settings(&self) -> &[Setting] {
        &self.about.settings
    }
    pub fn inputs(&self) -> &[Socket] {
        &self.about.inputs
    }
    pub fn outputs(&self) -> &[Socket] {
        &self.about.outputs
    }
    pub fn tools(&self) -> &[Tool] {
        &self.about.tools
    }
    pub fn tool_defaults(&self) -> &[&'static str] {
        &self.about.tool_defaults
    }
    pub fn presets(&self) -> &[ToolPreset] {
        &self.about.presets
    }
    pub fn view_options(&self) -> &[ViewOption] {
        &self.about.view_options
    }
    pub fn starting_markers(&self) -> &[(&'static str, f32)] {
        &self.about.starting_markers
    }
    pub fn params(&self) -> &[(&'static str, GpuType)] {
        &self.about.params
    }
    pub fn version(&self) -> u32 {
        self.about.version
    }
    pub fn role(&self) -> Role {
        self.about.role
    }
    pub fn in_drawing(&self) -> bool {
        self.about.in_drawing
    }
    pub fn shows_strokes(&self) -> bool {
        self.about.shows_strokes
    }
    /// The kinds of files that it can show, if it is nothing without them.
    pub fn files(&self) -> &[MediaKind] {
        &self.about.files
    }
    pub fn follows(&self) -> Option<Follow> {
        self.about.follows
    }
    /// The WGSL that the node brought.
    pub fn code(&self) -> &str {
        &self.about.kernel
    }
    pub fn takes_matte(&self) -> bool {
        has_matte(&self.about)
    }
    /// What a node with these settings is called until the user names it.
    pub fn title(&self, params: &Object) -> &str {
        self.node.title(params).unwrap_or(self.label())
    }
    /// What the user can do with it, which may be nothing.
    pub fn interact(&self) -> &dyn Interact {
        struct Nothing;
        impl Interact for Nothing {}
        self.node.interact().unwrap_or(&Nothing)
    }
    /// What [ and ] do to the settings of the tools. See [`Interact::resize`].
    pub fn resize(&self, tool: Option<&str>, values: &Object, to: Resize) -> Object {
        if let Some(own) = self.interact().resize(tool, values, to) {
            return own;
        }
        let tools = self.tools();
        let own = tools.iter().find(|t| Some(t.name) == tool && t.size.is_some());
        let size = own.or(tools.iter().find(|t| t.size.is_some())).and_then(|t| t.settings.iter().find(|s| Some(s.name) == t.size));
        let Some(Setting { name, input: Input::Number { default, min, max, .. }, .. }) = size else { return vec![] };
        let now = values.iter().find(|(key, _)| key == name).and_then(|(_, v)| v.as_float().ok()).unwrap_or(*default);
        vec![(name.to_string(), Value::float(to.apply(now, *min, *max)))]
    }
}

/// The node types available to a compiler. A copy shares the types with the
/// original, so it costs little.
#[derive(Clone)]
pub struct Registry {
    pub(crate) types: Vec<Arc<NodeKind>>,
    index: BTreeMap<(String, u32), usize>,
    pickers: Vec<Arc<dyn ColorPicker>>,
}

/// The value of one of a node's outputs. It fails if that isn't what the node says
/// it has there. An output that it doesn't have gives nothing.
pub(crate) fn checked_output(node: &NodeKind, eval: &Eval, name: &str) -> Result<Option<Data>, String> {
    let Some(socket) = node.outputs().iter().find(|s| s.name == name) else { return Ok(None) };
    match node.output(eval, name) {
        Some(data) if data.kind() != socket.kind => {
            Err(format!("{} returned a {} for \"{name}\", which is a {}", node.id(), data.kind().label(), socket.kind.label()))
        }
        data => Ok(data),
    }
}

fn has_matte(about: &Description) -> bool {
    about.inputs.iter().any(|s| s.name == MATTE && s.kind == ValueType::Image)
}

impl Registry {
    /// An effect's type, and its values without anything that depends on the view.
    pub(crate) fn eval<'a>(&'a self, effect: &Effect<'a>) -> Option<(&'a NodeKind, Eval<'a>)> {
        let Effect { node, frame, looped, .. } = *effect;
        let kind = self.get(&node.kind, node.kind_version)?;
        let mut eval = Eval::new(&node.params, Host { keys: &node.keys, settings: kind.settings(), looped, ..Host::default() });
        eval.time = frame as f32;
        eval.frame = effect.now;
        Some((kind, eval))
    }

    /// What the commands that change scenes need to know about the node types. See
    /// `Editor::set_catalog`.
    pub fn catalog(&self) -> Catalog {
        let mut out = Catalog::default();
        for node in self.types() {
            let settings = node.settings().iter().filter_map(|s| Some((s.name.to_string(), s.input.kind()?)));
            let info = NodeInfo {
                inputs: node.inputs().iter().map(|s| (s.name.to_string(), s.kind)).chain(settings).collect(),
                outputs: node.outputs().iter().map(|s| (s.name.to_string(), s.kind)).collect(),
                takes_picture: !matches!(node.role(), Role::Source | Role::Value),
                makes_picture: node.role() != Role::Value,
                in_drawing: node.in_drawing(),
                marked: node.settings().iter().filter(|s| s.marked.is_some()).map(|s| s.name.to_string()).collect(),
                goes: node.about.goes,
                upgrades: node.about.upgrades.clone(),
            };
            out.add(node.id(), node.version(), info);
        }
        out
    }

    /// The type of an input, or of a setting that can be connected.
    pub fn input_type(&self, node: &studio_model::Node, name: &str) -> Option<ValueType> {
        let kind = self.get(&node.kind, node.kind_version)?;
        let own = kind.inputs().iter().find(|s| s.name == name).map(|s| s.kind);
        own.or_else(|| kind.settings().iter().find(|s| s.name == name)?.input.kind())
    }
    pub fn output_type(&self, node: &studio_model::Node, name: &str) -> Option<ValueType> {
        let kind = self.get(&node.kind, node.kind_version)?;
        kind.outputs().iter().find(|s| s.name == name).map(|s| s.kind)
    }

    /// Every number of an effect that can have keyframes: its name, a label if
    /// it is a setting, and its value now.
    pub fn numbers(&self, effect: &Effect) -> Vec<(String, Option<&'static str>, f32)> {
        let Some((kind, eval)) = self.eval(effect) else { return vec![] };
        let settings = kind.settings().iter().filter(|s| s.animates).filter_map(|s| match s.input {
            Input::Number { default, .. } => Some((s.name.to_string(), Some(s.label), eval.number(s.name, default))),
            _ => None,
        });
        let more = kind.more_numbers(&eval).into_iter().map(|(name, default)| {
            let value = eval.number(&name, default);
            (name, None, value)
        });
        settings.chain(more).collect()
    }

    /// The lists of an effect that can have keyframes, each with what it is now.
    pub fn lists(&self, effect: &Effect) -> Vec<(&'static str, Arc<[f32]>)> {
        let Some((kind, eval)) = self.eval(effect) else { return vec![] };
        kind.settings().iter().filter(|s| s.input == Input::List).map(|s| (s.name, eval.list(s.name))).collect()
    }

    pub fn empty() -> Registry {
        Registry { types: vec![], index: BTreeMap::new(), pickers: vec![] }
    }

    /// A registry with the built-in nodes, which are added like any others.
    pub fn builtin() -> Registry {
        let mut r = Registry::empty();
        for node in studio_nodes::all() {
            r.add(node).expect("built-in nodes are valid");
        }
        for picker in studio_nodes::pickers::all() {
            r.add_picker(picker).expect("built-in color pickers are valid");
        }
        r
    }

    /// Makes a color picker available.
    pub fn add_picker(&mut self, picker: Box<dyn ColorPicker>) -> Result<(), String> {
        if self.picker(picker.id(), picker.version()).is_some() {
            return Err(format!("{}@{} is already registered", picker.id(), picker.version()));
        }
        self.pickers.push(picker.into());
        Ok(())
    }

    /// The view options of every node type, each once.
    pub fn view_options(&self) -> Vec<ViewOption> {
        let mut out: Vec<ViewOption> = vec![];
        for option in self.types().flat_map(|t| t.view_options()) {
            if !out.iter().any(|o| o.name == option.name) {
                out.push(*option);
            }
        }
        out
    }

    /// Checks a node type and makes it available.
    pub fn add(&mut self, node: Box<dyn NodeType>) -> Result<(), String> {
        let about = node.describe();
        let name = format!("{}@{}", about.id, about.version);
        let key = (about.id.to_string(), about.version);
        if self.index.contains_key(&key) {
            return Err(format!("{name} is already registered"));
        }
        for (i, (param, _)) in about.params.iter().enumerate() {
            let named = |p: &&(&str, GpuType)| p.0 == *param;
            if !crate::kernel::is_plain_name(param) || about.params[..i].iter().any(|p| named(&p)) {
                return Err(format!("{name}: \"{param}\" can't be used as a parameter name"));
            }
        }
        let sockets = || about.inputs.iter().map(|s| s.name).chain(about.settings.iter().map(|s| s.name));
        if let Some(twice) = sockets().enumerate().find_map(|(i, s)| (s == "image" || sockets().take(i).any(|o| o == s)).then_some(s)) {
            return Err(format!("{name}: there are two inputs called \"{twice}\""));
        }
        if let Some(u) = about.upgrades.iter().find(|u| u.from >= about.version) {
            return Err(format!("{name}: version {} isn't older than this one", u.from));
        }
        let outputs = || about.outputs.iter().map(|s| s.name);
        if let Some(twice) = outputs().enumerate().find_map(|(i, s)| (s == IMAGE || outputs().take(i).any(|o| o == s)).then_some(s)) {
            return Err(format!("{name}: there are two outputs called \"{twice}\""));
        }
        // A node without an image is never drawn.
        let none = "fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(0.0); }";
        let code = if about.role == Role::Value { none } else { &*about.kernel };
        let kernel = Kernel::parse(code, about.role, has_matte(&about)).map_err(|e| format!("{name}: {e}"))?;
        self.index.insert(key, self.types.len());
        self.types.push(Arc::new(NodeKind { about, node, kernel }));
        Ok(())
    }

    /// Adds everything that a plugin has, or nothing if something in it is wrong.
    /// Its types must be called `<plugin>.<name>`, so that two plugins never get in
    /// each other's way, and a missing type says which plugin it is from.
    pub fn add_plugin(&mut self, plugin: &str, nodes: Vec<Box<dyn NodeType>>) -> Result<(), String> {
        if plugin == CORE || !studio_model::is_plugin_id(plugin) {
            return Err(format!("\"{plugin}\" can't be the ID of a plugin"));
        }
        let mut new = self.clone();
        for node in nodes {
            let id = node.describe().id;
            if plugin_of(&id) != Some(plugin) {
                return Err(format!("{id} must start with \"{plugin}.\""));
            }
            new.add(node)?;
        }
        *self = new;
        Ok(())
    }

    /// The whole WGSL for one node type with nothing connected to it, to check it by
    /// itself. `None` if it isn't there or makes no picture.
    pub fn shader(&self, id: &str, version: u32) -> Option<Arc<str>> {
        crate::shader::alone(self, self.find(id, version)?)
    }

    /// The newest version of every node type, for lists to add one from. Scenes can
    /// still have the older ones.
    pub fn newest_types(&self) -> impl Iterator<Item = &NodeKind> {
        self.types().filter(|t| self.newest(t.id()).is_some_and(|n| n.version() == t.version()))
    }
    /// The newest version of a node type, for a new node.
    pub fn newest(&self, id: &str) -> Option<&NodeKind> {
        let of_id = (id.to_string(), 0)..=(id.to_string(), u32::MAX);
        self.index.range(of_id).next_back().map(|(_, i)| &*self.types[*i])
    }

    /// Every node type, in the order they were added.
    pub fn types(&self) -> impl Iterator<Item = &NodeKind> {
        self.types.iter().map(|t| &**t)
    }
    pub fn get(&self, id: &str, version: u32) -> Option<&NodeKind> {
        self.find(id, version).map(|i| &*self.types[i])
    }

    pub(crate) fn find(&self, id: &str, version: u32) -> Option<usize> {
        self.index.get(&(id.to_string(), version)).copied()
    }
}

impl Pickers for Registry {
    fn pickers(&self) -> Vec<&dyn ColorPicker> {
        self.pickers.iter().map(|p| &**p).collect()
    }
}
