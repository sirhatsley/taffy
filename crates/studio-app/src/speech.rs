//! Finds the mouths for a Lip-Sync node with Rhubarb, in the background.

use crate::app::Open;
use crate::controls::Target;
use crate::theme;
use eframe::egui::{self, Ui, vec2};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use studio_compiler::{Done, Job, Use};
use studio_model::{Id, Transaction, commands as cmd};
use studio_sound::rhubarb::{self, Progress, Speech};

const PAGE: &str = "https://github.com/DanielSWolf/rhubarb-lip-sync/releases";

type Heard = Result<Vec<(f32, String)>, String>;

struct Run {
    target: Target,
    /// The frame that the node was used on, where it can be found again.
    frame: i32,
    progress: Arc<Progress>,
    result: mpsc::Receiver<Heard>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.progress.stop();
    }
}

#[derive(Default)]
pub struct Listening {
    run: Option<Run>,
    /// The program, if the user picked one or it was found.
    pub program: Option<PathBuf>,
    /// Waiting for the user to say where the program is.
    asking: Option<(Target, Job, i32)>,
}

impl Listening {
    pub fn busy(&self) -> bool {
        self.run.is_some()
    }
}

impl Open {
    pub fn start_job(&mut self, target: Target, job: Job, frame: i32) {
        if let Job::Files { id, kind, folder, several, keep } = job {
            let to = crate::imports::To::Node { target, frame, id: id.into() };
            return if keep.is_empty() { self.choose_media(kind, folder, several, to) } else { self.keep_media(kind, keep, to) };
        }
        let program = self.speech.program.clone().filter(|p| p.is_file()).or_else(rhubarb::find);
        self.speech.program = program.clone();
        let Some(program) = program else {
            self.speech.asking = Some((target, job, frame));
            return;
        };
        if self.speech.busy() {
            return self.say("Already listening to a sound");
        }
        let Job::Mouths { layer, words, english, extra } = job else { return };
        let scene = self.editor.scene();
        let Some(sounds) = scene.layers.get(&layer).map(|l| &l.sounds).filter(|s| !s.is_empty()) else { return self.say("Pick a layer with sounds first") };
        if sounds.iter().any(|s| self.sounds.get(&s.file).is_none()) {
            return self.say("The sound can't be read, or is still being read");
        }
        let rate = self.project.frame_rate;
        let track = studio_sound::Track::new(scene, rate, |file| self.sounds.get(file), |id: &Id| *id != layer);
        // Up to a little after the last sound, so that the mouth closes.
        let end = sounds.iter().map(|s| s.end()).max().unwrap_or(0).max(0);
        let samples = (studio_sound::sample_at(end.into(), rate) + i64::from(studio_sound::RATE) / 2) as usize;
        let speech = Speech { words, english, extra };
        let progress = Arc::new(Progress::default());
        let (send, result) = mpsc::channel();
        let shared = progress.clone();
        std::thread::spawn(move || {
            let dir = std::env::temp_dir().join(format!("animation-studio-{}", Id::new("speech")));
            let heard = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|()| {
                let wav = dir.join("speech.wav");
                let file = std::fs::File::create(&wav).map_err(|e| e.to_string())?;
                const PART: usize = 1 << 16;
                let parts = (0..samples.div_ceil(PART)).map(|i| track.mix_16((i * PART) as i64, PART.min(samples - i * PART)));
                studio_sound::write_wav(std::io::BufWriter::new(file), parts).map_err(|e| format!("The sound could not be written to a file: {e}"))?;
                rhubarb::listen(&program, &wav, &speech, &shared)
            });
            let _ = std::fs::remove_dir_all(&dir);
            let _ = send.send(heard);
        });
        self.speech.run = Some(Run { target, frame, progress, result });
    }

    /// Takes in the result, and shows how far it is.
    pub fn speech_window(&mut self, ui: &Ui) {
        self.ask_for_rhubarb(ui);
        let Some(run) = &self.speech.run else { return };
        match run.result.try_recv() {
            Ok(heard) => {
                let run = self.speech.run.take().expect("it is there");
                match heard {
                    Ok(mouths) => self.finish_job(&run.target, run.frame, mouths),
                    Err(e) => self.say(e),
                }
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.speech.run = None;
                return self.say("Listening to the sound stopped unexpectedly");
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        ui.request_repaint_after(std::time::Duration::from_millis(60));
        let part = run.progress.part();
        let mut cancel = false;
        egui::Window::new("Listening").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ui.ctx(), |ui| {
            ui.set_width(280.0);
            ui.label("Rhubarb is working out the mouths...");
            ui.add_space(4.0);
            ui.add(egui::ProgressBar::new(part).show_percentage());
            ui.add_space(4.0);
            cancel = ui.button("Cancel").clicked();
        });
        if cancel {
            self.speech.run = None;
        }
    }

    pub fn finish_job(&mut self, target: &Target, frame: i32, mouths: Vec<(f32, String)>) {
        let scene = self.editor.scene().clone();
        let Some(effect) = target.effect(&scene, frame) else { return self.say("The Lip-Sync node is gone") };
        let [num, den] = self.project.frame_rate.map(|n| n.max(1) as f32);
        let count = mouths.len();
        let with = Use { colors: &self.project.color_models, ..Use::new(&scene) };
        let changes = self.compiler.done(&with, &effect, &Done::Mouths { mouths, rate: num / den });
        let change = cmd::change_node(&scene, effect.id, &changes.change, effect.frame);
        // The first time, the drawing gets as long as the speech is.
        let block = target.layer.as_ref().filter(|_| effect.node.timings().is_empty()).and_then(|l| scene.active_block(l, frame));
        let change = change.map(|t| {
            let longer = block.and_then(|b| {
                let s = scene.with(&t);
                let last = s.nodes[effect.id].timings().iter().filter_map(studio_model::timing).map(|t| t.0).max()?;
                let length = last.min(s.info.length - 1) + 1 - b.block.start;
                (length > b.block.visible_length).then(|| cmd::resize_block(&s, b.block_id, length).ok())?
            });
            Transaction { edits: t.edits.iter().cloned().chain(longer.into_iter().flat_map(|l| l.edits)).collect(), ..t }
        });
        let change = change.map(|t| Transaction { label: changes.label.unwrap_or("Lip-sync").into(), ..t });
        if self.apply(change) {
            self.changed();
            let undrawn = scene.wires.values().any(|w| w.from == *effect.id && w.socket == studio_model::TIMING);
            let next = if undrawn { "Go to a frame with a mouth and draw it" } else { "Connect Timing to a Stroke node to use them" };
            self.say(format!("Found {count} mouths. {next}"));
        }
    }

    /// Explains what is missing, since the program doesn't come with this one.
    fn ask_for_rhubarb(&mut self, ui: &Ui) {
        if self.speech.asking.is_none() {
            return;
        }
        let answer = theme::modal(egui::Id::unique("rhubarb")).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.heading("Rhubarb Lip Sync is needed");
            ui.add_space(6.0);
            ui.label("Lip-Sync uses this free program to hear what is said. Download it, unpack it anywhere, and show where it is.");
            ui.hyperlink_to("Get Rhubarb Lip Sync", PAGE);
            ui.add_space(10.0);
            ui.horizontal(|ui| (theme::main_button(ui, "Find Rhubarb...").clicked().then_some(0)).or(ui.button("Cancel").clicked().then_some(1))).inner
        });
        match answer.inner {
            Some(0) => {
                let name = if cfg!(windows) { "rhubarb.exe" } else { "rhubarb" };
                let Some(file) = rfd::FileDialog::new().set_title(format!("Where is {name}?")).pick_file() else { return };
                if !rhubarb::is_program(&file) {
                    return self.say(format!("That isn't Rhubarb. Pick the file called {name}"));
                }
                self.speech.program = Some(file);
                if let Some((target, job, frame)) = self.speech.asking.take() {
                    self.start_job(target, job, frame);
                }
            }
            Some(_) => self.speech.asking = None,
            None if answer.should_close() => self.speech.asking = None,
            None => {}
        }
    }
}
