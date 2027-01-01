//! Writes scenes as numbered pictures or as one video, with their sounds.
//!
//! Finished pictures never have sketches, the onion skin or anything else that
//! is only for editing, because this has a compiler of its own.

mod avi;
mod mp4;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use studio_compiler::{Compiler, Frame, Image as Model, Media, Registry};
use studio_model::{ColorModel, Id, Scene};
use studio_render::{Image, Renderer, View};
use studio_sound::{Audio, Track, sample_at, write_wav};

pub use studio_media::find_ffmpeg;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Numbered PNG files in a folder, and a WAV file if there is sound.
    Pictures { transparent: bool },
    /// Motion JPEG, which needs no other program.
    Avi,
    /// H.264, made by ffmpeg.
    Mp4,
}

/// What to write.
pub struct Job {
    /// The node types, with those of plugins.
    pub registry: Registry,
    /// One after the other.
    pub scenes: Vec<Scene>,
    /// Which frames, if there is one scene. Otherwise all of them.
    pub frames: Option<Range<i32>>,
    pub resolution: [u32; 2],
    pub frame_rate: [u32; 2],
    pub color_models: BTreeMap<Id, ColorModel>,
    pub images: BTreeMap<Id, Arc<Model>>,
    /// Where pictures and videos come from. `studio_media::Library::waiting` has
    /// them all.
    pub media: Option<Arc<dyn Media>>,
    /// The sound files of the scenes. The ones that are missing are left out.
    pub sounds: BTreeMap<String, Arc<Audio>>,
    /// The size of the pictures, as a part of the resolution.
    pub scale: f32,
    /// Samples per pixel.
    pub samples: u32,
    pub format: Format,
    /// The file, or the folder for pictures.
    pub to: PathBuf,
    /// What pictures are called, before their number.
    pub name: String,
    /// Where ffmpeg is, for `Format::Mp4`.
    pub ffmpeg: Option<PathBuf>,
}

/// How it ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub cancelled: bool,
    /// What couldn't be drawn. The rest was.
    pub problems: Vec<String>,
}

/// Something that takes one frame after the other.
trait Writer {
    fn picture(&mut self, image: &Image, sound: &[[i16; 2]]) -> Result<(), String>;
    /// The same picture as the last one.
    fn again(&mut self, sound: &[[i16; 2]]) -> Result<(), String>;
    fn finish(self: Box<Self>) -> Result<(), String>;
}

struct Pictures {
    dir: PathBuf,
    name: String,
    transparent: bool,
    next: u32,
    sound: Option<Vec<[i16; 2]>>,
}

fn problem(path: &Path) -> impl Fn(&dyn std::fmt::Display) -> String {
    move |e| format!("\"{}\" could not be written: {e}", path.display())
}

impl Pictures {
    fn path(&self, number: u32) -> PathBuf {
        self.dir.join(format!("{}-{number:04}.png", self.name))
    }
    fn hear(&mut self, sound: &[[i16; 2]]) {
        if let Some(all) = &mut self.sound {
            all.extend(sound);
        }
    }
}

impl Writer for Pictures {
    fn picture(&mut self, image: &Image, sound: &[[i16; 2]]) -> Result<(), String> {
        let path = self.path(self.next);
        let file = File::create_new(&path).map_err(|e| problem(&path)(&e))?;
        let file = BufWriter::new(file);
        let written = if self.transparent { image.write_transparent_png(file) } else { image.write_png(file) };
        written.map_err(|e| problem(&path)(&e))?;
        self.next += 1;
        self.hear(sound);
        Ok(())
    }
    fn again(&mut self, sound: &[[i16; 2]]) -> Result<(), String> {
        let (from, to) = (self.path(self.next - 1), self.path(self.next));
        std::fs::copy(from, &to).map_err(|e| problem(&to)(&e))?;
        self.next += 1;
        self.hear(sound);
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<(), String> {
        let Some(sound) = &self.sound else { return Ok(()) };
        let path = self.dir.join(format!("{}.wav", self.name));
        let file = File::create_new(&path).map_err(|e| problem(&path)(&e))?;
        write_wav(BufWriter::new(file), sound.chunks(1 << 16).map(<[_]>::to_vec)).map_err(|e| problem(&path)(&e))
    }
}

/// The scenes and frames to write.
fn frames(job: &Job) -> Vec<(usize, i32)> {
    let all = job.scenes.iter().enumerate().flat_map(|(i, scene)| {
        let whole = 0..scene.info.length;
        let some = job.frames.clone().filter(|_| job.scenes.len() == 1).unwrap_or(whole.clone());
        (some.start.max(0)..some.end.min(whole.end)).map(move |f| (i, f))
    });
    all.collect()
}

/// How many frames a job has.
pub fn count(job: &Job) -> usize {
    frames(job).len()
}

/// Writes everything. `progress` is told how many frames are done, and returns
/// whether to go on. A video that isn't finished is deleted, and pictures stay.
pub fn export(job: &Job, renderer: &mut Renderer, mut progress: impl FnMut(usize) -> bool) -> Result<Done, String> {
    let all = frames(job);
    if all.is_empty() {
        return Err("There are no frames to render".into());
    }
    let part = |i: usize| (job.resolution[i] as f32 * job.scale).round().max(1.0) as u32;
    // Videos need even sizes.
    let even = |n: u32| if matches!(job.format, Format::Pictures { .. }) { n } else { n.next_multiple_of(2) };
    let size = [0, 1].map(|i| even(part(i)));
    let find = |file: &str| job.sounds.get(file).cloned();
    let tracks: Vec<Track> = job.scenes.iter().map(|s| Track::new(s, job.frame_rate, find, |_| false)).collect();
    let sound = tracks.iter().any(|t| !t.is_empty());

    // A video gets its name when it is complete.
    let unfinished = job.to.with_extension("unfinished");
    let mut writer: Box<dyn Writer> = match job.format {
        Format::Pictures { transparent } => {
            let pictures = Pictures { dir: job.to.clone(), name: job.name.clone(), transparent, next: 1, sound: sound.then(Vec::new) };
            let taken = |n: usize| pictures.path(n as u32).exists();
            if (1..=all.len()).any(taken) || sound && job.to.join(format!("{}.wav", job.name)).exists() {
                return Err(format!("There already are pictures called \"{}\" in this folder. Choose another folder or name", job.name));
            }
            Box::new(pictures)
        }
        Format::Avi => Box::new(avi::Avi::new(&unfinished, size, job.frame_rate, sound)?),
        Format::Mp4 => {
            let ffmpeg = job.ffmpeg.as_ref().ok_or("MP4 files need ffmpeg, which wasn't found")?;
            Box::new(mp4::Mp4::new(ffmpeg, &unfinished, size, job.frame_rate, sound)?)
        }
    };

    // Scenes can have nodes of a version that is gone.
    let catalog = Arc::new(job.registry.catalog());
    let scenes: Vec<Scene> = job.scenes.iter().map(|s| s.clone().with_catalog(catalog.clone())).collect();
    let mut run = || -> Result<Done, String> {
        let mut compiler = Compiler::new(job.registry.clone());
        compiler.set_images(job.images.clone());
        compiler.set_page(job.resolution, job.frame_rate);
        if let Some(media) = &job.media {
            compiler.set_media(media.clone());
        }
        let view = View::whole(job.resolution, size);
        let mut problems: Vec<String> = vec![];
        let mut last = None;
        let mut at = 0i64;
        for (done, (i, frame)) in all.iter().enumerate() {
            if !progress(done) {
                return Ok(Done { cancelled: true, problems });
            }
            let scene = &scenes[*i];
            if last.as_ref().is_none_or(|(before, _)| before != i) {
                compiler.prepare(scene);
            }
            // Each frame has the samples up to the next one in the whole video,
            // so sound and picture stay together over several scenes.
            let next = sample_at(done as i64 + 1, job.frame_rate);
            let heard = tracks[*i].mix_16(sample_at((*frame).into(), job.frame_rate), (next - at) as usize);
            at = next;
            let compiled = compiler.compile(scene, &job.color_models, *frame);
            for p in &compiled.problems {
                let text = p.to_string();
                if !problems.contains(&text) {
                    problems.push(text);
                }
            }
            // A picture that is held only has to be drawn once.
            if last.as_ref().is_some_and(|(before, picture): &(usize, Frame)| before == i && picture.is_same_picture(&compiled)) {
                writer.again(&heard)?;
                continue;
            }
            let image = renderer.render(&compiler, &compiled, &view, job.samples).map_err(|e| e.to_string())?;
            writer.picture(&image, &heard)?;
            last = Some((*i, compiled));
        }
        Ok(Done { cancelled: false, problems })
    };
    let result = run().and_then(|done| if done.cancelled { Ok(done) } else { writer.finish().map(|()| done) });
    if !matches!(job.format, Format::Pictures { .. }) {
        if result.as_ref().is_ok_and(|d| !d.cancelled) {
            std::fs::rename(&unfinished, &job.to).map_err(|e| problem(&job.to)(&e))?;
        } else {
            let _ = std::fs::remove_file(&unfinished);
        }
    }
    result
}
