//! Writes every scene as one video, or as pictures.

use crate::Result;
use std::path::Path;
use std::sync::Arc;
use studio_compiler::Images;
use studio_export::{Format, Job, count, export, find_ffmpeg};
use studio_media::Library;
use studio_model::{files, store};
use studio_render::Renderer;
use studio_sound::Audio;

pub fn write(dir: &Path, to: &Path) -> Result<()> {
    let project = store::load_project(dir)?.value;
    let format = match to.extension().and_then(|e| e.to_str()) {
        Some("mp4") => Format::Mp4,
        Some("avi") => Format::Avi,
        None if to.is_dir() => Format::Pictures { transparent: false },
        _ => return Err("the last one must be an .mp4 file, an .avi file or a folder that exists".into()),
    };
    if to.is_file() {
        return Err(format!("{} already exists", to.display()).into());
    }
    let scenes = project.scenes.iter().map(|id| Ok(store::load_scene(dir, id)?.value)).collect::<Result<Vec<_>>>()?;
    let mut sounds = std::collections::BTreeMap::new();
    for sound in scenes.iter().flat_map(|s| s.layers.values()).flat_map(|l| &l.sounds) {
        match files::resolve(dir, &sound.file).and_then(|path| Audio::open(&path)) {
            Ok(audio) => drop(sounds.insert(sound.file.clone(), Arc::new(audio))),
            Err(e) => eprintln!("{e}"),
        }
    }
    let name = project.name.replace(|c: char| !c.is_alphanumeric() && !" -_".contains(c), "_");
    let job = Job {
        registry: crate::plugin::registry(),
        scenes,
        frames: None,
        resolution: project.resolution,
        frame_rate: project.frame_rate,
        color_models: project.color_models,
        images: Images::load(dir).all().clone(),
        media: Some(Arc::new(Library::waiting(dir))),
        sounds,
        scale: 1.0,
        samples: 64,
        format,
        to: to.into(),
        name,
        ffmpeg: find_ffmpeg(),
    };
    let done = export(&job, &mut Renderer::new()?, |_| true)?;
    done.problems.iter().for_each(|p| eprintln!("{p}"));
    println!("Wrote {} frames to {}", count(&job), to.display());
    Ok(())
}
