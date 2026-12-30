//! Files that a project uses, such as sounds, pictures and videos.
//!
//! A scene names them with one line of text. `media/tree.png` is in the project's
//! folder, and `C:/art/tree.png` or `/art/tree.png` is a file somewhere else,
//! which the project only refers to.

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// Where imported pictures and videos go.
pub const MEDIA: &str = "media";

/// Whether a file is outside the project. Paths from another system count too.
pub fn is_external(file: &str) -> bool {
    file.starts_with(['/', '\\']) || file.as_bytes().get(1) == Some(&b':')
}

/// Where a file is. The error is for the user.
pub fn resolve(project: &Path, file: &str) -> Result<PathBuf, String> {
    if is_external(file) {
        return Ok(file.into());
    }
    // Only files of the project, whatever the scene says.
    let inside = !file.is_empty() && Path::new(file).components().all(|c| matches!(c, Component::Normal(_)));
    if inside { Ok(project.join(file)) } else { Err(format!("\"{file}\" isn't in the project folder")) }
}

/// How a scene names a file, wherever it is now.
pub fn reference(project: &Path, file: &Path) -> Result<String, String> {
    let whole = |p: &Path| std::path::absolute(p).map_err(|e| format!("\"{}\" can't be used: {e}", p.display()));
    let (project, file) = (whole(project)?, whole(file)?);
    let text = |p: &Path| p.to_str().map(String::from).ok_or_else(|| format!("The name \"{}\" can't be saved. Rename it first", p.display()));
    if let Ok(inside) = file.strip_prefix(&project) {
        let parts: Vec<String> = inside.components().map(|c| text(c.as_ref())).collect::<Result<_, _>>()?;
        return Ok(parts.join("/"));
    }
    let text = text(&file)?;
    Ok(if cfg!(windows) { text.trim_start_matches(r"\\?\").replace('\\', "/") } else { text })
}

/// A name that any system can use for a file.
pub fn plain_name(name: &str, otherwise: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    if plain.trim().is_empty() { otherwise.into() } else { plain.trim().into() }
}

/// Whether two files have the same content.
pub fn is_same(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut one, mut other) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let count = a.read(&mut one)?;
        if count == 0 {
            return Ok(true);
        }
        b.read_exact(&mut other[..count])?;
        if one[..count] != other[..count] {
            return Ok(false);
        }
    }
}

/// Copies a file. It only gets its name once it is complete.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".unfinished");
    let copied = fs::copy(from, &part).and_then(|_| fs::rename(&part, to));
    if copied.is_err() {
        let _ = fs::remove_file(&part);
    }
    copied
}

/// Copies a file into one of the project's folders, and returns how a scene names
/// it. A file with the same content isn't copied again, and one that is in that
/// folder already stays where it is.
pub fn copy_in(project: &Path, folder: &str, from: &Path) -> Result<String, String> {
    let named = reference(project, from)?;
    if named.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/')) {
        return Ok(named);
    }
    let title = from.file_stem().unwrap_or_default().to_string_lossy();
    let bad = |e: io::Error| format!("\"{title}\" could not be copied into the project: {e}");
    let kind = from.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy().to_lowercase()));
    let plain = plain_name(&title, "file");
    fs::create_dir_all(project.join(folder)).map_err(bad)?;
    for n in 1.. {
        let name = if n == 1 { format!("{plain}{kind}") } else { format!("{plain} {n}{kind}") };
        let path = project.join(folder).join(&name);
        if !path.exists() {
            copy(from, &path).map_err(bad)?;
        } else if !path.is_file() || !is_same(from, &path).map_err(bad)? {
            continue;
        }
        return Ok(format!("{folder}/{name}"));
    }
    unreachable!("there is always another number")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_inside_and_outside_the_project() {
        let project = Path::new("/films/one");
        for (file, external) in [("media/a.png", false), ("/art/a.png", true), ("C:/art/a.png", true), (r"\\server\art\a.png", true), ("//server/a.png", true)] {
            assert_eq!(is_external(file), external, "{file}");
        }
        assert_eq!(resolve(project, "media/a.png").unwrap(), Path::new("/films/one/media/a.png"));
        assert_eq!(resolve(project, "/art/a.png").unwrap(), Path::new("/art/a.png"));
        assert!(resolve(project, "../two/a.png").is_err() && resolve(project, "").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_named_from_the_project_if_it_is_in_there() {
        let project = Path::new("/films/one");
        assert_eq!(reference(project, Path::new("/films/one/media/a.png")).unwrap(), "media/a.png");
        assert_eq!(reference(project, Path::new("/films/one more/a.png")).unwrap(), "/films/one more/a.png");
    }
}
