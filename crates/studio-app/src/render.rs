//! The window for rendering to files, and rendering in the background.

use crate::app::Open;
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;
use studio_export::{Done, Format, Job, count, export, find_ffmpeg};
use studio_model::Scene;
use studio_render::Renderer;
use studio_sound::Audio;

/// Names of sizes, and qualities with their samples per pixel.
const SIZES: [(&str, f32); 4] = [("Half", 0.5), ("Full", 1.0), ("Double", 2.0), ("A quarter", 0.25)];
const QUALITIES: [(&str, u32); 3] = [("Draft", 8), ("Good", 64), ("Best", 256)];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Mp4,
    Avi,
    Pictures,
}

struct Running {
    done: Arc<AtomicUsize>,
    total: usize,
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Done, String>>,
    to: PathBuf,
    started: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct Render {
    pub show: bool,
    kind: Kind,
    transparent: bool,
    every_scene: bool,
    /// The first and last frame, counted from 1, if not all of them.
    some: Option<[i32; 2]>,
    size: usize,
    quality: usize,
    /// Where ffmpeg is, once that was looked for.
    ffmpeg: Option<Option<PathBuf>>,
    running: Option<Running>,
    /// How the last one ended, and whether it went well.
    ended: Option<(String, bool)>,
}

impl Default for Render {
    fn default() -> Render {
        Render { show: false, kind: Kind::Mp4, transparent: false, every_scene: false, some: None, size: 1, quality: 1, ffmpeg: None, running: None, ended: None }
    }
}

/// A name that any system can use for a file.
fn plain(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    if name.trim().is_empty() { "scene".into() } else { name.trim().into() }
}

/// Reads the sounds that scenes need and that weren't read before.
fn read_sounds(job: &mut Job, dir: &Path) {
    let files = job.scenes.iter().flat_map(|s| s.layers.values()).flat_map(|l| &l.sounds).map(|s| s.file.clone());
    for file in files.collect::<std::collections::BTreeSet<_>>() {
        if !job.sounds.contains_key(&file)
            && let Ok(audio) = studio_model::files::resolve(dir, &file).and_then(|path| Audio::open(&path))
        {
            job.sounds.insert(file, Arc::new(audio));
        }
    }
}

impl Render {
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    #[cfg(test)]
    pub fn set_for_test(&mut self) {
        (self.kind, self.every_scene, self.size, self.quality) = (Kind::Avi, true, 1, 0);
    }
    #[cfg(test)]
    pub fn said(&self) -> &str {
        self.ended.as_ref().map_or("", |e| &e.0)
    }

    fn start(&mut self, mut job: Job, dir: PathBuf, ctx: &egui::Context) {
        let (send, result) = mpsc::channel();
        let (done, cancel) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (told, stop, ctx) = (done.clone(), cancel.clone(), ctx.clone());
        let (total, to) = (count(&job), job.to.clone());
        let work = move || {
            read_sounds(&mut job, &dir);
            // Its own, so that the window goes on drawing meanwhile.
            let made = Renderer::new().map_err(|e| e.to_string()).and_then(|mut renderer| {
                export(&job, &mut renderer, |n| {
                    told.store(n, Ordering::Relaxed);
                    ctx.request_repaint();
                    !stop.load(Ordering::Relaxed)
                })
            });
            let _ = send.send(made);
            ctx.request_repaint();
        };
        // Shader compilers can need more than the usual stack.
        match std::thread::Builder::new().name("render".into()).stack_size(16 << 20).spawn(work) {
            Ok(_) => (self.running, self.ended) = (Some(Running { done, total, cancel, result, to, started: Instant::now() }), None),
            Err(e) => self.ended = Some((format!("Rendering could not be started: {e}"), false)),
        }
    }

    /// Notices when it has ended.
    fn collect(&mut self) {
        let Some(running) = &self.running else { return };
        let ended = match running.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => ("Rendering stopped because of an error in the program".into(), false),
            Ok(Err(e)) => (e, false),
            Ok(Ok(done)) if done.cancelled => ("Rendering was cancelled".into(), false),
            Ok(Ok(done)) => {
                let time = running.started.elapsed().as_secs_f32();
                let mut text = format!("Rendered {} frames in {time:.0} seconds to\n{}", running.total, running.to.display());
                if !done.problems.is_empty() {
                    text += &format!("\n\nSome things could not be drawn:\n{}", done.problems.join("\n"));
                }
                (text, done.problems.is_empty())
            }
        };
        (self.running, self.ended, self.show) = (None, Some(ended), true);
    }
}

impl Open {
    pub fn render_window(&mut self, ui: &Ui) {
        self.render.collect();
        if !self.render.show {
            return;
        }
        if self.render.ffmpeg.is_none() {
            let found = find_ffmpeg();
            if found.is_none() && self.render.kind == Kind::Mp4 {
                self.render.kind = Kind::Avi;
            }
            self.render.ffmpeg = Some(found);
        }
        let (mut show, mut wanted) = (true, false);
        let (scenes, scene) = (self.project.scenes.len(), self.editor.scene().clone());
        let resolution = self.project.resolution;
        let render = &mut self.render;
        egui::Window::new("Render").order(egui::Order::Foreground).open(&mut show).collapsible(false).resizable(false).default_width(340.0).pivot(egui::Align2::CENTER_CENTER).default_pos(ui.ctx().content_rect().center()).show(ui.ctx(), |ui| {
            if let Some(running) = &render.running {
                let done = running.done.load(Ordering::Relaxed);
                ui.label(format!("Rendering frame {} of {}", (done + 1).min(running.total), running.total));
                ui.add(egui::ProgressBar::new(done as f32 / running.total.max(1) as f32).show_percentage());
                let passed = running.started.elapsed().as_secs_f32();
                if done > 2 {
                    let left = passed / done as f32 * (running.total - done) as f32;
                    ui.weak(format!("About {} left", if left < 90.0 { format!("{left:.0} seconds") } else { format!("{:.0} minutes", left / 60.0) }));
                }
                ui.add_space(6.0);
                if ui.button("Cancel").clicked() {
                    running.cancel.store(true, Ordering::Relaxed);
                }
                ui.weak("You can close this window and go on working.");
                return;
            }
            egui::Grid::new("render").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                ui.label("What");
                ui.vertical(|ui| {
                    ui.radio_value(&mut render.every_scene, false, format!("This scene, \"{}\"", scene.info.name));
                    ui.add_enabled_ui(scenes > 1, |ui| ui.radio_value(&mut render.every_scene, true, format!("All {scenes} scenes, one after the other")));
                });
                ui.end_row();
                if scenes < 2 {
                    render.every_scene = false;
                }
                if !render.every_scene {
                    let length = scene.info.length;
                    ui.label("Frames");
                    ui.horizontal(|ui| {
                        let mut some = render.some.is_some();
                        if ui.checkbox(&mut some, "Only").changed() {
                            render.some = some.then_some([1, length]);
                        }
                        let [first, last] = render.some.get_or_insert([1, length]);
                        ui.add_enabled_ui(some, |ui| {
                            ui.add(egui::DragValue::new(first).range(1..=length));
                            ui.label("to");
                            ui.add(egui::DragValue::new(last).range(*first..=length));
                        });
                        if !some {
                            render.some = None;
                        }
                    });
                    ui.end_row();
                }
                ui.label("As");
                ui.vertical(|ui| {
                    let found = render.ffmpeg.as_ref().is_some_and(Option::is_some);
                    ui.add_enabled_ui(found, |ui| {
                        let hint = "ffmpeg wasn't found. Install it, or put ffmpeg beside this program, and open this window again";
                        ui.radio_value(&mut render.kind, Kind::Mp4, "MP4 video").on_hover_text("H.264, for sharing").on_disabled_hover_text(hint);
                    });
                    ui.radio_value(&mut render.kind, Kind::Avi, "AVI video").on_hover_text("Motion JPEG. Large files, which almost any video program can open");
                    ui.radio_value(&mut render.kind, Kind::Pictures, "PNG pictures").on_hover_text("One numbered file for each frame, and a WAV file with the sound");
                    ui.add_enabled(render.kind == Kind::Pictures, egui::Checkbox::new(&mut render.transparent, "Transparent background"));
                });
                ui.end_row();
                ui.label("Size");
                let size = |i: usize| {
                    let part = resolution.map(|n| (n as f32 * SIZES[i].1).round() as u32);
                    format!("{}, {} x {}", SIZES[i].0, part[0], part[1])
                };
                egui::ComboBox::from_id_salt("size").selected_text(size(render.size)).show_ui(ui, |ui| {
                    for i in [3, 0, 1, 2] {
                        ui.selectable_value(&mut render.size, i, size(i));
                    }
                });
                ui.end_row();
                ui.label("Quality");
                egui::ComboBox::from_id_salt("quality").selected_text(QUALITIES[render.quality].0).show_ui(ui, |ui| {
                    for (i, (name, samples)) in QUALITIES.iter().enumerate() {
                        ui.selectable_value(&mut render.quality, i, *name).on_hover_text(format!("{samples} samples for each pixel"));
                    }
                });
                ui.end_row();
            });
            ui.add_space(8.0);
            wanted = crate::theme::main_button(ui, "Render...").clicked();
            if let Some((text, good)) = &render.ended {
                ui.separator();
                let color = if *good { ui.visuals().text_color() } else { ui.visuals().warn_fg_color };
                ui.colored_label(color, text);
            }
        });
        if !show {
            self.render.show = false;
            // Someone may install ffmpeg meanwhile.
            self.render.ffmpeg = None;
        }
        if wanted {
            self.choose_and_render(ui.ctx());
        }
    }

    fn choose_and_render(&mut self, ctx: &egui::Context) {
        let name = plain(if self.render.every_scene { &self.project.name } else { &self.editor.scene().info.name });
        let to = match self.render.kind {
            Kind::Pictures => rfd::FileDialog::new().set_title("Choose a folder for the pictures").pick_folder(),
            kind => {
                let (what, end) = if kind == Kind::Mp4 { ("MP4 video", "mp4") } else { ("AVI video", "avi") };
                let file = rfd::FileDialog::new().set_title("Render to").set_file_name(format!("{name}.{end}")).add_filter(what, &[end]).save_file();
                file.map(|f| if f.extension().is_none() { f.with_extension(end) } else { f })
            }
        };
        if let Some(to) = to {
            self.render_to(to, name, ctx);
        }
    }

    /// Starts rendering with what is chosen in the window.
    pub fn render_to(&mut self, to: PathBuf, name: String, ctx: &egui::Context) {
        let scenes: Result<Vec<Scene>, String> = if self.render.every_scene { self.every_scene() } else { Ok(vec![self.editor.scene().clone()]) };
        let scenes = match scenes {
            Ok(scenes) => scenes,
            Err(e) => return self.render.ended = Some((e, false)),
        };
        let job = Job {
            registry: self.compiler.registry().clone(),
            scenes,
            frames: self.render.some.filter(|_| !self.render.every_scene).map(|[first, last]| first - 1..last),
            resolution: self.project.resolution,
            frame_rate: self.project.frame_rate,
            color_models: self.project.color_models.clone(),
            images: self.images.all().clone(),
            media: Some(Arc::new(studio_media::Library::waiting(&self.dir))),
            sounds: self.sounds.all(),
            scale: SIZES[self.render.size].1,
            samples: QUALITIES[self.render.quality].1,
            format: match self.render.kind {
                Kind::Mp4 => Format::Mp4,
                Kind::Avi => Format::Avi,
                Kind::Pictures => Format::Pictures { transparent: self.render.transparent },
            },
            to,
            name,
            ffmpeg: self.render.ffmpeg.clone().flatten(),
        };
        let dir = self.dir.clone();
        self.render.start(job, dir, ctx);
    }
}
