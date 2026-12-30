//! MP4 files, made by the ffmpeg program if there is one.

use crate::{Writer, problem};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use studio_media::command;
use studio_render::Image;
use studio_sound::write_wav;

/// The pictures go to ffmpeg as they are made, and the sound at the end.
pub struct Mp4 {
    ffmpeg: PathBuf,
    path: PathBuf,
    /// The video without its sound.
    silent: PathBuf,
    child: Child,
    last: Vec<u8>,
    sound: Option<Vec<[i16; 2]>>,
}

impl Mp4 {
    pub fn new(ffmpeg: &Path, path: &Path, size: [u32; 2], rate: [u32; 2], sound: bool) -> Result<Mp4, String> {
        let silent = if sound { path.with_extension("silent") } else { path.into() };
        let mut run = command(ffmpeg);
        run.args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24"]);
        run.args(["-s", &format!("{}x{}", size[0], size[1]), "-r", &format!("{}/{}", rate[0], rate[1]), "-i", "-"]);
        // The colors that players expect of a video of this size.
        run.args(["-vf", "scale=out_color_matrix=bt709:out_range=tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]);
        run.args(["-c:v", "libx264", "-crf", "16", "-preset", "medium", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-f", "mp4"]);
        run.arg(&silent).stdin(Stdio::piped()).stderr(Stdio::piped());
        let child = run.spawn().map_err(|e| format!("ffmpeg could not be started: {e}"))?;
        Ok(Mp4 { ffmpeg: ffmpeg.into(), path: path.into(), silent, child, last: vec![], sound: sound.then(Vec::new) })
    }

    fn failed(&mut self) -> String {
        let mut said = String::new();
        drop(self.child.stdin.take());
        if let Some(mut from) = self.child.stderr.take() {
            let _ = from.read_to_string(&mut said);
        }
        let _ = self.child.wait();
        format!("ffmpeg could not make the video.\n{}", said.trim())
    }

    fn frame(&mut self, sound: &[[i16; 2]]) -> Result<(), String> {
        let sent = self.child.stdin.as_mut().is_some_and(|to| to.write_all(&self.last).is_ok());
        if !sent {
            return Err(self.failed());
        }
        if let Some(all) = &mut self.sound {
            all.extend(sound);
        }
        Ok(())
    }
}

impl Writer for Mp4 {
    fn picture(&mut self, image: &Image, sound: &[[i16; 2]]) -> Result<(), String> {
        self.last = image.to_srgb();
        self.frame(sound)
    }
    fn again(&mut self, sound: &[[i16; 2]]) -> Result<(), String> {
        self.frame(sound)
    }
    fn finish(mut self: Box<Self>) -> Result<(), String> {
        // It finishes when nothing more comes.
        drop(self.child.stdin.take());
        if !self.child.wait().is_ok_and(|s| s.success()) {
            return Err(self.failed());
        }
        let Some(sound) = self.sound.take() else { return Ok(()) };
        let wav = self.path.with_extension("sound");
        let file = std::fs::File::create(&wav).map_err(|e| problem(&wav)(&e))?;
        write_wav(BufWriter::new(file), sound.chunks(1 << 16).map(<[_]>::to_vec)).map_err(|e| problem(&wav)(&e))?;
        let mut run = command(&self.ffmpeg);
        run.args(["-y", "-loglevel", "error", "-i"]).arg(&self.silent).args(["-f", "wav", "-i"]).arg(&wav);
        run.args(["-c:v", "copy", "-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart", "-f", "mp4"]).arg(&self.path);
        let done = run.status().is_ok_and(|s| s.success());
        let _ = std::fs::remove_file(&wav);
        if done { Ok(()) } else { Err("ffmpeg could not add the sound to the video".into()) }
    }
}

impl Drop for Mp4 {
    fn drop(&mut self) {
        // After an error or when it was cancelled.
        let _ = self.child.kill();
        let _ = self.child.wait();
        if self.silent != self.path {
            let _ = std::fs::remove_file(&self.silent);
        }
    }
}
