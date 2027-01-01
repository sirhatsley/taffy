//! These need a graphics driver, and use ffmpeg to look at videos if it is there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use studio_export::*;
use studio_model::commands as cmd;
use studio_model::*;
use studio_render::Renderer;
use studio_sound::Audio;

/// Two seconds: a square that moves to the right on twos, and a beep that starts
/// after half a second.
fn job(format: Format, to: PathBuf) -> Job {
    let mut e = Editor::new(Scene::new("Test", 48));
    let (t, layer) = cmd::add_drawing_layer(e.scene(), &Id::root(), "a", 0).unwrap();
    e.apply(t).unwrap();
    let block = e.scene().layers[&layer].blocks[0].clone();
    e.apply(cmd::resize_block(e.scene(), &block, 48).unwrap()).unwrap();
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    let corners = [[0.0, 0.0], [20.0, 0.0], [20.0, 90.0], [0.0, 90.0]];
    let contour = corners.map(|position| PathPoint { position, ..Default::default() }).to_vec();
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [1.0, 0.0, 0.0, 1.0] };
    let fill = Fill { id: Id::new("f"), color, contours: vec![contour], extra: vec![] };
    e.apply(cmd::edit_art(e.scene(), &cel, "", |a| a.fills.push(fill)).unwrap()).unwrap();
    let (t, moves) = cmd::add_layer(e.scene(), &Id::root(), "move").unwrap();
    e.apply(t).unwrap();
    let (t, _) = cmd::add_effect(e.scene(), &moves, Node::new("core.transform"), 0).unwrap();
    e.apply(t).unwrap();
    e.apply(cmd::connect(e.scene(), &layer, &moves, "image")).unwrap();
    let node = e.scene().effect_at(&moves, 0).unwrap().id.clone();
    for (frame, x) in [(0, 0.0), (47, 94.0)] {
        e.apply(cmd::add_keys(e.scene(), &node, &[("x", x)], frame).unwrap()).unwrap();
    }
    e.apply(cmd::set_ease(e.scene(), &[(node, 0)], None, Ease::Sharp).unwrap()).unwrap();
    e.apply(cmd::hold_all(e.scene(), &[(0, 2)]).unwrap().0).unwrap();
    e.apply(cmd::add_sound(e.scene(), &layer, Sound::new("beep", "beep.wav", 12, 24)).unwrap()).unwrap();
    let beep = (0..48_000).map(|i| [((i as f32 * 0.05).sin() * 9000.0) as i16; 2]).collect();
    Job {
        registry: studio_compiler::Registry::builtin(),
        scenes: vec![e.scene().clone()],
        frames: None,
        resolution: [161, 90],
        frame_rate: [24, 1],
        color_models: BTreeMap::new(),
        images: BTreeMap::new(),
        media: None,
        sounds: [("beep.wav".to_string(), Arc::new(Audio::new(beep)))].into(),
        scale: 1.0,
        samples: 4,
        format,
        to,
        name: "shot".into(),
        ffmpeg: find_ffmpeg(),
    }
}
fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("studio-export-{}", Id::new("t")));
    std::fs::create_dir(&dir).unwrap();
    dir
}
/// What ffmpeg finds in a video: the frames as gray pictures, and the sound.
fn look(file: &Path, size: [usize; 2]) -> Option<(Vec<Vec<u8>>, Vec<i16>)> {
    let read = |args: &[&str]| {
        let out = Command::new(find_ffmpeg()?).args(["-v", "error", "-i"]).arg(file).args(args).arg("-").output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        Some(out.stdout)
    };
    let pictures = read(&["-f", "rawvideo", "-pix_fmt", "gray", "-fps_mode", "passthrough"])?;
    let sound = read(&["-f", "s16le", "-ac", "1", "-ar", "48000"])?;
    let sound = sound.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    Some((pictures.chunks(size[0] * size[1]).map(<[u8]>::to_vec).collect(), sound))
}

#[test]
fn videos_have_every_frame_and_the_sound_at_the_right_time() {
    let dir = folder();
    let mut renderer = Renderer::new().unwrap();
    for (format, name) in [(Format::Avi, "a.avi"), (Format::Mp4, "a.mp4")] {
        let job = job(format, dir.join(name));
        if format == Format::Mp4 && job.ffmpeg.is_none() {
            continue;
        }
        let mut told = vec![];
        let done = export(&job, &mut renderer, |n| {
            told.push(n);
            true
        });
        assert_eq!(done, Ok(Done { cancelled: false, problems: vec![] }), "{name}");
        assert_eq!(told, (0..48).collect::<Vec<_>>());
        assert_eq!(std::fs::read_dir(&dir).unwrap().filter(|f| f.as_ref().unwrap().file_name() == name).count(), 1);
        let Some((pictures, sound)) = look(&job.to, [162, 90]) else { continue };
        assert_eq!(pictures.len(), 48, "{name}");
        // The left edge of the square, in the middle row.
        let left = |p: &Vec<u8>| p[45 * 162..46 * 162].iter().position(|n| *n < 180).unwrap();
        for (i, p) in pictures.iter().enumerate() {
            let wanted = i / 2 * 4;
            assert!(left(p).abs_diff(wanted) <= 1, "{name}, frame {i}: {} {wanted}", left(p));
        }
        let start = sound.iter().position(|n| n.abs() > 300).unwrap();
        let end = sound.iter().rposition(|n| n.abs() > 300).unwrap();
        assert!(start.abs_diff(24_000) < 1200 && end.abs_diff(72_000) < 2500, "{name}: {start} {end}");
        assert!(sound.len().abs_diff(96_000) < 2100, "{name}: {}", sound.len());
    }
    // Nothing that was only needed on the way is left.
    assert!(std::fs::read_dir(&dir).unwrap().count() <= 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pictures_are_numbered_and_never_replace_others() {
    let dir = folder();
    let mut renderer = Renderer::new().unwrap();
    let job = Job { frames: Some(10..14), ..job(Format::Pictures { transparent: true }, dir.clone()) };
    export(&job, &mut renderer, |_| true).unwrap();
    let names = || {
        let mut all: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    };
    assert_eq!(names(), ["shot-0001.png", "shot-0002.png", "shot-0003.png", "shot-0004.png", "shot.wav"]);
    let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
    assert!(read("shot-0001.png") == read("shot-0002.png") && read("shot-0002.png") != read("shot-0003.png"));
    // Four frames of sound, and a header.
    assert_eq!(read("shot.wav").len(), 44 + 4 * 2000 * 4);
    assert!(export(&job, &mut renderer, |_| true).unwrap_err().contains("already"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_video_that_is_stopped_leaves_nothing_behind() {
    let dir = folder();
    let mut renderer = Renderer::new().unwrap();
    for (format, name) in [(Format::Avi, "a.avi"), (Format::Mp4, "a.mp4")] {
        let job = job(format, dir.join(name));
        if format == Format::Mp4 && job.ffmpeg.is_none() {
            continue;
        }
        assert!(export(&job, &mut renderer, |n| n < 5).unwrap().cancelled);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
