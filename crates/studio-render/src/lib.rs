//! Draws compiled frames on the GPU with wgpu.
//!
//! ```no_run
//! # fn run(compiler: studio_compiler::Compiler, frame: studio_compiler::Frame) -> Result<(), studio_render::Error> {
//! let mut renderer = studio_render::Renderer::new()?;
//! let view = studio_render::View::whole([1920, 1080], [1920, 1080]);
//! let image = renderer.render(&compiler, &frame, &view, 64)?;
//! # Ok(()) }
//! ```

mod atlas;
mod display;
mod image;
mod renderer;

pub use display::{Display, Shown};
pub use image::Image;
pub use renderer::{Picture, Renderer, View};

/// A message that can be shown to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
