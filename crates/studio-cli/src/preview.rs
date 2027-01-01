//! Writes a scene as a single web page. This is a stand-in until the desktop
//! renderer exists, and a way to check the compiler's output on a real GPU.

use crate::Result;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use studio_compiler::{Compiler, Frame, Images};
use studio_model::{json, store};

pub fn write(dir: &Path, file: &Path) -> Result<()> {
    let project = store::load_project(dir)?.value;
    let id = project.scenes.first().ok_or("the project has no scenes")?;
    let registry = crate::plugin::registry();
    let scene = store::load_scene(dir, id)?.value.with_catalog(std::sync::Arc::new(registry.catalog()));

    let mut compiler = Compiler::new(registry);
    compiler.set_images(Images::load(dir).all().clone());
    compiler.set_page(project.resolution, project.frame_rate);
    compiler.prepare(&scene);
    let mut frames = String::new();
    let mut generations = std::collections::BTreeSet::new();
    let mut problems = std::collections::BTreeSet::new();
    for n in 0..scene.info.length {
        let frame = compiler.compile(&scene, &project.color_models, n);
        problems.extend(frame.problems.iter().map(|p| p.to_string()));
        writeln!(frames, "{},", frame_json(&frame))?;
        generations.insert(frame.generation);
    }
    if generations.len() > 1 {
        return Err("the scene is too large to preview".into());
    }
    let geometry = compiler.geometry();
    let curves = geometry.curves().iter().flatten().map(|n| n.to_bits()).collect();
    let geometry = lists(&[&curves, &geometry.grids().to_vec()]);
    for p in problems {
        eprintln!("{p}");
    }

    let shader = compiler.shader();
    // The function itself, and then each use.
    let pictures = shader.matches("picture_at(").count() > 1;
    if pictures {
        eprintln!("Bitmaps and videos don't show in a preview. Use `render` or `movie` to see them");
    }

    let [width, height] = project.resolution;
    let [rate, per] = project.frame_rate;
    let data = format!(
        "{{\"name\": {}, \"size\": [{width}, {height}], \"rate\": {}, \"pictures\": {pictures}, \"shader\": {}, \"geometry\": {geometry}, \"frames\": [\n{}]}}",
        script_text(&scene.info.name),
        f64::from(rate) / f64::from(per),
        script_text(&shader),
        frames.trim_end().trim_end_matches(','),
    );
    let page = include_str!("preview.html").replacen("/*DATA*/null", &data, 1);
    std::fs::File::create_new(file).map_err(|e| format!("{}: {e}", file.display()))?.write_all(page.as_bytes())?;
    println!("Wrote {} ({} frames, {} shader program(s))", file.display(), scene.info.length, compiler.program_count());
    Ok(())
}

/// Text that is safe inside a `<script>` element.
fn script_text(text: &str) -> String {
    json::write(&json::Value::text(text)).trim_end().replace('<', "\\u003c")
}

/// Buffers as lists of 32-bit words, with floats stored as their bits.
fn frame_json(frame: &Frame) -> String {
    let layers = frame.layers.iter().flat_map(|l| l.words()).collect();
    let shapes = frame
        .shapes
        .iter()
        .flat_map(|s| s.words())
        .collect();
    lists(&[&layers, &frame.slots, &frame.params, &shapes])
}

fn lists(buffers: &[&Vec<u32>]) -> String {
    let words = |w: &Vec<u32>| w.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    format!("[{}]", buffers.iter().map(|b| format!("[{}]", words(b))).collect::<Vec<_>>().join(","))
}
