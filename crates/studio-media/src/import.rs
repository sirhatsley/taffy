//! Getting files into a project.

use crate::{PICTURES, VIDEOS, find_ffmpeg, probe, read_picture};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use studio_compiler::{MediaFile, MediaIs, MediaKind};
use studio_model::files::{self, MEDIA};

fn is_one_of(path: &Path, kinds: &[&str]) -> bool {
    path.extension().is_some_and(|e| kinds.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// What files are probably meant as, if they can be used.
pub fn classify(paths: &[PathBuf]) -> Option<MediaKind> {
    match paths {
        [one] if one.is_dir() => Some(MediaKind::Series),
        [one] if is_one_of(one, VIDEOS) => Some(MediaKind::Video),
        [one] if is_one_of(one, PICTURES) => Some(MediaKind::Picture),
        [_, _, ..] if paths.iter().all(|p| is_one_of(p, PICTURES)) => Some(MediaKind::Series),
        _ => None,
    }
}

fn title(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Puts `run-10` after `run-9`.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut one, mut other) = (a, b);
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    loop {
        let (x, y) = (digits(one), digits(other));
        let order = if x > 0 && y > 0 {
            let (p, q) = (one[..x].trim_start_matches('0'), other[..y].trim_start_matches('0'));
            (one, other) = (&one[x..], &other[y..]);
            p.len().cmp(&q.len()).then(p.cmp(q))
        } else {
            let (Some(c), Some(d)) = (one.chars().next(), other.chars().next()) else { return one.len().cmp(&other.len()).then(a.cmp(b)) };
            (one, other) = (&one[c.len_utf8()..], &other[d.len_utf8()..]);
            c.to_lowercase().cmp(d.to_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

fn sorted(mut all: Vec<PathBuf>) -> Vec<PathBuf> {
    let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    all.sort_by(|a, b| natural(&name(a), &name(b)));
    all
}

fn pictures_in(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let all = std::fs::read_dir(folder).map_err(|e| format!("\"{}\" could not be read: {e}", folder.display()))?;
    let hidden = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    Ok(sorted(all.flatten().map(|e| e.path()).filter(|p| is_one_of(p, PICTURES) && !hidden(p) && p.is_file()).collect()))
}

/// The files that belong to a series with one of them, such as `run-001.png`. They
/// only differ in the last number of their names.
pub fn numbered(file: &Path) -> Vec<PathBuf> {
    let parts = |path: &Path| {
        let (stem, kind) = (title(path), path.extension()?.to_string_lossy().to_lowercase());
        let end = stem.rfind(|c: char| c.is_ascii_digit())? + 1;
        let start = stem[..end].trim_end_matches(|c: char| c.is_ascii_digit()).len();
        Some((stem[..start].to_string(), stem[end..].to_string(), kind))
    };
    let Some((own, folder)) = parts(file).zip(file.parent()) else { return vec![file.into()] };
    let mut all = pictures_in(folder).unwrap_or_default();
    all.retain(|p| parts(p).as_ref() == Some(&own));
    if all.is_empty() { vec![file.into()] } else { all }
}

/// Takes files into a project. With `copy` they are copied, and otherwise the
/// project only refers to them. This can take a while. The error is for the user.
pub fn import(project: &Path, kind: MediaKind, paths: &[PathBuf], copy: bool) -> Result<Vec<MediaFile>, String> {
    let place = |path: &Path| if copy { files::copy_in(project, MEDIA, path) } else { files::reference(project, path) };
    match kind {
        MediaKind::Picture => {
            let one = |path: PathBuf| {
                // So that nothing useless gets into the project.
                read_picture(&path)?;
                Ok(MediaFile { name: title(&path), what: MediaIs::Picture { file: place(&path)? } })
            };
            sorted(paths.to_vec()).into_iter().map(one).collect()
        }
        MediaKind::Video => {
            let one = |path: &PathBuf| {
                let ffmpeg = find_ffmpeg().ok_or(crate::ffmpeg::NO_FFMPEG)?;
                let clip = probe(&ffmpeg, path)?;
                Ok(MediaFile { name: title(path), what: MediaIs::Video { file: place(path)?, clip } })
            };
            paths.iter().map(one).collect()
        }
        MediaKind::Series => Ok(vec![series(project, paths, copy)?]),
    }
}

fn series(project: &Path, paths: &[PathBuf], copy: bool) -> Result<MediaFile, String> {
    let (all, whole) = match paths {
        [one] if one.is_dir() => (pictures_in(one)?, Some(one)),
        [one] => (numbered(one), None),
        _ => (sorted(paths.to_vec()), None),
    };
    let first = all.first().ok_or("There are no pictures in this folder")?;
    read_picture(first)?;
    let folder = first.parent().unwrap_or(Path::new("")).to_path_buf();
    if all.iter().any(|p| p.parent() != Some(&folder)) {
        return Err("The pictures of a sequence have to be in one folder".into());
    }
    let mut name = match whole {
        Some(folder) => folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        None => title(first).trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['-', '_', ' ', '.']).to_string(),
    };
    if name.is_empty() {
        name = folder.file_name().map_or("pictures".into(), |n| n.to_string_lossy().into_owned());
    }
    let names = all.iter().map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from).ok_or_else(|| format!("The name \"{}\" can't be saved. Rename it first", p.display())));
    let names: Vec<String> = names.collect::<Result<_, _>>()?;
    let there = files::reference(project, &folder)?;
    // It may be in the project already.
    if !copy || there == MEDIA || there.starts_with("media/") {
        return Ok(MediaFile { name, what: MediaIs::Series { folder: there, files: names } });
    }
    let bad = |e: std::io::Error| format!("\"{name}\" could not be copied into the project: {e}");
    let plain = files::plain_name(&name, "pictures");
    for n in 1.. {
        let folder = if n == 1 { format!("{MEDIA}/{plain}") } else { format!("{MEDIA}/{plain} {n}") };
        let to = project.join(&folder);
        if to.exists() {
            // The same pictures again are the same sequence.
            let same = to.is_dir() && all.iter().zip(&names).all(|(from, name)| files::is_same(from, &to.join(name)).unwrap_or(false));
            if !same {
                continue;
            }
        } else {
            std::fs::create_dir_all(&to).map_err(bad)?;
            for (from, name) in all.iter().zip(&names) {
                if let Err(e) = files::copy(from, &to.join(name)) {
                    let _ = std::fs::remove_dir_all(&to);
                    return Err(bad(e));
                }
            }
        }
        return Ok(MediaFile { name, what: MediaIs::Series { folder, files: names } });
    }
    unreachable!("there is always another number")
}

/// Copies files into a project that it only refers to now.
pub fn keep(project: &Path, kind: MediaKind, from: &[String]) -> Result<Vec<MediaFile>, String> {
    let paths = from.iter().map(|f| files::resolve(project, f)).collect::<Result<Vec<_>, _>>()?;
    if kind == MediaKind::Series && paths.len() == 1 {
        // On its own, it would bring the others that have numbers.
        let file = import(project, MediaKind::Picture, &paths, true)?.remove(0);
        let MediaIs::Picture { file: path } = &file.what else { return Err("The picture could not be copied".into()) };
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        return Ok(vec![MediaFile { what: MediaIs::Series { folder: folder.into(), files: vec![name.into()] }, name: file.name }]);
    }
    import(project, kind, &paths, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_as_people_count() {
        let mut all = vec!["b1", "a10", "a9", "a09", "A2", "a", "a1b", "a1"];
        all.sort_by(|a, b| natural(a, b));
        assert_eq!(all, ["a", "a1", "a1b", "A2", "a09", "a9", "a10", "b1"]);
    }
}
