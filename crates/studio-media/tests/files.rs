//! The ones about videos do nothing without ffmpeg.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use studio_compiler::{Clip, Found, Media, MediaFile, MediaIs, MediaKind, Want};
use studio_media::*;
use studio_model::Id;

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("studio-media-{}", Id::new("t")));
    std::fs::create_dir(&dir).unwrap();
    dir
}
fn write(path: &Path, size: [u32; 2], shade: u8) {
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), size[0], size[1]);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.write_header().unwrap().write_image_data(&vec![shade; (size[0] * size[1]) as usize]).unwrap();
}
fn shade(found: Found) -> Result<u8, String> {
    match found {
        Found::Ready(image) => Ok(image.pixels[image.pixels.len() / 2][0]),
        Found::Missing(e) => Err(e),
        Found::Waiting(_) => Err("waiting".into()),
    }
}
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn pictures_are_copied_once_or_only_referred_to() {
    let (project, art) = (folder(), folder());
    write(&art.join("My: tree.png".replace(':', if cfg!(windows) { "_" } else { ":" })), [4, 4], 10);
    let from = std::fs::read_dir(&art).unwrap().next().unwrap().unwrap().path();
    let picture = |copy| match &import(&project, MediaKind::Picture, std::slice::from_ref(&from), copy).unwrap()[0].what {
        MediaIs::Picture { file } => file.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!((picture(true), picture(true)), ("media/My_ tree.png".into(), "media/My_ tree.png".into()));
    assert!(studio_model::files::is_external(&picture(false)));
    // Another picture with the same name gets a number.
    write(&from, [4, 4], 20);
    assert_eq!(picture(true), "media/My_ tree 2.png");
    assert_eq!(std::fs::read_dir(project.join("media")).unwrap().count(), 2);
    std::fs::write(art.join("notes.png"), "not a picture").unwrap();
    assert!(import(&project, MediaKind::Picture, &[art.join("notes.png")], true).unwrap_err().contains("could not be read"));
    let library = Library::waiting(&project);
    assert_eq!(shade(library.picture(&Want::File("media/My_ tree.png"))), Ok(10));
    assert_eq!(shade(library.picture(&Want::File(&picture(false)))), Ok(20));
    assert!(shade(library.picture(&Want::File("media/gone.png"))).unwrap_err().contains("not found"));
    assert!(shade(library.picture(&Want::File("../secret.png"))).unwrap_err().contains("isn't in the project"));
    for dir in [project, art] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_sequence_is_found_from_one_of_its_files_or_from_its_folder() {
    let (project, art) = (folder(), folder());
    for i in [1, 2, 9, 10] {
        write(&art.join(format!("run{i}.png")), [4, 4], i * 10);
    }
    write(&art.join("jump1.png"), [4, 4], 200);
    let series = |paths: &[PathBuf], copy| match import(&project, MediaKind::Series, paths, copy).unwrap().remove(0) {
        MediaFile { name, what: MediaIs::Series { folder, files } } => (name, folder, files),
        other => panic!("{other:?}"),
    };
    let (name, folder, files) = series(&[art.join("run2.png")], true);
    assert_eq!((name.as_str(), folder.as_str()), ("run", "media/run"));
    assert_eq!(files, ["run1.png", "run2.png", "run9.png", "run10.png"]);
    assert_eq!(series(&[art.join("run9.png")], true).1, "media/run");
    let (_, outside, all) = series(std::slice::from_ref(&art), false);
    assert!(all.len() == 5 && all[0] == "jump1.png" && studio_model::files::is_external(&outside));
    // Copying it later gives the same sequence.
    let from: Vec<String> = files.iter().map(|f| format!("{outside}/{f}")).collect();
    assert_eq!(keep(&project, MediaKind::Series, &from).unwrap()[0].what, MediaIs::Series { folder: folder.clone(), files: files.clone() });

    // A file that is gone leaves the others on their frames.
    std::fs::remove_file(project.join("media/run/run2.png")).unwrap();
    let library = Library::waiting(&project);
    let names: Vec<&str> = files.iter().map(|f| f.as_str()).collect();
    let shades: Vec<_> = (0..4).map(|index| shade(library.picture(&Want::Series { folder: &folder, files: &names, index })).ok()).collect();
    assert_eq!(shades, [Some(10), None, Some(90), Some(100)]);
    for dir in [project, art] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn an_editor_never_waits_and_notices_changed_files() {
    let project = folder();
    let library = Library::new(&project);
    let (send, news) = std::sync::mpsc::channel();
    library.on_news(move || {
        let _ = send.send(());
    });
    let look = || shade(library.picture(&Want::File("a.png")));
    assert_eq!(look(), Err("waiting".into()));
    news.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(look().unwrap_err().contains("not found"));
    // Now it is there, and then it is another one.
    for n in [50, 60] {
        write(&project.join("a.png"), [n, 4], n as u8);
        until("the file was not noticed", || {
            library.refresh();
            look() == Ok(n as u8)
        });
    }
    // Half a file isn't an improvement.
    std::fs::write(project.join("a.png"), "half").unwrap();
    library.refresh();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(look(), Ok(60));
    std::fs::remove_file(project.join("a.png")).unwrap();
    until("the file is still there", || {
        library.refresh();
        look().is_err()
    });
    std::fs::remove_dir_all(project).unwrap();
}

#[test]
fn every_frame_of_a_video_can_be_reached_in_any_order() {
    let Some(ffmpeg) = find_ffmpeg() else { return };
    let (project, art) = (folder(), folder());
    for i in 0..90u32 {
        write(&art.join(format!("{i:03}.png")), [64, 36], (i * 2 + 20) as u8);
    }
    for (rate, wanted, codec) in [("30000/1001", [30000, 1001], &["-c:v", "libx264", "-g", "25", "-bf", "3", "-crf", "4"][..]), ("24", [24, 1], &["-c:v", "ffv1"]), ("12", [12, 1], &["-c:v", "mjpeg", "-q:v", "1"])] {
        let video = art.join("clip.mkv");
        let mut run = command(&ffmpeg);
        run.args(["-y", "-framerate", rate, "-i"]).arg(art.join("%03d.png")).args(codec).args(["-pix_fmt", if codec[1] == "mjpeg" { "yuvj444p" } else { "yuv444p" }]).arg(&video);
        if !run.status().unwrap().success() {
            continue;
        }
        let MediaIs::Video { file, clip } = import(&project, MediaKind::Video, &[video], true).unwrap().remove(0).what else { panic!() };
        assert_eq!(clip, Clip { frames: 90, rate: wanted, size: [64, 36] });
        let library = Library::waiting(&project);
        let at = |index| i32::from(shade(library.picture(&Want::Video { file: &file, clip, index })).unwrap());
        for index in [0, 1, 2, 60, 59, 58, 30, 89, 88, 3, 75, 74, 10, 500] {
            let wanted = index.min(89) as i32 * 2 + 20;
            assert!((at(index) - wanted).abs() <= 1, "{rate}: frame {index} is {} instead of {wanted}", at(index));
        }
        // It may have fewer frames than it said.
        let long = Clip { frames: 200, ..clip };
        let library = Library::waiting(&project);
        let last = shade(library.picture(&Want::Video { file: &file, clip: long, index: 150 })).unwrap();
        assert!(last.abs_diff(198) <= 1, "{last}");
    }
    let library = Library::waiting(&project);
    let clip = Clip { frames: 9, rate: [24, 1], size: [64, 36] };
    assert!(shade(library.picture(&Want::Video { file: "media/gone.mp4", clip, index: 3 })).unwrap_err().contains("not found"));
    std::fs::write(project.join("bad.mp4"), "nothing").unwrap();
    assert!(shade(library.picture(&Want::Video { file: "bad.mp4", clip, index: 3 })).unwrap_err().contains("could not be read"));
    assert!(import(&project, MediaKind::Video, &[project.join("bad.mp4")], true).is_err());
    for dir in [project, art] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}
