//! Plays the sounds of the timeline.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use studio_sound::{RATE, Track};

/// How far sound and picture can be apart before the sound jumps, in samples.
const APART: f64 = 0.05 * RATE as f64;
/// The fades at the ends of a piece that plays while scrubbing, in samples.
const FADE: f64 = 0.004 * RATE as f64;
/// The least that is heard of a frame while scrubbing.
const SCRUB: f64 = 0.06 * RATE as f64;

/// What is heard now. All places are in samples at `RATE`.
#[derive(Default)]
struct Voice {
    track: Arc<Track>,
    at: f64,
    /// Where it goes back to the start, while playing.
    end: Option<f64>,
    /// A piece that is heard once: how much is left, and how long it is.
    piece: Option<(f64, f64)>,
    /// Reused for each block.
    mixed: Vec<[f32; 2]>,
}

impl Voice {
    fn fill(&mut self, out: &mut [[f32; 2]], rate: u32) {
        out.fill([0.0; 2]);
        let step = f64::from(RATE) / f64::from(rate.max(1));
        let mut done = 0;
        while done < out.len() {
            let left = match (self.end, self.piece) {
                (Some(end), _) => {
                    if self.at >= end {
                        self.at = 0.0;
                    }
                    end - self.at
                }
                (None, Some((left, _))) if left > 0.0 => left,
                _ => return,
            };
            let count = ((left / step).ceil().max(1.0) as usize).min(out.len() - done);
            let first = self.at.floor();
            self.mixed.resize((count as f64 * step).ceil() as usize + 2, [0.0; 2]);
            self.track.mix(first as i64, &mut self.mixed);
            for (i, to) in out[done..done + count].iter_mut().enumerate() {
                let place = self.at - first + i as f64 * step;
                let (k, t) = (place as usize, place.fract() as f32);
                let [a, b] = [self.mixed[k], self.mixed[(k + 1).min(self.mixed.len() - 1)]];
                let volume = match self.piece.filter(|_| self.end.is_none()) {
                    Some((left, whole)) => {
                        let left = left - i as f64 * step;
                        (left.min(whole - left) / FADE).clamp(0.0, 1.0) as f32
                    }
                    None => 1.0,
                };
                *to = [0, 1].map(|c| (a[c] + (b[c] - a[c]) * t) * volume);
            }
            self.at += count as f64 * step;
            if let (None, Some((left, _))) = (self.end, &mut self.piece) {
                *left -= count as f64 * step;
            }
            done += count;
        }
    }
}

struct Output {
    /// Plays for as long as it is kept.
    _stream: cpal::Stream,
    lost: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Audio {
    voice: Arc<Mutex<Voice>>,
    output: Option<Output>,
    /// Why there is no sound, once that was tried.
    failed: Option<String>,
    /// Something to tell the user.
    news: Option<String>,
}

fn start<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: cpal::StreamConfig, voice: Arc<Mutex<Voice>>, lost: Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error> {
    let (channels, rate) = (usize::from(config.channels.max(1)), config.sample_rate);
    let mut block: Vec<[f32; 2]> = vec![];
    let write = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        block.resize(data.len() / channels, [0.0; 2]);
        match voice.lock() {
            Ok(mut voice) => voice.fill(&mut block, rate),
            Err(_) => block.fill([0.0; 2]),
        }
        for (to, [left, right]) in data.chunks_mut(channels).zip(&block) {
            for (i, to) in to.iter_mut().enumerate() {
                let sample = match (channels, i) {
                    (1, _) => (left + right) / 2.0,
                    (_, 0) => *left,
                    (_, 1) => *right,
                    _ => 0.0,
                };
                *to = T::from_sample(sample.clamp(-1.0, 1.0));
            }
        }
    };
    let stream = device.build_output_stream(config, write, move |_| lost.store(true, Ordering::Relaxed), None)?;
    stream.play()?;
    Ok(stream)
}

fn open(voice: &Arc<Mutex<Voice>>) -> Result<Output, String> {
    let device = cpal::default_host().default_output_device().ok_or("no speakers or headphones were found")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let (format, config, lost) = (supported.sample_format(), supported.config(), Arc::new(AtomicBool::new(false)));
    let with = |f: fn(&cpal::Device, cpal::StreamConfig, Arc<Mutex<Voice>>, Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error>| {
        f(&device, config, voice.clone(), lost.clone()).map_err(|e| e.to_string())
    };
    let stream = match format {
        SampleFormat::F32 => with(start::<f32>),
        SampleFormat::I16 => with(start::<i16>),
        SampleFormat::U16 => with(start::<u16>),
        SampleFormat::I32 => with(start::<i32>),
        SampleFormat::F64 => with(start::<f64>),
        other => Err(format!("this device wants samples as {other}")),
    }?;
    Ok(Output { _stream: stream, lost })
}

impl Audio {
    /// Changes what can be heard.
    pub fn set_track(&mut self, track: Track) {
        if let Ok(mut voice) = self.voice.lock() {
            voice.track = Arc::new(track);
        }
    }

    /// Something that went wrong, told once.
    pub fn news(&mut self) -> Option<String> {
        self.news.take()
    }

    /// Whether there is anything to hear and a device to hear it with, which is
    /// opened when it is needed first.
    fn ready(&mut self) -> bool {
        if self.voice.lock().is_ok_and(|v| v.track.is_empty()) {
            return false;
        }
        // The device was unplugged, or another one is used now.
        if self.output.as_ref().is_some_and(|o| o.lost.load(Ordering::Relaxed)) {
            self.output = None;
        }
        if self.output.is_none() && self.failed.is_none() {
            match open(&self.voice) {
                Ok(output) => self.output = Some(output),
                Err(e) => {
                    self.news = Some(format!("Sounds can't be played: {e}"));
                    self.failed = Some(e);
                }
            }
        }
        self.output.is_some()
    }

    /// Plays, or goes on playing, where the picture is. Goes back to the start at
    /// `end`. Both are in seconds.
    pub fn play(&mut self, at: f64, end: f64) {
        if !self.ready() {
            return;
        }
        let Ok(mut voice) = self.voice.lock() else { return };
        let rate = f64::from(RATE);
        let (at, end) = (at * rate, end * rate);
        // At the end, one of them can have gone round already.
        let gap = (voice.at - at).abs();
        if voice.end.is_none() || gap.min((end - gap).abs()) > APART {
            voice.at = at;
        }
        voice.end = Some(end);
        voice.piece = None;
    }

    pub fn stop(&mut self) {
        if let Ok(mut voice) = self.voice.lock()
            && voice.end.take().is_some()
        {
            // Not at once, since that would click.
            voice.piece = Some((FADE, f64::MAX));
        }
    }

    /// Plays a short piece, for a frame that lasts some seconds.
    pub fn scrub(&mut self, at: f64, frame: f64) {
        if !self.ready() {
            return;
        }
        if let Ok(mut voice) = self.voice.lock() {
            let length = (frame * f64::from(RATE)).max(SCRUB);
            (voice.at, voice.end, voice.piece) = (at * f64::from(RATE), None, Some((length, length)));
        }
    }

    /// A device was plugged in, maybe. Tries again the next time.
    pub fn retry(&mut self) {
        self.failed = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Editor, Id, Scene, Sound, commands as cmd};

    /// A track with a level that rises by 1/1000 with each 48 samples.
    fn track() -> Arc<Track> {
        let mut e = Editor::new(Scene::new("Shot", 48));
        let (t, layer) = cmd::add_layer(e.scene(), &Id::root(), "a").unwrap();
        e.apply(t).unwrap();
        e.apply(cmd::add_sound(e.scene(), &layer, Sound::new("a", "a", 0, 24)).unwrap()).unwrap();
        let audio = Arc::new(studio_sound::Audio::new((0..48_000).map(|i| [(i as f32 / 48_000.0 * 32768.0) as i16; 2]).collect()));
        Arc::new(Track::new(e.scene(), [24, 1], |_| Some(audio.clone()), |_| false))
    }

    #[test]
    fn it_goes_round_at_the_end_at_any_rate() {
        for rate in [48_000, 44_100, 96_000] {
            let mut voice = Voice { track: track(), at: 24_000.0, end: Some(36_000.0), ..Voice::default() };
            let mut out = vec![[0.0; 2]; rate as usize];
            for block in out.chunks_mut(477) {
                voice.fill(block, rate);
            }
            let at = |seconds: f32| out[(seconds * rate as f32) as usize][0];
            // Half of the way, near the end, and after going back to the start.
            for (seconds, level) in [(0.0, 0.5), (0.24, 0.74), (0.3, 0.05), (0.9, 0.65)] {
                assert!((at(seconds) - level).abs() < 0.002, "{rate}: {} at {seconds}", at(seconds));
            }
        }
    }

    #[test]
    fn scrubbing_plays_a_short_piece_without_clicks() {
        let mut voice = Voice { track: track(), at: 24_000.0, piece: Some((SCRUB, SCRUB)), ..Voice::default() };
        let mut out = vec![[0.0; 2]; 6000];
        voice.fill(&mut out, RATE);
        let end = SCRUB as usize;
        assert!(out[0][0] == 0.0 && out[end - 1][0] < 0.02 && out[end..].iter().all(|s| s[0] == 0.0));
        assert!((out[end / 2][0] - 0.53).abs() < 0.01);
        assert!(out.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 0.01));
    }
}
