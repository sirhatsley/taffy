//! The background of the start screen: layers of color that roll slowly, like
//! folded taffy.

use crate::brand::STRAWBERRY;
use eframe::egui::{Color32, Mesh, Rect, Shape, Ui, pos2};
use std::f32::consts::TAU;

/// Warmer than the panels, to be inviting.
const BACK: Color32 = Color32::from_rgb(42, 29, 38);
/// How pink each layer is, from the back to the front.
const LAYERS: [f32; 5] = [0.08, 0.17, 0.3, 0.52, 0.9];
/// Seconds until everything is back where it was.
const LOOP: f64 = 48.0;

#[derive(Default)]
pub struct Start {
    /// Seconds into the loop. It doesn't run on while the program waits for
    /// something, so that nothing jumps.
    clock: f64,
}

impl Start {
    pub fn background(&mut self, ui: &Ui) {
        self.clock = (self.clock + f64::from(ui.input(|i| i.stable_dt).min(0.1))) % LOOP;
        ui.ctx().request_repaint();
        let area = ui.max_rect();
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, BACK);
        let soft = 0.5 / ui.ctx().pixels_per_point();
        for (i, pink) in LAYERS.into_iter().enumerate() {
            painter.add(Shape::mesh(layer(area, i, self.clock as f32, BACK.lerp_to_gamma(STRAWBERRY, pink), soft)));
        }
    }
}

/// The top of a layer.
fn top(area: Rect, layer: usize, time: f32, x: f32) -> f32 {
    let scale = area.height() / 860.0;
    let (i, x) = (layer as f32, (x - area.left()) / scale);
    // Neighbors roll in opposite directions.
    let way = if layer % 2 == 0 { -1.0 } else { 1.0 };
    let wide = 34.0 * (x / 250.0 + i * 1.7 + way * time * TAU / 16.0).sin();
    let small = 16.0 * (x / 130.0 + i * 2.3 + time * TAU / 24.0).sin();
    area.top() + scale * (470.0 + 88.0 * i + wide + small)
}

/// Everything under the top of a layer, with an edge that is a pixel soft.
fn layer(area: Rect, layer: usize, time: f32, color: Color32, soft: f32) -> Mesh {
    let steps = (area.width() / 8.0).ceil().max(1.0) as u32;
    let mut mesh = Mesh::default();
    for step in 0..=steps {
        let x = area.left() + area.width() * step as f32 / steps as f32;
        let y = top(area, layer, time, x);
        mesh.colored_vertex(pos2(x, y - soft), Color32::TRANSPARENT);
        mesh.colored_vertex(pos2(x, y + soft), color);
        mesh.colored_vertex(pos2(x, area.bottom().max(y + soft)), color);
        if step > 0 {
            let i = 3 * step;
            for i in [i, i + 1] {
                mesh.add_triangle(i - 3, i - 2, i);
                mesh.add_triangle(i - 2, i, i + 1);
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Pos2;

    #[test]
    fn the_loop_ends_where_it_begins() {
        let area = Rect::from_min_max(Pos2::ZERO, pos2(1280.0, 830.0));
        for i in 0..LAYERS.len() {
            for x in [0.0, 400.0, 1280.0] {
                assert!((top(area, i, 0.0, x) - top(area, i, LOOP as f32, x)).abs() < 0.01, "layer {i} at {x}");
            }
        }
    }
}
