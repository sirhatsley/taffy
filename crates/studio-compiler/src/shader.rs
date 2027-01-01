//! Generates WGSL for the chains of nodes a scene uses.

use crate::graph::Expr;
use crate::node::{GpuType, Registry, Role};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Arc;

/// Collects programs. Ones already generated are never generated again.
#[derive(Default)]
pub(crate) struct Programs {
    /// Generated functions, by structure.
    functions: BTreeMap<String, usize>,
    kinds: BTreeSet<usize>,
    code: String,
    /// The function each program runs.
    programs: Vec<usize>,
    /// The complete shader, unless something was added since.
    shader: Option<Arc<str>>,
}

impl Programs {
    /// Returns the program for an expression, adding it if it is new.
    pub fn program(&mut self, registry: &Registry, expr: &Expr) -> u32 {
        let function = self.function(registry, expr).0;
        if let Some(i) = self.programs.iter().position(|f| *f == function) {
            return i as u32;
        }
        self.shader = None;
        self.programs.push(function);
        self.programs.len() as u32 - 1
    }

    /// Whether there is a program for an expression.
    pub fn has(&self, expr: &Expr) -> bool {
        self.find(expr).is_some_and(|f| self.programs.contains(&f))
    }

    fn find(&self, expr: &Expr) -> Option<usize> {
        let key = match expr {
            Expr::Node { kind, input, matte, .. } => {
                node_key(*kind, &input.iter().chain(matte).map(|e| self.find(e)).collect::<Option<Vec<_>>>()?)
            }
            Expr::Flat(items) => flat_key(&items.iter().map(|e| self.find(e)).collect::<Option<Vec<_>>>()?),
        };
        self.functions.get(&key).copied()
    }

    pub fn count(&self) -> usize {
        self.programs.len()
    }

    /// Returns the function for an expression and how many slots it uses. A
    /// node's own slot comes first, followed by those of its input and its matte.
    fn function(&mut self, registry: &Registry, expr: &Expr) -> (usize, usize) {
        let parts: Vec<(usize, usize)> = match expr {
            Expr::Node { input, matte, .. } => input.iter().chain(matte).map(|e| self.function(registry, e)).collect(),
            Expr::Flat(items) => items.iter().map(|e| self.function(registry, e)).collect(),
        };
        let used = parts.iter().map(|p| p.1).sum::<usize>();
        let functions: Vec<usize> = parts.iter().map(|p| p.0).collect();
        let (key, slots) = match expr {
            Expr::Node { kind, .. } => (node_key(*kind, &functions), used + 1),
            Expr::Flat(_) => (flat_key(&functions), used),
        };
        if let Some(f) = self.functions.get(&key) {
            return (*f, slots);
        }
        let index = self.functions.len();
        self.functions.insert(key, index);
        let name = format!("studio_f{index}");
        let text = match expr {
            Expr::Node { kind, input, matte, .. } => {
                self.kind(registry, *kind);
                // Each of its pictures is a function, and where its slots start.
                let mut slot = 1;
                let mut pictures = parts.iter().map(|(f, slots)| {
                    let call = format!("studio_f{f}(studio_slot + {slot}u, ");
                    slot += slots;
                    call
                });
                let calls = [input, matte].map(|e| e.as_ref().and_then(|_| pictures.next()));
                registry.types[*kind].kernel.sample(&name, &prefix(*kind), calls)
            }
            Expr::Flat(_) => flat(&name, &parts),
        };
        self.code.push_str(&text);
        (index, slots)
    }

    /// Adds the code shared by every use of a node type.
    fn kind(&mut self, registry: &Registry, kind: usize) {
        if !self.kinds.insert(kind) {
            return;
        }
        let registered = &registry.types[kind];
        let prefix = prefix(kind);
        let mut fields = String::new();
        let mut reads = vec![];
        let mut offset = 0;
        for (name, ty) in registered.node.params() {
            let float = |i: usize| format!("bitcast<f32>(studio_params[at + {}u])", offset + i);
            let word = |i: usize| format!("studio_params[at + {}u]", offset + i);
            let (wgsl, read) = match ty {
                GpuType::Float => ("f32", float(0)),
                GpuType::Vec2 => ("vec2f", format!("vec2f({}, {})", float(0), float(1))),
                GpuType::Vec4 => ("vec4f", format!("vec4f({}, {}, {}, {})", float(0), float(1), float(2), float(3))),
                GpuType::Shapes => ("Shapes", format!("Shapes({}, {})", word(0), word(1))),
                GpuType::Picture => ("Picture", format!("Picture({}, {}, {})", word(0), word(1), word(2))),
                GpuType::Numbers => ("Numbers", format!("Numbers({}, {})", word(0), word(1))),
            };
            writeln!(fields, "{name}: {wgsl},").unwrap();
            reads.push(read);
            offset += ty.words();
        }
        if reads.is_empty() {
            // WGSL has no empty structs.
            (fields, reads) = ("studio_unused: u32,\n".into(), vec!["0u".into()]);
        }
        writeln!(self.code, "// ---- {}@{} ----", clean(registered.node.id()), registered.node.version()).unwrap();
        writeln!(self.code, "struct {prefix}Params {{\n{fields}}}").unwrap();
        writeln!(self.code, "fn {prefix}load(at: u32) -> {prefix}Params {{\nreturn {prefix}Params({});\n}}", reads.join(", ")).unwrap();
        self.code.push_str(&registered.kernel.helpers(&prefix));
    }

    /// The complete shader for every program so far.
    pub fn shader(&mut self) -> Arc<str> {
        if self.shader.is_none() {
            self.shader = Some(self.build().into());
        }
        self.shader.clone().expect("just built")
    }

    fn build(&self) -> String {
        let mut cases = String::new();
        for (i, f) in self.programs.iter().enumerate() {
            writeln!(cases, "case {i}u: {{ return studio_f{f}(slot, p, ctx); }}").unwrap();
        }
        let dispatch = format!(
            "fn studio_program(program: u32, slot: u32, p: vec2f, ctx: Ctx) -> vec4f {{\n\
             switch program {{\n{cases}default: {{ return vec4f(0.0); }}\n}}\n}}\n"
        );
        [include_str!("host.wgsl"), "\n", &self.code, &dispatch].concat()
    }
}

/// The shader for one type of node. Its pictures are empty.
pub(crate) fn alone(registry: &Registry, kind: usize) -> Option<Arc<str>> {
    let registered = &registry.types[kind];
    let empty = |has: bool| has.then(|| Box::new(Expr::Flat(vec![])));
    let input = match registered.node.role() {
        Role::Value | Role::Composite => return None,
        Role::Source => false,
        Role::PerLayer | Role::Flatten | Role::Retime => true,
    };
    let expr = Expr::Node { kind, values: vec![], live: None, input: empty(input), matte: empty(registered.takes_matte()) };
    let mut programs = Programs::default();
    programs.program(registry, &expr);
    Some(programs.shader())
}

fn node_key(kind: usize, input: &[usize]) -> String {
    format!("node {kind} {input:?}")
}
fn flat_key(parts: &[usize]) -> String {
    format!("flat {parts:?}")
}

/// A function that blends several others, front to back.
fn flat(name: &str, parts: &[(usize, usize)]) -> String {
    let mut out = format!("fn {name}(studio_slot: u32, p: vec2f, ctx: Ctx) -> vec4f {{\nvar color = vec4f(0.0);\n");
    let mut offset = 0;
    for (function, slots) in parts {
        writeln!(out, "color = studio_over(color, studio_f{function}(studio_slot + {offset}u, p, ctx));").unwrap();
        writeln!(out, "if (color.a >= studio_opaque) {{ return color; }}").unwrap();
        offset += slots;
    }
    out + "return color;\n}\n"
}

impl GpuType {
    /// Size in 32-bit words.
    pub(crate) fn words(self) -> usize {
        match self {
            GpuType::Float => 1,
            GpuType::Vec2 | GpuType::Shapes | GpuType::Numbers => 2,
            GpuType::Picture => 3,
            GpuType::Vec4 => 4,
        }
    }
}

fn prefix(kind: usize) -> String {
    format!("studio_k{kind}_")
}

/// Makes a plugin's name safe to put in a comment.
fn clean(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_graphic()).collect()
}
