use crate::RATE;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// A whole sound file in memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    /// Left and right.
    pub samples: Vec<[i16; 2]>,
    /// The loudest sample of every [`PEAK`], from 0 to 1, for drawing it.
    pub peaks: Vec<f32>,
}

/// How many samples each peak is for.
pub const PEAK: usize = 256;

/// The longest file that is read, in samples. That is an hour, and 700 MB.
const LONGEST: usize = RATE as usize * 3600;

impl Audio {
    pub fn new(samples: Vec<[i16; 2]>) -> Audio {
        let loud = |all: &[[i16; 2]]| all.iter().flatten().map(|n| f32::from(*n).abs() / 32768.0).fold(0.0, f32::max);
        Audio { peaks: samples.chunks(PEAK).map(loud).collect(), samples }
    }

    /// Reads a file. The error is for the user.
    pub fn open(path: &Path) -> Result<Audio, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let file = std::fs::File::open(path).map_err(|e| format!("\"{name}\" could not be read: {e}"))?;
        let bad = |e: Error| match e {
            Error::Unsupported(_) => format!("\"{name}\" isn't a kind of sound file that can be read. WAV, MP3, Ogg Vorbis, FLAC, AAC and AIFF can"),
            e => format!("\"{name}\" could not be read: {e}"),
        };
        let mut hint = Hint::new();
        if let Some(kind) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(kind);
        }
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let options = FormatOptions { enable_gapless: true, ..Default::default() };
        let mut format = symphonia::default::get_probe().format(&hint, stream, &options, &MetadataOptions::default()).map_err(bad)?.format;
        let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some());
        let track = track.ok_or_else(|| format!("\"{name}\" has no sound in it"))?;
        let id = track.id;
        let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(bad)?;
        let (mut all, mut rate): (Vec<[f32; 2]>, u32) = (vec![], RATE);
        // Anything that goes wrong after the start is taken as the end.
        while let Ok(packet) = format.next_packet() {
            if packet.track_id() != id {
                continue;
            }
            let decoded = match decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(Error::DecodeError(_)) => continue,
                Err(_) => break,
            };
            let spec = *decoded.spec();
            rate = spec.rate;
            let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            buffer.copy_interleaved_ref(decoded);
            let channels = spec.channels.count().max(1);
            all.extend(buffer.samples().chunks_exact(channels).map(|s| [s[0], s[usize::from(channels > 1)]]));
            if all.len() as u64 * u64::from(RATE) / u64::from(rate.max(1)) > LONGEST as u64 {
                return Err(format!("\"{name}\" is longer than an hour"));
            }
        }
        if all.is_empty() || rate == 0 {
            return Err(format!("\"{name}\" has no sound in it"));
        }
        let samples = resample(&all, rate).into_iter().map(|s| s.map(|n| (n * 32767.0).round().clamp(-32768.0, 32767.0) as i16));
        Ok(Audio::new(samples.collect()))
    }

    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(RATE)
    }
}

/// Changes samples from another rate, with a windowed sinc filter.
fn resample(all: &[[f32; 2]], rate: u32) -> Vec<[f32; 2]> {
    if rate == RATE {
        return all.to_vec();
    }
    /// Samples on each side.
    const REACH: i64 = 16;
    /// Places between two samples that have a filter of their own.
    const STEPS: u64 = 512;
    let (from, to) = (u64::from(rate), u64::from(RATE));
    // Lower rates can't hold the highest sounds, so those are taken out.
    let cut = (f64::from(RATE) / f64::from(rate)).min(1.0);
    let filter = |step: u64| {
        let weights: Vec<f64> = (1 - REACH..=REACH)
            .map(|k| {
                let x = k as f64 - step as f64 / STEPS as f64;
                let sinc = if x == 0.0 { 1.0 } else { (std::f64::consts::PI * x * cut).sin() / (std::f64::consts::PI * x * cut) };
                let window = (std::f64::consts::FRAC_PI_2 * (x / REACH as f64).clamp(-1.0, 1.0)).cos();
                sinc * window * window
            })
            .collect();
        let sum: f64 = weights.iter().sum();
        weights.into_iter().map(|w| (w / sum) as f32).collect::<Vec<f32>>()
    };
    let filters: Vec<Vec<f32>> = (0..=STEPS).map(filter).collect();
    let count = (all.len() as u64 * to).div_ceil(from);
    let at = |i: u64| {
        let place = i * from;
        let first = (place / to) as i64;
        let weights = &filters[((place % to) * STEPS / to) as usize];
        let mut out = [0.0; 2];
        for (k, w) in (1 - REACH..=REACH).zip(weights) {
            if let Some(s) = usize::try_from(first + k).ok().and_then(|i| all.get(i)) {
                out = [out[0] + s[0] * w, out[1] + s[1] * w];
            }
        }
        out
    };
    (0..count).map(at).collect()
}

/// Writes 16-bit samples. The size in the header is filled in at the end, so
/// `samples` can be any number of blocks.
pub fn write_wav(mut to: impl Write + Seek, samples: impl Iterator<Item = Vec<[i16; 2]>>) -> io::Result<()> {
    let header = |bytes: u32| {
        let mut h = Vec::with_capacity(44);
        h.extend(b"RIFF");
        h.extend((36 + bytes).to_le_bytes());
        h.extend(b"WAVEfmt ");
        h.extend(16u32.to_le_bytes());
        h.extend([1u16, 2].map(u16::to_le_bytes).concat());
        h.extend([RATE, RATE * 4].map(u32::to_le_bytes).concat());
        h.extend([4u16, 16].map(u16::to_le_bytes).concat());
        h.extend(b"data");
        h.extend(bytes.to_le_bytes());
        h
    };
    to.write_all(&header(0))?;
    let mut bytes = 0u64;
    for block in samples {
        let block: Vec<u8> = block.iter().flatten().flat_map(|n| n.to_le_bytes()).collect();
        bytes += block.len() as u64;
        to.write_all(&block)?;
    }
    let bytes = u32::try_from(bytes).ok().filter(|b| *b < u32::MAX - 36).ok_or_else(|| io::Error::other("the sound is too long for a WAV file"))?;
    to.seek(SeekFrom::Start(0))?;
    to.write_all(&header(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f32, seconds: f32) -> Vec<[f32; 2]> {
        let at = |i: u32| (i as f32 / rate as f32 * hertz * std::f32::consts::TAU).sin() * 0.5;
        (0..(rate as f32 * seconds) as u32).map(|i| [at(i), -at(i)]).collect()
    }

    #[test]
    fn a_file_survives_being_written_and_read() {
        let path = std::env::temp_dir().join(format!("studio-{}.wav", studio_model::Id::new("t")));
        let samples: Vec<[i16; 2]> = tone(RATE, 440.0, 0.5).iter().map(|s| s.map(|n| (n * 32767.0) as i16)).collect();
        write_wav(std::fs::File::create(&path).unwrap(), samples.chunks(1000).map(<[_]>::to_vec)).unwrap();
        let read = Audio::open(&path).unwrap();
        assert_eq!(read.samples.len(), samples.len());
        assert!(read.samples.iter().zip(&samples).all(|(a, b)| (a[0] - b[0]).abs() <= 1 && (a[1] - b[1]).abs() <= 1));
        assert!((read.peaks[3] - 0.5).abs() < 0.01 && read.peaks.len() == samples.len().div_ceil(PEAK));
        std::fs::write(&path, "not a sound").unwrap();
        assert!(Audio::open(&path).unwrap_err().contains(".wav\""));
        std::fs::remove_file(&path).unwrap();
        assert!(Audio::open(&path).is_err());
    }

    #[test]
    fn another_rate_keeps_the_pitch_and_the_length() {
        for rate in [44_100, 22_050, 96_000] {
            let (from, wanted) = (tone(rate, 1000.0, 0.2), tone(RATE, 1000.0, 0.2));
            let out = resample(&from, rate);
            assert!(out.len().abs_diff(wanted.len()) <= 1, "{} {}", out.len(), wanted.len());
            // The ends have silence on one side.
            for i in 100..wanted.len() - 100 {
                assert!((out[i][0] - wanted[i][0]).abs() < 0.01, "{rate}: {i} {} {}", out[i][0], wanted[i][0]);
            }
        }
    }
}
