//! Finds the mouths for speech with Rhubarb Lip Sync, a program by Daniel Wolf.
//! See <https://github.com/DanielSWolf/rhubarb-lip-sync>.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use studio_model::json::{Fields, Value, list, parse};

const NAME: &str = if cfg!(windows) { "rhubarb.exe" } else { "rhubarb" };

/// Looks for the program beside this one, in a folder beside it that starts with
/// its name, and where programs usually are.
pub fn find() -> Option<PathBuf> {
    let here = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf()));
    let mut dirs: Vec<PathBuf> = vec![];
    for dir in here.into_iter().chain(std::env::current_dir().ok()) {
        for dir in [dir.join("tools"), dir] {
            let inside = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path());
            let named = |p: &PathBuf| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("rhubarb"));
            dirs.extend(inside.filter(|p| p.is_dir()).filter(named));
            dirs.push(dir);
        }
    }
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    dirs.into_iter().map(|d| d.join(NAME)).find(|p| p.is_file())
}

/// Whether a file that the user picked can be the program.
pub fn is_program(path: &Path) -> bool {
    path.is_file() && path.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("rhubarb"))
}

/// How far it is, and whether it should stop.
#[derive(Default)]
pub struct Progress {
    /// Out of 1000.
    part: AtomicU32,
    stop: AtomicBool,
}

impl Progress {
    /// From 0 to 1.
    pub fn part(&self) -> f32 {
        self.part.load(Ordering::Relaxed) as f32 / 1000.0
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What to listen for.
#[derive(Clone, Debug)]
pub struct Speech {
    /// What is said, or nothing if that isn't known.
    pub words: String,
    pub english: bool,
    /// Whether to use the mouths G, H and X too.
    pub extra: bool,
}

/// Returns when each mouth starts, in seconds, and its name from A to H or X.
/// This takes a while.
pub fn listen(program: &Path, wav: &Path, speech: &Speech, progress: &Arc<Progress>) -> Result<Vec<(f32, String)>, String> {
    let (words, out) = (wav.with_extension("txt"), wav.with_extension("json"));
    let mut command = Command::new(program);
    command.args(["--machineReadable", "--exportFormat", "json", "--recognizer", if speech.english { "pocketSphinx" } else { "phonetic" }]);
    command.args(["--extendedShapes", if speech.extra { "GHX" } else { "" }]);
    if !speech.words.is_empty() {
        std::fs::write(&words, &speech.words).map_err(|e| format!("The words could not be written to a file: {e}"))?;
        command.arg("--dialogFile").arg(&words);
    }
    command.arg("--output").arg(&out).arg(wav);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        // Without a console window.
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|e| format!("Rhubarb could not be started: {e}"))?;
    let news = child.stderr.take();
    let shared = progress.clone();
    let reading = std::thread::spawn(move || news.and_then(|n| follow(n, &shared)));
    let status = loop {
        if progress.stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Stopped listening".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(30)),
            Err(e) => return Err(format!("Rhubarb stopped working: {e}")),
        }
    };
    let why = reading.join().ok().flatten();
    if !status.success() {
        return Err(format!("Rhubarb could not work out the mouths. {}", why.unwrap_or_else(|| "It didn't say why".into())));
    }
    let text = std::fs::read_to_string(&out).map_err(|e| format!("The result of Rhubarb could not be read: {e}"))?;
    mouths(&text).map_err(|e| format!("The result of Rhubarb could not be understood: {e}"))
}

/// Reads what it says while it works, a line of JSON at a time. Returns why it
/// failed, if it did.
fn follow(from: impl Read, progress: &Progress) -> Option<String> {
    let mut why = None;
    for line in BufReader::new(from).lines().map_while(Result::ok) {
        let Some(mut event) = parse(&line).ok().and_then(|v| Fields::new(v).ok()) else { continue };
        match event.string("type").as_deref() {
            Ok("progress") => {
                let part = event.optional("value").and_then(|v| v.as_float().ok()).unwrap_or(0.0);
                progress.part.store((part.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
            }
            Ok("failure") => why = event.string("reason").ok(),
            _ => {}
        }
    }
    why
}

fn mouths(text: &str) -> studio_model::json::Result<Vec<(f32, String)>> {
    let cues = Fields::new(parse(text)?)?.required("mouthCues")?;
    list(&cues, |cue: &Value| {
        let mut cue = Fields::new(cue.clone())?;
        Ok((cue.read("start", |v| v.as_float())?, cue.string("value")?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_and_news_are_understood() {
        let text = r#"{ "metadata": { "soundFile": "a.wav", "duration": 1.5 },
            "mouthCues": [ { "start": 0.00, "end": 0.35, "value": "X" }, { "start": 0.35, "end": 1.5, "value": "B" } ] }"#;
        assert_eq!(mouths(text).unwrap(), [(0.0, "X".to_string()), (0.35, "B".to_string())]);
        let news = "{ \"type\": \"start\" }\nnot this\n{ \"type\": \"progress\", \"value\": 0.25 }\n{ \"type\": \"failure\", \"reason\": \"No sound.\" }\n";
        let progress = Progress::default();
        assert_eq!(follow(news.as_bytes(), &progress), Some("No sound.".into()));
        assert_eq!(progress.part(), 0.25);
    }

    /// Only where the program is installed.
    #[test]
    fn the_real_program_hears_silence() {
        let Some(program) = std::env::var_os("RHUBARB").map(PathBuf::from) else { return };
        let dir = std::env::temp_dir().join(format!("rhubarb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("speech.wav");
        crate::write_wav(std::fs::File::create(&wav).unwrap(), std::iter::once(vec![[0; 2]; 96_000])).unwrap();
        for (english, extra, rest) in [(true, true, "X"), (false, false, "A")] {
            let speech = Speech { words: "hello".into(), english, extra };
            let got = listen(&program, &wav, &speech, &Arc::default()).unwrap();
            assert_eq!(got[0], (0.0, rest.to_string()));
        }
        let stopped = Arc::new(Progress::default());
        stopped.stop();
        assert!(listen(&program, &wav, &Speech { words: String::new(), english: true, extra: true }, &stopped).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
