//! Checks a node's WGSL and renames what it defines, so that nodes from
//! different plugins can share one shader.
//!
//! This works on tokens. Renaming every use of a module-level name is safe even
//! where a local variable has the same name, because both change together. Only
//! struct members are separate, and those are recognised by position.

use studio_api::node::Role;
use std::collections::BTreeSet;

/// Names starting with this belong to the compiler.
pub(crate) const RESERVED: &str = "studio_";

/// Names the compiler provides to node code.
const PROVIDED: [&str; 18] = [
    "Ctx", "Shapes", "shapes_color", "strokes_color", "fills_color", "Numbers", "number_at", "point_at", "random", "params", "input_image", "matte_image", "to_display",
    "from_display", "luminance", "noise_at", "Picture", "picture_at",
];
/// The functions that read a node's pictures.
const PICTURES: [&str; 2] = ["input_image", "matte_image"];

/// WGSL's keywords and the words it reserves, separated by spaces.
const KEYWORDS: &str = "\
    alias break case const const_assert continue continuing default diagnostic discard else enable false fn for \
    if let loop override requires return struct switch true var while NULL Self abstract active alignas alignof \
    as asm asm_fragment async attribute auto await become cast catch class co_await co_return co_yield coherent \
    column_major common compile compile_fragment concept const_cast consteval constexpr constinit crate debugger \
    decltype delete demote demote_to_helper do dynamic_cast enum explicit export extends extern external \
    fallthrough filter final finally friend from fxgroup get goto groupshared highp impl implements import \
    inline instanceof interface layout lowp macro macro_rules match mediump meta mod module move mut mutable \
    namespace new nil noexcept noinline nointerpolation non_coherent noncoherent noperspective null nullptr of \
    operator package packoffset parameter pass patch pixelfragment precise precision premerge priv protected pub \
    public readonly ref regardless register reinterpret_cast require resource restrict self set shared sizeof \
    smooth snorm static static_assert static_cast std subroutine super target template this thread_local throw \
    trait try type typedef typeid typename typeof union unless unorm unsafe unsized use using varying virtual \
    volatile wgsl where with writeonly yield";

pub(crate) fn is_plain_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !name.starts_with(RESERVED)
        && !KEYWORDS.split_whitespace().any(|word| word == name)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Name,
    /// Numbers and symbols. Except for `->`, symbols are single characters.
    Other,
}

#[derive(Clone, Debug)]
struct Token {
    kind: Kind,
    text: String,
    /// Whether a space or comment came before. Symbols that were together, such
    /// as `>=`, must stay together.
    space: bool,
}

impl Token {
    fn text(&self) -> &str {
        &self.text
    }
    fn is_name(&self) -> bool {
        self.kind == Kind::Name
    }
}

/// A node's shader code, ready to be given its final names.
pub(crate) struct Kernel {
    /// Everything except `sample`.
    helpers: Vec<Token>,
    /// The names of `sample`'s two arguments.
    arguments: [String; 2],
    body: Vec<Token>,
    defined: BTreeSet<String>,
}

fn lex(text: &str) -> Result<Vec<Token>, String> {
    if !text.is_ascii() {
        // Allowed in comments by WGSL, but never needed.
        return Err("only plain ASCII is supported in shader code".into());
    }
    let b = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    let mut space = false;
    let name = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < b.len() {
        let start = i;
        let kind = if b[i].is_ascii_whitespace() {
            i += 1;
            space = true;
            continue;
        } else if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' && b[i] != b'\r' {
                i += 1;
            }
            space = true;
            continue;
        } else if b[i..].starts_with(b"/*") {
            let mut depth = 0;
            loop {
                if b[i..].starts_with(b"/*") {
                    (i, depth) = (i + 2, depth + 1);
                } else if b[i..].starts_with(b"*/") {
                    (i, depth) = (i + 2, depth - 1);
                } else {
                    i += 1;
                }
                if depth == 0 {
                    break;
                }
                if i >= b.len() {
                    return Err("a comment is not closed".into());
                }
            }
            space = true;
            continue;
        } else if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            while i < b.len() && name(b[i]) {
                i += 1;
            }
            Kind::Name
        } else if b[i].is_ascii_digit() || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            // Suffixes and exponents such as `1.5e-3f` are part of the number.
            let hex = b[i..].starts_with(b"0x") || b[i..].starts_with(b"0X");
            while i < b.len()
                && (name(b[i])
                    || b[i] == b'.'
                    || (matches!(b[i], b'+' | b'-')
                        && matches!((hex, b[i - 1]), (false, b'e' | b'E') | (true, b'p' | b'P'))))
            {
                i += 1;
            }
            Kind::Other
        } else {
            i += if b[i..].starts_with(b"->") { 2 } else { 1 };
            Kind::Other
        };
        out.push(Token { kind, text: text[start..i].into(), space });
        space = false;
    }
    Ok(out)
}

/// The index just past the bracket that closes the one at `open`.
fn skip_block(tokens: &[Token], open: usize) -> Result<usize, String> {
    let mut depth = 0;
    for (i, t) in tokens.iter().enumerate().skip(open) {
        match t.text() {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Ok(i + 1);
        }
    }
    Err("a `{` is not closed".into())
}

impl Kernel {
    pub fn parse(text: &str, role: Role, matte: bool) -> Result<Kernel, String> {
        let tokens = lex(text)?;
        for t in &tokens {
            if t.text.starts_with(RESERVED) {
                return Err(format!("`{}` is reserved", t.text));
            }
            if t.text == "@" {
                return Err("attributes are not allowed".into());
            }
            if t.text == "input_image" && role == Role::Source {
                return Err("a source node has no input".into());
            }
            if t.text == "matte_image" && !matte {
                return Err("the node has no picture input called \"matte\"".into());
            }
        }

        let mut kernel =
            Kernel { helpers: vec![], arguments: Default::default(), body: vec![], defined: BTreeSet::new() };
        let mut found = false;
        let mut i = 0;
        while i < tokens.len() {
            let keyword = tokens[i].text();
            if keyword == ";" {
                i += 1;
                continue;
            }
            let ends_with_block = match keyword {
                "fn" | "struct" => true,
                "const" | "alias" => false,
                other => return Err(format!("`{other}` is not allowed outside a function")),
            };
            let Some(name) = tokens.get(i + 1).filter(|t| t.is_name()).map(|t| &t.text) else {
                return Err(format!("expected a name after `{keyword}`"));
            };
            if PROVIDED.contains(&name.as_str()) || !kernel.defined.insert(name.clone()) {
                return Err(format!("`{name}` is already defined"));
            }
            let find = |what: &str| {
                let at = tokens[i..].iter().position(|t| t.text() == what);
                at.map(|n| i + n).ok_or_else(|| format!("expected `{what}` after `{name}`"))
            };
            if keyword == "fn" && name == "sample" {
                let open = find("{")?;
                let end = skip_block(&tokens, open)?;
                kernel.arguments = signature(&tokens[i..open]).ok_or("`sample` must be declared as `fn sample(p: vec2f, ctx: Ctx) -> vec4f`")?;
                kernel.body = tokens[open + 1..end - 1].to_vec();
                found = true;
                i = end;
            } else {
                let end = if ends_with_block { skip_block(&tokens, find("{")?)? } else { find(";")? + 1 };
                let item = &tokens[i..end];
                if let Some(t) = item.iter().find(|t| t.text == "params" || PICTURES.contains(&t.text())) {
                    return Err(format!("`{}` can only be used inside `sample`", t.text()));
                }
                kernel.helpers.extend_from_slice(item);
                i = end;
            }
        }
        if !found {
            return Err("there is no `sample` function".into());
        }
        Ok(kernel)
    }

    /// Whether it can read `ctx.time`, or passes the context on to something that can.
    pub fn uses_time(&self) -> bool {
        let time = |tokens: &[Token]| tokens.windows(2).any(|t| t[0].text() == "." && t[1].text() == "time");
        time(&self.helpers) || time(&self.body)
    }

    pub fn helpers(&self, prefix: &str) -> String {
        self.rename(&self.helpers, prefix, &[None, None])
    }

    /// The `sample` function. It takes the index of the node's slot. `pictures`
    /// has the start of a call for each one that the node can read.
    pub fn sample(&self, name: &str, prefix: &str, pictures: [Option<String>; 2]) -> String {
        let [p, ctx] = self.arguments.each_ref().map(|a| self.new_name(a, prefix));
        let body = self.rename(&self.body, prefix, &pictures);
        format!(
            "fn {name}(studio_slot: u32, {p}: vec2f, {ctx}: Ctx) -> vec4f {{\n\
             let params = {prefix}load(studio_slots[studio_slot]);\n{body}\n}}\n"
        )
    }

    fn new_name(&self, name: &str, prefix: &str) -> String {
        if self.defined.contains(name) { format!("{prefix}{name}") } else { name.into() }
    }

    fn rename(&self, tokens: &[Token], prefix: &str, pictures: &[Option<String>; 2]) -> String {
        let mut out = String::new();
        // The brace depth inside a struct declaration, if any.
        let mut in_struct: Option<u32> = None;
        for (i, t) in tokens.iter().enumerate() {
            let before = i.checked_sub(1).map(|i| tokens[i].text());
            let after = tokens.get(i + 1).map(Token::text);
            if t.space && !matches!(before, None | Some(";" | "{" | "}")) {
                out.push(' ');
            }
            match t.text() {
                "struct" => in_struct = Some(0),
                "{" => in_struct = in_struct.map(|depth| depth + 1),
                "}" => in_struct = None,
                _ => {}
            }
            let member = before == Some(".")
                || (in_struct == Some(1) && after == Some(":") && matches!(before, Some("{" | ",")));
            // `input_image(p, ctx)` becomes `studio_f3(studio_slot + 1u, p, ctx)`.
            let call = |name: &str| PICTURES.iter().position(|p| *p == name).and_then(|i| pictures[i].as_ref());
            if !t.is_name() {
                // The call has its bracket already.
                if t.text() != "(" || before.and_then(call).is_none() {
                    out.push_str(t.text());
                }
            } else if member {
                out.push_str(t.text());
            } else if let Some(call) = call(t.text()) {
                out.push_str(call);
            } else {
                out.push_str(&self.new_name(t.text(), prefix));
            }
            if matches!(t.text(), ";" | "{" | "}") {
                out.push('\n');
            }
        }
        out
    }
}

/// Reads the argument names from `fn sample(p: vec2f, ctx: Ctx) -> vec4f`.
fn signature(tokens: &[Token]) -> Option<[String; 2]> {
    let text: Vec<&str> = tokens.iter().map(Token::text).filter(|t| *t != ",").collect();
    match text[..] {
        ["fn", "sample", "(", p, ":", "vec2f", ctx, ":", "Ctx", ")", "->", "vec4f"] if p != ctx => {
            Some([p.into(), ctx.into()])
        }
        _ => None,
    }
}
