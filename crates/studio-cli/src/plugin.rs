//! Checks, packs and installs plugins, and finds the ones that are installed.

use crate::Result;
use std::path::Path;
use studio_compiler::Registry;
use studio_plugins::{Package, Plugins, folder};

/// The node types with those of this user's plugins, as in the program itself.
pub fn registry() -> Registry {
    Plugins::load(folder()).registry()
}

fn describe(package: &Package) -> String {
    format!("{} {} ({}): {}", package.about.name, package.about.version, package.about.id, package.labels().join(", "))
}

/// Returns whether all of them work.
pub fn list() -> Result<bool> {
    let plugins = Plugins::load(folder());
    for p in plugins.all() {
        println!("{}{}", p.package.as_ref().map_or(p.id.clone(), describe), if p.on { "" } else { " [off]" });
        if let Some(dir) = &p.linked {
            println!("  used from {}", dir.display());
        }
        if let Some(e) = &p.problem {
            println!("  can't be used: {}", e.replace('\n', "\n  "));
        }
    }
    println!("{} plugin(s) in {}", plugins.all().len(), plugins.dir().map_or("no folder".into(), |d| d.display().to_string()));
    Ok(plugins.all().iter().all(|p| p.problem.is_none()))
}

/// Returns whether there is nothing to correct.
pub fn check(from: &Path) -> Result<bool> {
    let package = Package::read(from)?;
    println!("{}", describe(&package));
    for w in &package.warnings {
        println!("{w}");
    }
    println!("{} problem(s)", package.warnings.len());
    Ok(package.warnings.is_empty())
}

pub fn pack(from: &Path, to: &Path) -> Result<()> {
    let package = Package::read(from)?;
    package.pack(to)?;
    println!("Wrote {}", to.display());
    Ok(())
}

pub fn install(from: &Path) -> Result<()> {
    let package = Package::read(from)?;
    Plugins::load(folder()).install(&package)?;
    println!("Installed {}", describe(&package));
    Ok(())
}
