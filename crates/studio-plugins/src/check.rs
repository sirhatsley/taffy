//! Checks the shader of a node before it is used. All nodes of a scene share one
//! shader, so a single bad one would leave the whole picture empty.

use naga::valid::{Capabilities, ValidationFlags, Validator};
use studio_compiler::Registry;

/// More than any node needs. The graphics driver copies the code for every use.
pub(crate) const LONGEST: usize = 64 * 1024;

/// Says what is wrong with the shader of a node type, in a way that helps its author.
pub(crate) fn shader(registry: &Registry, id: &str, version: u32) -> Result<(), String> {
    let Some(code) = registry.shader(id, version) else { return Ok(()) };
    let matte = registry.get(id, version).is_some_and(|n| n.inputs().iter().any(|s| s.name == studio_model::MATTE));
    let plain = |text: &str| plain(text, if matte { "..._image(" } else { "input_image(" });
    let near = |span: Option<std::ops::Range<usize>>| {
        let Some(at) = span.map(|s| s.start).filter(|at| code.is_char_boundary(*at)) else { return String::new() };
        let start = code[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = code[at..].find('\n').map_or(code.len(), |i| at + i);
        let line = plain(code[start..end].trim());
        if line.is_empty() { line } else { format!(", in `{line}`") }
    };
    let module = naga::front::wgsl::parse_str(&code).map_err(|e| {
        let span = e.labels().next().and_then(|(span, _)| span.to_range());
        format!("the shader is not valid: {}{}", plain(e.message()), near(span))
    })?;
    Validator::new(ValidationFlags::all(), Capabilities::default()).validate(&module).map(|_| ()).map_err(|e| {
        // The smallest one is closest to the mistake.
        let span = e.spans().filter_map(|(span, _)| span.to_range()).min_by_key(|s| s.len());
        // The outer message only says that something is wrong with a function.
        let mut cause: &dyn std::error::Error = e.as_inner();
        while let Some(inner) = cause.source() {
            cause = inner;
        }
        format!("the shader is not valid: {}{}", plain(&cause.to_string()), near(span))
    })
}

/// Turns code from the compiler back into what the author wrote: names without what
/// was put before them, and `call` for reading a picture.
fn plain(text: &str, call: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("studio_") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let number = |start: &str| {
            let after = rest.strip_prefix(start)?;
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            (digits > 0).then(|| &after[digits..])
        };
        let named = number("studio_k").and_then(|r| r.strip_prefix('_'));
        // Such as `studio_f3(studio_slot + 1u, p, ctx)`.
        let read = || number("studio_f")?.strip_prefix("(studio_slot + ")?.split_once("u, ").map(|(_, r)| r);
        rest = if let Some(after) = named {
            after
        } else if let Some(after) = read() {
            out.push_str(call);
            after
        } else {
            out.push_str("studio_");
            &rest["studio_".len()..]
        };
    }
    out + rest
}
