//! Plugins: reading them, checking them, and keeping them installed. `PLUGINS.md`
//! says how to write one.
//!
//! This only uses what `studio-compiler` offers to everyone. If something here
//! needed more than that, a plugin would too.

mod check;
mod declared;
mod manifest;
mod package;
mod store;

pub use manifest::{API, About, Version};
pub use package::{FILE_TYPES, Package};
pub use store::{Installed, Plugins, Replaces, folder, missing};
