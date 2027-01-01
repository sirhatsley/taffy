//! A plugin as it is shared: a folder, or a zip file of one.

use crate::check;
use crate::declared::Declared;
use crate::manifest::{About, Manifest};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use studio_api::NodeType;
use studio_compiler::Registry;

/// What packed plugins are called. Both are zip files.
pub const FILE_TYPES: [&str; 2] = ["taffyplugin", "zip"];

pub(crate) const MANIFEST: &str = "plugin.json";
/// Kept beside the plugin for people to read.
const PAPERS: [&str; 6] = ["LICENSE", "LICENSE.txt", "LICENSE.md", "README.md", "README.txt", "CHANGELOG.md"];
/// Far more than a plugin needs. A damaged or malicious file could otherwise fill the
/// memory or the disk.
const LARGEST: u64 = 4 << 20;
const MOST: usize = 2000;

/// A plugin that was read and checked. Everything in it works.
#[derive(Clone, Debug)]
pub struct Package {
    pub about: About,
    /// What the author should look at. It works anyway.
    pub warnings: Vec<String>,
    nodes: Vec<Declared>,
    /// Exactly what gets installed, by names that are safe on every system.
    files: BTreeMap<String, Vec<u8>>,
}

/// Whether a name from a plugin stays inside its folder, on every system.
fn is_safe(name: &str) -> bool {
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with(['.', ' ']) && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_. ".contains(c));
    name.len() <= 120 && name.split('/').all(part)
}

fn limited(mut from: impl Read, name: &str) -> Result<Vec<u8>, String> {
    let mut data = vec![];
    from.by_ref().take(LARGEST + 1).read_to_end(&mut data).map_err(|e| format!("{name}: {e}"))?;
    if data.len() as u64 > LARGEST { Err(format!("{name} is too large")) } else { Ok(data) }
}

/// Where the files are.
enum From {
    Folder(PathBuf),
    /// The names in a zip file, without the folder that everything in it is in.
    Zip(Box<zip::ZipArchive<File>>, String),
}

impl From {
    fn open(path: &Path) -> Result<From, String> {
        if path.is_dir() {
            return Ok(From::Folder(path.into()));
        }
        if path.file_name().is_some_and(|n| n == MANIFEST) {
            return Ok(From::Folder(path.parent().unwrap_or(Path::new(".")).into()));
        }
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        // So that a random file gets a message that helps.
        let mut start = [0; 2];
        if file.read_exact(&mut start).is_err() || start != *b"PK" {
            return Err("this isn't a plugin. Choose a .taffyplugin or .zip file, or a folder with a plugin.json".into());
        }
        file.rewind().map_err(|e| e.to_string())?;
        let zip = zip::ZipArchive::new(file).map_err(|e| format!("the file is damaged: {e}"))?;
        if zip.len() > MOST {
            return Err("there are too many files in it".into());
        }
        // Often everything is in one folder, as in downloads from GitHub.
        let inside = zip.file_names().flatten().filter_map(|n| n.strip_suffix(MANIFEST).map(String::from)).filter(|n| n.is_empty() || n.ends_with('/'));
        let inside = inside.min_by_key(|n| n.len()).ok_or("there is no plugin.json in it")?;
        Ok(From::Zip(Box::new(zip), inside))
    }

    fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        match self {
            From::Folder(dir) => match File::open(dir.join(name)) {
                Ok(file) => limited(file, name).map(Some),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("{name}: {e}")),
            },
            From::Zip(zip, inside) => match zip.by_name(&format!("{inside}{name}")) {
                Ok(file) => limited(file, name).map(Some),
                Err(zip::result::ZipError::FileNotFound) => Ok(None),
                Err(e) => Err(format!("{name}: {e}")),
            },
        }
    }
}

fn text(data: &[u8], name: &str) -> Result<String, String> {
    let text = std::str::from_utf8(data).map_err(|_| format!("{name} isn't a text file"))?;
    // Some editors on Windows put a mark there.
    Ok(text.trim_start_matches('\u{feff}').into())
}

impl Package {
    /// Reads a plugin from a folder or a zip file, and checks all of it.
    pub fn read(path: &Path) -> Result<Package, String> {
        let mut from = From::open(path)?;
        let data = from.get(MANIFEST)?.ok_or("there is no plugin.json in it")?;
        let manifest = Manifest::read(&text(&data, MANIFEST)?).map_err(|e| format!("{MANIFEST}: {e}"))?;
        let mut files = BTreeMap::from([(MANIFEST.to_string(), data)]);
        let mut nodes = vec![];
        for (mut node, shader) in manifest.nodes {
            if !is_safe(&shader) || !shader.ends_with(".wgsl") {
                return Err(format!("{}: \"{shader}\" must be a .wgsl file in the plugin's folder, with \"/\" between folders", node.about.id));
            }
            if !files.contains_key(&shader) {
                let data = from.get(&shader)?.ok_or_else(|| format!("{}: {shader} is missing", node.about.id))?;
                files.insert(shader.clone(), data);
            }
            let code = text(&files[&shader], &shader)?;
            if code.len() > check::LONGEST {
                return Err(format!("{}: {shader} is too long", node.about.id));
            }
            node.about.kernel = code.into();
            nodes.push(node);
        }
        for name in PAPERS {
            if let Some(data) = from.get(name)? {
                files.insert(name.into(), data);
            }
        }
        let package = Package { about: manifest.about, warnings: manifest.warnings, nodes, files };
        package.check()?;
        Ok(package)
    }

    fn check(&self) -> Result<(), String> {
        let mut registry = Registry::empty();
        self.add_to(&mut registry)?;
        let wrong = self.nodes.iter().filter_map(|n| Some(format!("{}: {}", n.about.id, check::shader(&registry, &n.about.id, n.about.version).err()?)));
        let wrong: Vec<String> = wrong.collect();
        if wrong.is_empty() { Ok(()) } else { Err(wrong.join("\n")) }
    }

    /// Makes the nodes available.
    pub fn add_to(&self, registry: &mut Registry) -> Result<(), String> {
        registry.add_plugin(&self.about.id, self.nodes.iter().map(|n| Box::new(n.clone()) as Box<dyn NodeType>).collect())
    }

    /// What the nodes are called, each once.
    pub fn labels(&self) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        self.nodes.iter().rev().filter(|n| seen.insert(&n.about.id)).map(|n| &*n.about.label).collect::<Vec<_>>().into_iter().rev().collect()
    }
    /// Whether nodes of a type and version keep working with this: it has them, or can
    /// turn them into what it has.
    pub fn keeps(&self, id: &str, version: u32) -> bool {
        self.nodes.iter().map(|n| &n.about).any(|n| n.id == id && (n.version == version || n.upgrades.iter().any(|u| u.from == version)))
    }
    /// The types of nodes, with their versions.
    pub fn types(&self) -> BTreeSet<(String, u32)> {
        self.nodes.iter().map(|n| (n.about.id.to_string(), n.about.version)).collect()
    }

    /// Writes the files into an empty folder.
    pub(crate) fn unpack(&self, to: &Path) -> std::io::Result<()> {
        for (name, data) in &self.files {
            let path = to.join(name);
            std::fs::create_dir_all(path.parent().unwrap_or(to))?;
            std::fs::write(path, data)?;
        }
        Ok(())
    }

    /// Writes a file to share. Refuses to replace one.
    pub fn pack(&self, to: &Path) -> Result<(), String> {
        let failed = |e: &dyn std::fmt::Display| format!("{}: {e}", to.display());
        let mut zip = zip::ZipWriter::new(File::create_new(to).map_err(|e| failed(&e))?);
        // Without times, the same plugin always gives the same file.
        let options = zip::write::SimpleFileOptions::default().last_modified_time(zip::DateTime::default());
        for (name, data) in &self.files {
            zip.start_file(name, options).map_err(|e| failed(&e))?;
            zip.write_all(data).map_err(|e| failed(&e))?;
        }
        zip.finish().map(|_| ()).map_err(|e| failed(&e))
    }

    /// The files that a change to would change the plugin.
    pub(crate) fn watched(&self) -> impl Iterator<Item = &String> {
        self.files.keys()
    }
}

#[cfg(test)]
mod tests {
    use super::is_safe;

    #[test]
    fn names_stay_inside_the_folder() {
        for good in ["a.wgsl", "shaders/a b.wgsl", "x-1/y_2/z.wgsl"] {
            assert!(is_safe(good), "{good}");
        }
        for bad in ["", "../a.wgsl", "/a.wgsl", "a//b.wgsl", "C:/a.wgsl", "a\\b.wgsl", "a/../b.wgsl", ".git/a.wgsl", "a./b.wgsl", "a\0.wgsl"] {
            assert!(!is_safe(bad), "{bad:?}");
        }
    }
}
