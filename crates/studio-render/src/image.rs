use std::io::Write;

/// A finished picture in premultiplied linear color, row by row from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub size: [u32; 2],
    pub pixels: Vec<[f32; 4]>,
}

fn byte(linear: f32) -> u8 {
    let n = linear.clamp(0.0, 1.0);
    let n = if n <= 0.0031308 { n * 12.92 } else { 1.055 * n.powf(1.0 / 2.4) - 0.055 };
    (n * 255.0).round() as u8
}

impl Image {
    /// Red, green and blue bytes for an ordinary display, over white. Colors
    /// brighter than white are clipped.
    pub fn to_srgb(&self) -> Vec<u8> {
        self.pixels.iter().flat_map(|[r, g, b, a]| [r, g, b].map(|c| byte(c + 1.0 - a))).collect()
    }

    /// Red, green, blue and alpha bytes. The colors aren't multiplied by alpha, as
    /// PNG files have it.
    pub fn to_srgb_alpha(&self) -> Vec<u8> {
        let color = |c: f32, a: f32| if a > 0.0 { byte(c / a) } else { 0 };
        self.pixels.iter().flat_map(|[r, g, b, a]| [color(*r, *a), color(*g, *a), color(*b, *a), (a.clamp(0.0, 1.0) * 255.0).round() as u8]).collect()
    }

    /// Writes a PNG file over white.
    pub fn write_png(&self, to: impl Write) -> Result<(), png::EncodingError> {
        self.write(to, png::ColorType::Rgb, &self.to_srgb())
    }
    /// The same with a transparent background.
    pub fn write_transparent_png(&self, to: impl Write) -> Result<(), png::EncodingError> {
        self.write(to, png::ColorType::Rgba, &self.to_srgb_alpha())
    }

    fn write(&self, to: impl Write, color: png::ColorType, bytes: &[u8]) -> Result<(), png::EncodingError> {
        let mut encoder = png::Encoder::new(to, self.size[0], self.size[1]);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(bytes)?;
        writer.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_colors_are_blended_over_white_and_clipped() {
        let pixels = vec![[0.0; 4], [0.0, 0.0, 0.0, 1.0], [9.0, 0.5, -1.0, 1.0], [0.0, 0.0, 0.0, 0.5]];
        let image = Image { size: [4, 1], pixels };
        assert_eq!(image.to_srgb(), [255, 255, 255, 0, 0, 0, 255, 188, 0, 188, 188, 188]);
        assert_eq!(image.to_srgb_alpha(), [0, 0, 0, 0, 0, 0, 0, 255, 255, 188, 0, 255, 0, 0, 0, 128]);
    }
}
