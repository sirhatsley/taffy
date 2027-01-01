//! Draws one frame to an image file.

use crate::Result;
use std::path::Path;
use std::sync::Arc;
use studio_compiler::{Compiler, Images};
use studio_media::Library;
use studio_model::store;
use studio_render::{Renderer, View};

const SAMPLES: u32 = 64;

/// Frames count from 1 here, as they do in the preview.
pub fn write(dir: &Path, frame: &str, file: &Path) -> Result<()> {
    let project = store::load_project(dir)?.value;
    let id = project.scenes.first().ok_or("the project has no scenes")?;
    let registry = crate::plugin::registry();
    let scene = store::load_scene(dir, id)?.value.with_catalog(Arc::new(registry.catalog()));
    let length = scene.info.length;
    let number = frame.parse().ok().filter(|n| (1..=length).contains(n));
    let number: i32 = number.ok_or_else(|| format!("the frame must be a number from 1 to {length}"))?;

    let mut compiler = Compiler::new(registry);
    compiler.set_images(Images::load(dir).all().clone());
    compiler.set_page(project.resolution, project.frame_rate);
    compiler.set_media(Arc::new(Library::waiting(dir)));
    let compiled = compiler.compile(&scene, &project.color_models, number - 1);
    for p in &compiled.problems {
        eprintln!("{p}");
    }
    let mut renderer = Renderer::new()?;
    let view = View::whole(project.resolution, project.resolution);
    let image = renderer.render(&compiler, &compiled, &view, SAMPLES)?;
    let out = std::fs::File::create_new(file).map_err(|e| format!("{}: {e}", file.display()))?;
    image.write_png(std::io::BufWriter::new(out))?;
    let [width, height] = image.size;
    println!("Wrote {} ({width} x {height}) using {}", file.display(), renderer.gpu());
    Ok(())
}
