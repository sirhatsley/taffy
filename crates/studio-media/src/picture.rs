//! Reading one picture file.

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use std::path::Path;
use studio_compiler::Image;

/// The largest width and height.
const LARGEST: u32 = 16384;

/// Reads a file, whatever its name says it is. The error is for the user.
pub fn read_picture(path: &Path) -> Result<Image, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !path.is_file() {
        return Err(format!("{} was not found", path.display()));
    }
    let bad = |e: &dyn std::fmt::Display| format!("{} could not be read: {e}", path.display());
    let mut reader = ImageReader::open(path).and_then(ImageReader::with_guessed_format).map_err(|e| bad(&e))?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(LARGEST), Some(LARGEST));
    limits.max_alloc = Some(2 << 30);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| bad(&e))?;
    // Phones save photos on their side, with a note on which way is up.
    let turned = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| bad(&e))?;
    if let Some(turned) = turned {
        image.apply_orientation(turned);
    }
    let image = image.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    if size.contains(&0) {
        return Err(bad(&"it is empty"));
    }
    Ok(Image { name, size, pixels: image.into_raw().as_chunks::<4>().0.to_vec() })
}
