//! Videos, through the ffmpeg program.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use studio_compiler::Clip;

pub const NO_FFMPEG: &str = "Videos need ffmpeg, which wasn't found. Install it from ffmpeg.org, or put it beside Taffy";

/// Runs a program without a window of its own, and without a word.
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    // Windows would open a console window for it.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// Looks for ffmpeg beside this program, and where programs usually are.
pub fn find_ffmpeg() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name)));
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let mut all = beside.into_iter().chain(std::env::split_paths(&paths).map(|dir| dir.join(name)));
    all.find(|p| p.is_file() && command(p).arg("-version").status().is_ok_and(|s| s.success()))
}

/// Names a file so that ffmpeg takes it as nothing else, such as an address. A
/// video that points to other places can't reach them.
fn input(command: &mut Command, file: &Path) {
    let mut name = std::ffi::OsString::from("file:");
    name.push(file);
    command.args(["-protocol_whitelist", "file,pipe", "-i"]).arg(name);
}

/// Pixels that aren't square become square.
const SQUARE: &str = "scale=trunc(iw*sar+0.5):ih,setsar=1";

/// The number in front of some text, as in `23.98 fps`.
fn before<'a>(line: &'a str, text: &str) -> Option<&'a str> {
    line.split(", ").find_map(|part| part.trim().strip_suffix(text))
}

/// A frame rate as a fraction. ffmpeg rounds it to two decimals.
fn fraction(rate: f64) -> [u32; 2] {
    let whole = rate.round();
    // 23.976, 29.97, 59.94 and so on.
    if (whole * 1000.0 / 1001.0 - rate).abs() < 0.006 && (whole - rate).abs() > 0.006 {
        return [whole as u32 * 1000, 1001];
    }
    if (whole - rate).abs() < 0.001 { [whole as u32, 1] } else { [(rate * 100.0).round() as u32, 100] }
}

/// How many frames a video has at some rate, from what ffmpeg lists.
fn count(list: &str, rate: [u32; 2]) -> u32 {
    let base = list.lines().find_map(|l| l.strip_prefix("#tb 0: ")?.trim().split_once('/'));
    let base = base.and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)).unwrap_or(0.0);
    let times: Vec<i64> = list.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split(',').nth(2)?.trim().parse().ok()).collect();
    let (Some(first), Some(last)) = (times.iter().min(), times.iter().max()) else { return 1 };
    let pictures = times.len() as f64;
    let timed = ((last - first) as f64 * base * f64::from(rate[0]) / f64::from(rate[1])).round() + 1.0;
    // Where the pictures have different lengths, the time counts.
    let even = (timed - pictures).abs() <= 2.0 + pictures * 0.02;
    (if even { pictures } else { timed }).max(1.0) as u32
}

/// Finds out how long a video is, and how large. This reads through the file, but
/// doesn't decode it. The error is for the user.
pub fn probe(ffmpeg: &Path, file: &Path) -> Result<Clip, String> {
    let name = file.display();
    if !file.is_file() {
        return Err(format!("{name} was not found"));
    }
    let mut run = command(ffmpeg);
    run.args(["-hide_banner", "-nostdin"]);
    input(&mut run, file);
    // One line for each picture, with when it shows.
    run.args(["-map", "0:v:0", "-c", "copy", "-f", "framecrc", "-"]).stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = run.output().map_err(|e| format!("ffmpeg could not be started: {e}"))?;
    let said = String::from_utf8_lossy(&out.stderr);
    let stream = said.lines().find(|l| l.contains("Video: ")).filter(|_| out.status.success());
    let stream = stream.ok_or_else(|| format!("{name} isn't a video that can be read"))?;
    let number = |text: &str| {
        let text = text.trim();
        text.strip_suffix('k').map_or_else(|| text.parse::<f64>().ok(), |t| t.parse::<f64>().ok().map(|n| n * 1000.0))
    };
    let rate = before(stream, " fps").or(before(stream, " tbr")).and_then(number).filter(|r| (0.1..=1000.0).contains(r));
    let rate = fraction(rate.unwrap_or(25.0));
    let frames = count(&String::from_utf8_lossy(&out.stdout), rate);

    let mut run = command(ffmpeg);
    run.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
    input(&mut run, file);
    run.args(["-map", "0:v:0", "-frames:v", "1", "-vf", SQUARE, "-f", "image2pipe", "-c:v", "png", "-"]).stdout(Stdio::piped());
    let first = run.output().map_err(|e| format!("ffmpeg could not be started: {e}"))?.stdout;
    // The size is always at this place in a PNG file.
    let size = |at: usize| first.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).filter(|n| (1..=16384).contains(n));
    let size = size(16).zip(size(20)).ok_or_else(|| format!("{name} has no pictures that can be read"))?;
    Ok(Clip { frames, rate, size: [size.0, size.1] })
}

/// Reads one frame after the other, from some place in a video.
pub struct Reader {
    child: Child,
    out: ChildStdout,
    /// The frame that comes next.
    pub next: u32,
    size: [u32; 2],
}

impl Reader {
    pub fn start(ffmpeg: &Path, file: &Path, clip: &Clip, from: u32) -> Result<Reader, String> {
        let [num, den] = clip.rate;
        let mut run = command(ffmpeg);
        run.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
        if from > 0 {
            // A little early, so that rounding never skips the frame.
            let seconds = (f64::from(from) - 0.25) * f64::from(den) / f64::from(num);
            run.args(["-ss", &format!("{seconds:.6}")]);
        }
        input(&mut run, file);
        let [w, h] = clip.size;
        run.args(["-map", "0:v:0", "-vf", &format!("fps={num}/{den},scale={w}:{h},format=rgba"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
        run.stdout(Stdio::piped());
        let mut child = run.spawn().map_err(|e| format!("ffmpeg could not be started: {e}"))?;
        let out = child.stdout.take().ok_or("ffmpeg could not be started")?;
        Ok(Reader { child, out, next: from, size: clip.size })
    }

    /// The next frame, or `None` at the end.
    pub fn read(&mut self) -> Option<Vec<[u8; 4]>> {
        let count = self.size[0] as usize * self.size[1] as usize;
        let mut pixels = vec![[0u8; 4]; count];
        self.out.read_exact(pixels.as_flattened_mut()).ok()?;
        self.next += 1;
        Some(pixels)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_counted_by_time_if_they_are_uneven() {
        let list = |times: &[u32]| "#tb 0: 1/1000\n".to_string() + &times.iter().map(|t| format!("0, {t}, {t}, 41, 90, 0x1\n")).collect::<String>();
        assert_eq!(count(&list(&[0, 125, 42, 83]), [24, 1]), 4);
        assert_eq!(count(&list(&[0, 42, 1000, 2000]), [24, 1]), 49);
        assert_eq!(count("", [24, 1]), 1);
    }

    #[test]
    fn frame_rates_become_fractions() {
        for (rate, wanted) in [(24.0, [24, 1]), (23.98, [24000, 1001]), (29.97, [30000, 1001]), (59.94, [60000, 1001]), (12.5, [1250, 100]), (25.0, [25, 1]), (15.0, [15, 1])] {
            assert_eq!(fraction(rate), wanted, "{rate}");
        }
        assert_eq!(before("  Stream #0:0: Video: h264 (High), yuv420p, 160x90, 26 kb/s, 23.98 fps, 24k tbr", " fps"), Some("23.98"));
    }
}
