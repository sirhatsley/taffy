use crate::{Audio, RATE};
use std::sync::Arc;
use studio_model::{Id, Scene};

/// The sample that a frame starts on. `rate` is the project's frames per second
/// as a fraction, so this never drifts.
pub fn sample_at(frame: i64, rate: [u32; 2]) -> i64 {
    let [num, den] = rate.map(|n| i128::from(n.max(1)));
    (i128::from(frame) * i128::from(RATE) * den).div_euclid(num) as i64
}

/// The frame that shows at a sample.
pub fn frame_at(sample: i64, rate: [u32; 2]) -> i64 {
    let [num, den] = rate.map(|n| i128::from(n.max(1)));
    // The last frame that has started. Its start was rounded down.
    ((i128::from(sample) + 1) * num - 1).div_euclid(i128::from(RATE) * den) as i64
}

/// How many frames a sound needs.
pub fn length_in_frames(audio: &Audio, rate: [u32; 2]) -> i32 {
    let last = audio.samples.len().max(1) as i64 - 1;
    i32::try_from(frame_at(last, rate) + 1).unwrap_or(i32::MAX)
}

/// Steps from silence at each end of a piece of sound, which would click.
const FADE: i64 = 96;

struct Piece {
    audio: Arc<Audio>,
    start: i64,
    end: i64,
    /// Where in the file it starts.
    from: i64,
    volume: f32,
}

/// Every sound of a scene, ready to be mixed.
#[derive(Default)]
pub struct Track {
    pieces: Vec<Piece>,
}

impl Track {
    /// `find` returns a file that has been read. Layers for which `muted` is true
    /// are left out.
    pub fn new(scene: &Scene, rate: [u32; 2], find: impl Fn(&str) -> Option<Arc<Audio>>, muted: impl Fn(&Id) -> bool) -> Track {
        let sounds = scene.layers.iter().filter(|(id, _)| !muted(id)).flat_map(|(_, l)| &l.sounds);
        let pieces = sounds.filter_map(|s| {
            let at = |frame: i32| sample_at(frame.into(), rate);
            Some(Piece { audio: find(&s.file)?, start: at(s.start), end: at(s.end()), from: at(s.from), volume: s.volume })
        });
        Track { pieces: pieces.collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Mixes samples, starting at one of the scene.
    pub fn mix(&self, from: i64, out: &mut [[f32; 2]]) {
        out.fill([0.0; 2]);
        let end = from + out.len() as i64;
        for piece in &self.pieces {
            let last = piece.end.min(piece.start + piece.audio.samples.len() as i64 - piece.from);
            for at in piece.start.max(from)..last.min(end) {
                let Some(sample) = usize::try_from(at - piece.start + piece.from).ok().and_then(|i| piece.audio.samples.get(i)) else { continue };
                let edge = (at - piece.start + 1).min(last - at).min(FADE) as f32 / FADE as f32;
                let volume = piece.volume * edge / 32768.0;
                let to = &mut out[(at - from) as usize];
                *to = [to[0] + f32::from(sample[0]) * volume, to[1] + f32::from(sample[1]) * volume];
            }
        }
    }

    /// The same as 16-bit samples. What is too loud is cut off.
    pub fn mix_16(&self, from: i64, count: usize) -> Vec<[i16; 2]> {
        let mut out = vec![[0.0; 2]; count];
        self.mix(from, &mut out);
        out.into_iter().map(|s| s.map(|n| (n * 32767.0).round().clamp(-32768.0, 32767.0) as i16)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Editor, Sound, commands as cmd};

    #[test]
    fn frames_and_samples_agree_at_any_rate() {
        for rate in [[24, 1], [24000, 1001], [25, 1], [30000, 1001], [60, 1]] {
            assert_eq!(sample_at(0, rate), 0);
            for frame in (0..200_000).step_by(37).chain([-5]) {
                let start = sample_at(frame, rate);
                assert_eq!([start - 1, start, sample_at(frame + 1, rate) - 1].map(|s| frame_at(s, rate)), [frame - 1, frame, frame], "{rate:?} {frame}");
            }
        }
        assert_eq!(sample_at(24_000, [24000, 1001]), 48_000 * 1001);
        let audio = |n| Audio::new(vec![[0; 2]; n]);
        assert_eq!([1, 2000, 2001].map(|n| length_in_frames(&audio(n), [24, 1])), [1, 1, 2]);
    }

    #[test]
    fn sounds_are_trimmed_mixed_and_muted() {
        let mut e = Editor::new(Scene::new("Shot", 48));
        let mut layers = vec![];
        for name in ["a", "b"] {
            let (t, id) = cmd::add_layer(e.scene(), &Id::root(), name).unwrap();
            e.apply(t).unwrap();
            layers.push(id);
        }
        // Each sample says where in the file it is.
        let audio = Arc::new(Audio::new((0..20_000).map(|i| [i as i16, 100]).collect()));
        let a = Sound { from: 1, ..Sound::new("a", "a.wav", 2, 3) };
        let b = Sound { volume: 0.5, ..Sound::new("b", "b.wav", 3, 100) };
        let missing = Sound::new("c", "c.wav", 40, 5);
        for (sound, layer) in [(a, &layers[0]), (b, &layers[1]), (missing, &layers[0])] {
            e.apply(cmd::add_sound(e.scene(), layer, sound).unwrap()).unwrap();
        }
        let find = |file: &str| (file != "c.wav").then(|| audio.clone());
        let at = |track: &Track, sample: i64| {
            let mut out = [[0.0; 2]; 1];
            track.mix(sample, &mut out);
            (out[0][0] * 32768.0).round()
        };
        // At 24 frames per second, a frame has 2000 samples.
        let track = Track::new(e.scene(), [24, 1], find, |_| false);
        assert_eq!([3999, 5000, 7000, 9999, 10_500].map(|s| at(&track, s)), [0.0, 3000.0, 5500.0, 2083.0, 2250.0]);
        let muted = Track::new(e.scene(), [24, 1], find, |id| *id == layers[1]);
        assert_eq!([5000, 7000, 10_500].map(|s| at(&muted, s)), [3000.0, 5000.0, 0.0]);
        assert_eq!(track.mix_16(6500, 2)[0][1], 150);
        // Mixing in blocks makes no difference.
        let whole = track.mix_16(3000, 9000);
        let blocks: Vec<[i16; 2]> = (0..9).flat_map(|i| track.mix_16(3000 + i * 1000, 1000)).collect();
        assert_eq!(whole, blocks);
    }
}
