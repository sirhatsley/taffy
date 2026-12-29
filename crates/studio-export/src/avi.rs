//! AVI files with JPEG pictures and plain 16-bit sound. Almost everything can
//! play or import these, and they need no other program.

use crate::{Writer, problem};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use studio_render::Image;
use studio_sound::RATE;

/// The format counts bytes with 32 bits.
const LARGEST: u64 = 4_000_000_000;

pub struct Avi {
    path: PathBuf,
    /// `None` once it is closed.
    file: BufWriter<File>,
    size: [u32; 2],
    rate: [u32; 2],
    sound: bool,
    last: Vec<u8>,
    /// The kind, the place and the length of each part.
    index: Vec<(&'static [u8; 4], u32, u32)>,
    /// Bytes of pictures and sound so far.
    written: u64,
    frames: u32,
    samples: u32,
    largest: u32,
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|n| n.to_le_bytes()).collect()
}
fn chunk(name: &[u8], content: &[u8]) -> Vec<u8> {
    [name, &(content.len() as u32).to_le_bytes(), content].concat()
}
fn list(name: &[u8], content: &[u8]) -> Vec<u8> {
    chunk(b"LIST", &[name, content].concat())
}

impl Avi {
    pub fn new(path: &Path, size: [u32; 2], rate: [u32; 2], sound: bool) -> Result<Avi, String> {
        let file = File::create(path).map_err(|e| problem(path)(&e))?;
        let mut avi =
            Avi { path: path.into(), file: BufWriter::new(file), size, rate, sound, last: vec![], index: vec![], written: 0, frames: 0, samples: 0, largest: 0 };
        // It always has the same length, so it can be written again at the end.
        let head = avi.head(0);
        avi.write(&head)?;
        Ok(avi)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.file.write_all(bytes).map_err(|e| problem(&self.path)(&e))
    }

    /// Everything up to the first picture. `index` is the length of what comes
    /// after the last one.
    fn head(&self, index: u32) -> Vec<u8> {
        let ([width, height], [num, den]) = (self.size, self.rate);
        let streams = 1 + u32::from(self.sound);
        let micros = (1_000_000 * u64::from(den) / u64::from(num.max(1))) as u32;
        // An index, and parts that belong together are together.
        let flags = 0x10 | 0x100;
        let main = words(&[micros, 0, 0, flags, self.frames, 0, streams, self.largest, width, height, 0, 0, 0, 0]);
        let stream = |kind: &[u8], codec: &[u8], scale: u32, rate: u32, length: u32, sample: u32| {
            let all = [kind, codec, &words(&[0, 0, 0, scale, rate, 0, length, self.largest, u32::MAX, sample])].concat();
            chunk(b"strh", &[all, [0u16, 0, width as u16, height as u16].iter().flat_map(|n| n.to_le_bytes()).collect()].concat())
        };
        // One plane of 24 bits.
        let bitmap = [words(&[40, width, height, 1 | 24 << 16]), b"MJPG".to_vec(), words(&[width * height * 3, 0, 0, 0, 0])].concat();
        let mut parts = chunk(b"avih", &main);
        parts.extend(list(b"strl", &[stream(b"vids", b"MJPG", den, num, self.frames, 0), chunk(b"strf", &bitmap)].concat()));
        if self.sound {
            let wave = [words(&[1 | 2 << 16, RATE, RATE * 4, 4 | 16 << 16])].concat();
            parts.extend(list(b"strl", &[stream(b"auds", &[1, 0, 0, 0], 1, RATE, self.samples, 4), chunk(b"strf", &wave)].concat()));
        }
        let head = list(b"hdrl", &parts);
        let content = self.written as u32;
        let mut out = [b"RIFF".to_vec(), words(&[4 + head.len() as u32 + 12 + content + index]), b"AVI ".to_vec(), head].concat();
        out.extend(b"LIST");
        out.extend((4 + content).to_le_bytes());
        out.extend(b"movi");
        out
    }

    fn part(&mut self, name: &'static [u8; 4], content: &[u8]) -> Result<(), String> {
        let padded = content.len() + content.len() % 2;
        if self.written + padded as u64 + 8 + (self.index.len() as u64 + 1) * 16 > LARGEST {
            return Err("The video got larger than 4 GB, which is the most an AVI file can have. Render fewer frames, or pictures".into());
        }
        // Places count from the word "movi".
        self.index.push((name, self.written as u32 + 4, content.len() as u32));
        self.largest = self.largest.max(content.len() as u32);
        let mut bytes = chunk(name, content);
        bytes.resize(8 + padded, 0);
        self.written += bytes.len() as u64;
        self.write(&bytes)
    }

    fn frame(&mut self, sound: &[[i16; 2]]) -> Result<(), String> {
        let picture = std::mem::take(&mut self.last);
        self.part(b"00dc", &picture)?;
        self.last = picture;
        self.frames += 1;
        if self.sound && !sound.is_empty() {
            let bytes: Vec<u8> = sound.iter().flatten().flat_map(|n| n.to_le_bytes()).collect();
            self.part(b"01wb", &bytes)?;
            self.samples += sound.len() as u32;
        }
        Ok(())
    }
}

impl Writer for Avi {
    fn picture(&mut self, image: &Image, sound: &[[i16; 2]]) -> Result<(), String> {
        let [width, height] = image.size.map(|n| u16::try_from(n).ok());
        let (Some(width), Some(height)) = (width, height) else { return Err("This is too large for a video".into()) };
        let mut jpeg = vec![];
        let mut encoder = Encoder::new(&mut jpeg, 95);
        // Thin colored lines need the full resolution.
        encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
        encoder.encode(&image.to_srgb(), width, height, ColorType::Rgb).map_err(|e| problem(&self.path)(&e))?;
        self.last = jpeg;
        self.frame(sound)
    }
    fn again(&mut self, sound: &[[i16; 2]]) -> Result<(), String> {
        self.frame(sound)
    }
    fn finish(mut self: Box<Self>) -> Result<(), String> {
        // Every picture stands alone.
        let index: Vec<u8> = self.index.iter().flat_map(|(name, at, length)| [name.to_vec(), words(&[0x10, *at, *length])].concat()).collect();
        let index = chunk(b"idx1", &index);
        self.write(&index)?;
        let head = self.head(index.len() as u32);
        self.file.seek(SeekFrom::Start(0)).map_err(|e| problem(&self.path)(&e))?;
        self.write(&head)?;
        self.file.flush().map_err(|e| problem(&self.path)(&e))
    }
}
