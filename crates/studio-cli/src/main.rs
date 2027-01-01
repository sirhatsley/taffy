mod demo;
mod ink;
mod movie;
mod plugin;
mod preview;
mod render;
mod runner;

use std::path::Path;
use std::process::ExitCode;
use studio_compiler::Saved;
use studio_model::{Id, Scene, commands as cmd, files, store};

const USAGE: &str = "\
Usage:
  taffy-cli demo <folder>    Create a sample project: a character running
  taffy-cli demo <folder> walk
                             The same with a plain walking figure, for tests
  taffy-cli check <folder>   Report problems in a project
  taffy-cli show <folder>    Print each scene's timeline
  taffy-cli render <folder> <frame> <file.png>
                             Draw one frame of the first scene, over white.
                             Frames count from 1. Refuses to replace an existing file.
  taffy-cli movie <folder> <file.mp4, file.avi or folder>
                             Write every scene as one video with sound, or as
                             numbered pictures in a folder. MP4 needs ffmpeg.
  taffy-cli preview <folder> <file.html>
                             Write the first scene as a web page that plays it.
                             Needs a browser with WebGPU, such as Chrome or Edge.
                             Refuses to replace an existing file.
  taffy-cli plugin list      Print the plugins that are installed
  taffy-cli plugin check <folder or file>
                             Report what is wrong with a plugin
  taffy-cli plugin pack <folder> <file.taffyplugin>
                             Make a file to share. Refuses to replace one.
  taffy-cli plugin install <folder or file>
                             Install a plugin, or replace it with this version";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["demo", dir] => runner::write(Path::new(dir)).map(|()| true),
        ["demo", dir, "walk"] => demo::write(Path::new(dir)).map(|()| true),
        ["check", dir] => check(Path::new(dir)),
        ["preview", dir, file] => preview::write(Path::new(dir), Path::new(file)).map(|()| true),
        ["render", dir, frame, file] => render::write(Path::new(dir), frame, Path::new(file)).map(|()| true),
        ["movie", dir, to] => movie::write(Path::new(dir), Path::new(to)).map(|()| true),
        ["plugin", "list"] => plugin::list(),
        ["plugin", "check", from] => plugin::check(Path::new(from)),
        ["plugin", "pack", from, to] => plugin::pack(Path::new(from), Path::new(to)).map(|()| true),
        ["plugin", "install", from] => plugin::install(Path::new(from)).map(|()| true),
        ["show", dir] => show(Path::new(dir)).map(|()| true),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Returns whether the project is free of problems.
fn check(dir: &Path) -> Result<bool> {
    let project = store::load_project(dir)?;
    let mut problems: Vec<String> = project.problems.iter().map(|p| p.to_string()).collect();
    for id in &project.value.scenes {
        match store::load_scene(dir, id) {
            Ok(scene) => {
                problems.extend(scene.problems.iter().map(|p| p.to_string()));
                problems.extend(missing_files(dir, &scene.value));
            }
            Err(e) => problems.push(e.to_string()),
        }
    }
    for p in &problems {
        println!("{p}");
    }
    println!("{} scene(s), {} problem(s)", project.value.scenes.len(), problems.len());
    Ok(problems.is_empty())
}

/// The files that a scene uses and that aren't there.
fn missing_files(dir: &Path, scene: &Scene) -> Vec<String> {
    let mut all: std::collections::BTreeSet<String> = cmd::pictures_in(scene).into_iter().map(String::from).collect();
    all.extend(scene.layers.values().flat_map(|l| &l.sounds).map(|s| s.file.clone()));
    for (_, value) in scene.nodes.values().flat_map(|n| &n.params).filter(|(key, _)| key == cmd::FILES) {
        match Saved::read(value) {
            Some(Saved::Series { folder, files }) => all.extend(files.iter().map(|f| format!("{folder}/{f}"))),
            Some(Saved::Video { file, .. }) => drop(all.insert(file.into())),
            None => {}
        }
    }
    let gone = |file: &String| !files::resolve(dir, file).is_ok_and(|p| p.is_file());
    all.into_iter().filter(gone).map(|file| format!("{}: {file} was not found", scene.info.id)).collect()
}

fn show(dir: &Path) -> Result<()> {
    let project = store::load_project(dir)?.value;
    println!("{}", project.name);
    for id in &project.scenes {
        let loaded = store::load_scene(dir, id)?;
        let scene = loaded.value;
        println!("\n{} ({} frames)", scene.info.name, scene.info.length);
        if !loaded.problems.is_empty() {
            // Broken scenes may contain loops, so don't walk them.
            println!("  This scene has problems. Run `taffy-cli check` first.");
            continue;
        }
        if let Some(root) = scene.groups.get(&Id::root()) {
            for row in &root.rows {
                show_row(&scene, row, 1);
            }
        }
    }
    Ok(())
}

fn show_row(scene: &Scene, id: &Id, depth: usize) {
    let pad = "  ".repeat(depth);
    if let Some(group) = scene.groups.get(id) {
        println!("{pad}{}", group.name);
        for row in &group.rows {
            show_row(scene, row, depth + 1);
        }
    }
    if let Some(layer) = scene.layers.get(id) {
        // A number starts a cel, `-` holds it, and `.` is empty.
        let mut cells = String::new();
        let mut last = None;
        for frame in 0..scene.info.length {
            let active = scene.active_block(id, frame);
            let cel = scene.cel_at(id, frame);
            cells += &match (active, cel) {
                (Some(_), Some(c)) if last != Some(c) => {
                    let name = scene.cels.get(c).map_or("?", |c| &c.name);
                    name.rsplit('-').next().unwrap_or("?").to_string()
                }
                (Some(_), _) => "-".into(),
                _ => ".".into(),
            };
            last = cel;
        }
        println!("{pad}{:<16}{cells}", layer.name);
    }
}
