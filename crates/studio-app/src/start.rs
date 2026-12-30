//! What moves on the start screen: pieces of taffy, shaped like the one in the
//! icon, that are pulled, twirled, hang from the top and walk along the bottom.
//! Each has a loop of its own. The logo is just as soft.

use crate::brand::{self, STRAWBERRY, WAX_PAPER};
use eframe::egui::{self, Color32, Mesh, Painter, Pos2, Rect, Sense, Shape, TextureHandle, Ui, Vec2, pos2, vec2};
use std::f32::consts::TAU;

/// Pink in the shade, for what is far away.
const PLUM: Color32 = Color32::from_rgb(70, 40, 56);
const GROUND: Color32 = Color32::from_rgb(98, 50, 72);
const RASPBERRY: Color32 = Color32::from_rgb(200, 84, 120);
/// Warmer than the panels, to be inviting.
const BACK: Color32 = Color32::from_rgb(50, 30, 41);

#[derive(Default)]
pub struct Start {
    /// Loaded when it first shows.
    logo: Option<TextureHandle>,
    /// Seconds that this has been moving. It doesn't run on while the program
    /// waits for something, so that nothing jumps.
    clock: f64,
}

impl Start {
    /// The moving background. It stays out of the way of `busy`,
    /// where the text and the buttons are.
    pub fn background(&mut self, ui: &Ui, busy: Rect) {
        self.clock += f64::from(ui.input(|i| i.stable_dt).min(0.1));
        ui.ctx().request_repaint();
        let area = ui.max_rect();
        let painter = ui.painter_at(area);
        let scale = (area.width() / 1280.0).min(area.height() / 860.0).clamp(0.45, 1.6);
        let at = |x: f32, y: f32| area.min + area.size() * vec2(x, y);

        painter.rect_filled(area, 0.0, BACK);

        // Far away, large and slow.
        for (x, y, size, angle, every, offset) in [(0.1, 0.62, 640.0, -0.25, 11.0, 0.0), (0.93, 0.36, 720.0, 0.2, 13.0, 0.45)] {
            mark(at(x, y), size * scale, angle, 1.0 + 0.4 * (pull(self.turn(every, offset)) - 1.0)).paint(&painter, PLUM);
        }
        ground(&painter, area, scale);

        let side = busy.left() - area.left();
        if side > 190.0 * scale {
            for (x, length, size, color, every, offset) in [(0.3, 250.0, 25.0, RASPBERRY, 7.0, 0.0), (0.72, 130.0, 19.0, STRAWBERRY, 5.5, 0.6)] {
                hanging(pos2(area.left() + side * x, area.top()), length * scale, size * scale, self.turn(every, offset)).paint(&painter, color);
            }
            for (x, length, size, color, every, offset) in [(0.25, 110.0, 17.0, WAX_PAPER, 6.0, 0.3), (0.66, 210.0, 28.0, RASPBERRY, 8.0, 0.75)] {
                hanging(pos2(busy.right() + side * x, area.top()), length * scale, size * scale, self.turn(every, offset)).paint(&painter, color);
            }
            let u = self.turn(6.0, 0.2);
            mark(pos2(area.left() + side * 0.55, at(0.0, 0.58).y), 190.0 * scale, 0.0, pull(u)).paint(&painter, STRAWBERRY);
            let (angle, stretch) = twirl(self.turn(4.5, 0.0));
            mark(pos2(busy.right() + side * 0.5, at(0.0, 0.55).y), 165.0 * scale, angle, stretch).paint(&painter, STRAWBERRY);
        }
        for (stride, every, start, color) in [(78.0, 1.15, 3.0, STRAWBERRY), (46.0, 0.85, 1.0, WAX_PAPER), (62.0, 1.0, 12.0, RASPBERRY)] {
            let stride: f32 = stride * scale;
            // The highest that it reaches.
            if busy.bottom() < area.bottom() - (75.0 * scale + 1.8 * stride) {
                walker(area, scale, stride, self.clock / every + start).paint(&painter, color);
            }
        }
    }

    /// The logo, with a hop that runs through its letters.
    pub fn logo(&mut self, ui: &mut Ui, height: f32) {
        const COLUMNS: u32 = 48;
        const ROWS: u32 = 8;
        let u = self.turn(4.0, 0.7);
        let time = (self.clock % 6.0) as f32 / 6.0 * TAU;
        let logo = self.logo.get_or_insert_with(|| brand::logo(ui.ctx()));
        let size = logo.resolution_vec2() * (height / logo.resolution_vec2().y);
        let (rect, image) = ui.allocate_exact_size(size, Sense::hover());
        image.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, brand::NAME));
        let mut mesh = Mesh::with_texture(logo.id());
        for row in 0..=ROWS {
            for column in 0..=COLUMNS {
                let uv = pos2(column as f32 / COLUMNS as f32, row as f32 / ROWS as f32);
                // Up and stretched, then flat, then at rest, one letter after another.
                let late = (u * 2.6 - uv.x * 0.8).clamp(0.0, 1.0);
                let hop = (late * TAU * 1.5).sin() * (1.0 - late).powi(2);
                let sway = 0.012 * (time + uv.x * 5.0).sin();
                let y = 1.0 - (1.0 - uv.y) * (1.0 + 0.2 * hop) - 0.05 * hop.max(0.0) + sway;
                mesh.vertices.push(egui::epaint::Vertex { pos: rect.min + size * vec2(uv.x, y), uv, color: Color32::WHITE });
            }
        }
        quads(&mut mesh, COLUMNS + 1, ROWS + 1);
        ui.painter().add(Shape::mesh(mesh));
    }

    /// How far a loop of so many seconds is, from 0 to 1.
    fn turn(&self, every: f64, offset: f64) -> f32 {
        (self.clock / every + offset).fract() as f32
    }
}

/// Fills a mesh whose corners were added row by row.
fn quads(mesh: &mut Mesh, columns: u32, rows: u32) {
    for row in 0..rows - 1 {
        for i in row * columns..(row + 1) * columns - 1 {
            mesh.add_triangle(i, i + 1, i + columns);
            mesh.add_triangle(i + 1, i + columns, i + columns + 1);
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How long a piece is that is pushed together, pulled out and let go.
fn pull(u: f32) -> f32 {
    const LET_GO: f32 = 0.55;
    if u < 0.12 {
        1.0 - 0.12 * smooth(u / 0.12)
    } else if u < LET_GO {
        0.88 + 0.87 * smooth((u - 0.12) / (LET_GO - 0.12))
    } else {
        let after = (u - LET_GO) / (1.0 - LET_GO);
        1.0 + 0.75 * (-7.0 * after).exp() * (20.0 * after).cos()
    }
}

/// The angle and the length of a piece that winds up, spins and settles.
fn twirl(u: f32) -> (f32, f32) {
    let wind = 0.45 * (smooth(u / 0.2) - smooth((u - 0.2) / 0.12));
    let after = ((u - 0.62) / 0.38).max(0.0);
    let settle = if after > 0.0 { 0.35 * (-6.0 * after).exp() * (16.0 * after).sin() } else { 0.0 };
    let spin = smooth((u - 0.2) / 0.42);
    (2.0 * TAU * spin - wind + settle, 1.0 + 1.6 * spin * (1.0 - spin) - 0.15 * wind)
}

/// Two round ends and what is stretched between them.
struct Piece {
    /// A Bézier curve through the middle.
    curve: [Pos2; 4],
    ends: [f32; 2],
    neck: f32,
}

impl Piece {
    fn paint(&self, painter: &Painter, color: Color32) {
        const STEPS: u32 = 56;
        let [a, b, c, d] = self.curve.map(Pos2::to_vec2);
        let soft = 0.5 / painter.ctx().pixels_per_point();
        let middle = |t: f32| {
            let u = 1.0 - t;
            (a * u * u * u + b * 3.0 * u * u * t + c * 3.0 * u * t * t + d * t * t * t).to_pos2()
        };
        let radius = |t: f32| {
            let end = self.ends[usize::from(t > 0.5)];
            self.neck + (end - self.neck) * (2.0 * t - 1.0).abs().powf(2.2)
        };
        let mut mesh = Mesh::default();
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let (from, to) = ((t - 0.004).max(0.0), (t + 0.004).min(1.0));
            let step = middle(to) - middle(from);
            let along = step.normalized();
            // Where circles of a changing size touch their outline.
            let slope = ((radius(to) - radius(from)) / step.length().max(0.001)).clamp(-0.95, 0.95);
            let across = along.rot90() * (1.0 - slope * slope).sqrt();
            let (p, r) = (middle(t), radius(t));
            let (left, right) = (across - along * slope, -across - along * slope);
            mesh.colored_vertex(p + left * (r + soft), Color32::TRANSPARENT);
            mesh.colored_vertex(p + left * (r - soft), color);
            mesh.colored_vertex(p + right * (r - soft), color);
            mesh.colored_vertex(p + right * (r + soft), Color32::TRANSPARENT);
        }
        quads(&mut mesh, 4, STEPS + 1);
        painter.add(Shape::mesh(mesh));
        painter.circle_filled(self.curve[0], self.ends[0], color);
        painter.circle_filled(self.curve[3], self.ends[1], color);
    }
}

/// The piece in the icon, turned and pulled from end to end.
fn mark(center: Pos2, size: f32, angle: f32, stretch: f32) -> Piece {
    let turn = egui::emath::Rot2::from_angle(angle);
    let end = vec2(0.234, -0.227);
    let handle = vec2(-0.371, 0.0);
    let point = |v: Vec2| center + turn * (v * size);
    let thin = stretch.max(0.5).powf(-1.5);
    Piece {
        curve: [point(-end * stretch), point(-end * stretch - handle), point(end * stretch + handle), point(end * stretch)],
        ends: [0.144 * size * thin.powf(0.25); 2],
        neck: 0.037 * size * thin,
    }
}

/// A drop that sinks from the top and springs back.
fn hanging(top: Pos2, length: f32, size: f32, u: f32) -> Piece {
    let stretch = pull(u);
    let sway = 0.1 * length * (u * TAU).sin();
    let drop = top + vec2(sway, length * stretch);
    Piece {
        curve: [top - vec2(0.0, size), top + vec2(0.0, 0.4 * length), drop - vec2(sway, 0.4 * length), drop],
        ends: [size * 1.7, size * stretch.powf(-0.3)],
        neck: size * 0.26 * stretch.powf(-1.2),
    }
}

/// How high the hills are.
fn hill(area: Rect, scale: f32, x: f32) -> f32 {
    let x = (x - area.center().x) / scale;
    area.bottom() - scale * (52.0 + 14.0 * (x / 170.0).sin() + 9.0 * (x / 97.0 + 1.0).sin())
}

fn ground(painter: &Painter, area: Rect, scale: f32) {
    const STEPS: u32 = 120;
    let soft = 0.5 / painter.ctx().pixels_per_point();
    let mut mesh = Mesh::default();
    for i in 0..=STEPS {
        let x = area.left() + area.width() * i as f32 / STEPS as f32;
        let y = hill(area, scale, x);
        mesh.colored_vertex(pos2(x, y - soft), Color32::TRANSPARENT);
        mesh.colored_vertex(pos2(x, y + soft), GROUND);
        mesh.colored_vertex(pos2(x, area.bottom()), GROUND);
    }
    quads(&mut mesh, 3, STEPS + 1);
    painter.add(Shape::mesh(mesh));
}

/// A piece that walks over the hills end over end, as a spring goes down the
/// stairs. It has taken so many steps.
fn walker(area: Rect, scale: f32, stride: f32, steps: f64) -> Piece {
    const REST: f32 = 0.3;
    let size = stride * 0.3;
    // Out of sight on both sides before it starts again.
    let around = (area.width() / stride).ceil() as i64 + 6;
    let foot = |n: i64| {
        let x = area.left() + (n as f32 - 3.0) * stride;
        pos2(x, hill(area, scale, x) - size * 0.9)
    };
    let n = steps.floor() as i64 % around;
    let u = steps.fract() as f32;
    let over = smooth((u - REST) / (1.0 - REST));
    let (back, stand, front) = (foot(n - 1), foot(n), foot(n + 1));

    // One end stays, the other goes over it from behind.
    let flat = back + (front - back) * ((1.0 - (over * TAU / 2.0).cos()) / 2.0);
    let high = (over * TAU / 2.0).sin();
    let end = flat - vec2(0.0, 1.35 * stride * high);
    // It still shakes from landing, then crouches before the next step.
    let rested = (u / REST).min(1.0);
    let shake = 0.6 * (1.0 - rested).powi(2) * (rested * TAU).sin() + 0.2 * smooth(u / REST) * (1.0 - smooth((u - REST) / 0.2));
    let bow = stride * (0.95 - shake * 0.9) * (1.0 - 0.45 * high);
    let (sin, cos) = (over * TAU).sin_cos();
    Piece {
        curve: [stand, stand - vec2(0.0, bow), end + vec2(sin, -cos) * bow, end],
        ends: [size, size * (1.0 - 0.1 * high)],
        neck: size * (0.5 - 0.2 * high),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { min: Pos2::ZERO, max: pos2(1280.0, 830.0) };

    #[test]
    fn loops_end_where_they_begin() {
        assert!((pull(0.0) - pull(1.0)).abs() < 0.01);
        let ((from, short), (to, long)) = (twirl(0.0), twirl(1.0));
        assert!((to - from - 2.0 * TAU).abs() < 0.01 && (long - short).abs() < 0.01, "{from} {to} {short} {long}");
    }

    #[test]
    fn nothing_jumps() {
        for i in 0..2000 {
            let (u, next) = (i as f32 / 2000.0, (i + 1) as f32 / 2000.0);
            assert!((pull(u) - pull(next)).abs() < 0.03, "pull at {u}");
            assert!((twirl(u).0 - twirl(next).0).abs() < 0.06, "twirl at {u}");
        }
        // After a step, the other end is the one that stays.
        let (before, after) = (walker(AREA, 1.0, 60.0, 7.9999), walker(AREA, 1.0, 60.0, 8.0));
        for (a, b) in [(0, 3), (1, 2), (2, 1), (3, 0)] {
            assert!(before.curve[a].distance(after.curve[b]) < 0.5, "{:?} {:?}", before.curve, after.curve);
        }
    }

    #[test]
    fn walkers_turn_around_out_of_sight() {
        for steps in [0.0, 27.99] {
            let piece = walker(AREA, 1.0, 60.0, steps);
            assert!(piece.curve.iter().all(|p| p.x < -20.0 || p.x > AREA.right() + 20.0), "{:?}", piece.curve);
        }
    }
}
