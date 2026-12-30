//! The program's name, logo and colors. `theme` builds the interface from these.

use eframe::egui::{self, Color32, ColorImage, IconData, Rect, TextureHandle, TextureOptions, Ui, pos2};

pub const NAME: &str = "Taffy";
pub const TAGLINE: &str = "Hand-drawn animation with some stretch.";
pub const STRAWBERRY: Color32 = Color32::from_rgb(255, 115, 151);
pub const WAX_PAPER: Color32 = Color32::from_rgb(255, 241, 244);
pub const LICORICE: Color32 = Color32::from_rgb(34, 26, 32);

fn read(png: &[u8]) -> IconData {
    eframe::icon_data::from_png_bytes(png).expect("the pictures in assets are valid")
}

/// For the window and the taskbar.
pub fn icon() -> IconData {
    read(include_bytes!("../assets/icon.png"))
}

/// The logo in pink, for dark backgrounds.
pub fn logo(ctx: &egui::Context) -> TextureHandle {
    let IconData { rgba, width, height } = read(include_bytes!("../assets/logo-pink.png"));
    let image = ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
    ctx.load_texture("logo", image, TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR })
}

/// The icon, drawn at any size: a pulled piece of taffy, as in assets/icon.svg.
pub fn mark(ui: &Ui, rect: Rect) {
    const STEPS: usize = 48;
    let (painter, size) = (ui.painter(), rect.width());
    painter.rect_filled(rect, size * 0.227, STRAWBERRY);
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        // A curve that eases from one end to the other, thinnest in the middle.
        let x = 0.266 * u.powi(3) + 3.0 * 0.637 * u * u * t + 3.0 * 0.363 * u * t * t + 0.734 * t.powi(3);
        let y = 0.727 * (u.powi(3) + 3.0 * u * u * t) + 0.273 * (3.0 * u * t * t + t.powi(3));
        let radius = 0.037 + 0.107 * (2.0 * t - 1.0).abs().powf(2.2);
        painter.circle_filled(rect.min + size * pos2(x, y).to_vec2(), size * radius, LICORICE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_can_be_read() {
        assert_eq!((icon().width, icon().height), (256, 256));
        let ctx = egui::Context::default();
        assert_eq!(logo(&ctx).size()[0], 960);
    }
}
