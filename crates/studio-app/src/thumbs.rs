//! Small pictures of drawings for lists. They only have to be recognized, so
//! they are drawn here instead of with shaders.

use crate::picker::on_screen;
use eframe::egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use std::sync::Arc;
use studio_compiler::{Image, Swatches};
use studio_model::{Art, Cel, Color, PathPoint, Stroke};

/// How wide they are, in pixels. The height follows the page.
const WIDE: usize = 144;
/// How many more pixels are drawn on each side, to smooth edges.
const FINE: usize = 2;
/// The lines between two points of a curve.
const STEPS: usize = 6;

/// A part of the page: its corner, and its width and height.
type Part = [f32; 4];

#[derive(Default)]
pub struct Thumbs {
    made: Vec<Made>,
}

struct Made {
    cel: Arc<Cel>,
    /// The smallest and largest places that are drawn on, if it isn't empty.
    bounds: Option<[f32; 4]>,
    /// What it was made from besides, and the part of the page that it shows.
    picture: Option<(Option<Arc<Image>>, Part, TextureHandle)>,
}

impl Thumbs {
    /// Call when colors have changed.
    pub fn clear(&mut self) {
        self.made.clear();
    }
    /// Draws all of them again, after colors changed. What they showed stays
    /// until then.
    pub fn redraw(&mut self) {
        for (_, part, _) in self.made.iter_mut().filter_map(|m| m.picture.as_mut()) {
            *part = [f32::NAN; 4];
        }
    }
    /// Call once per redraw. Forgets drawings that are gone.
    pub fn tidy(&mut self) {
        self.made.retain(|m| Arc::strong_count(&m.cel) > 1);
    }

    fn find(&mut self, cel: &Arc<Cel>) -> &mut Made {
        let i = self.made.iter().position(|m| Arc::ptr_eq(&m.cel, cel)).unwrap_or_else(|| {
            self.made.push(Made { cel: cel.clone(), bounds: cel.art.as_ref().and_then(bounds), picture: None });
            self.made.len() - 1
        });
        &mut self.made[i]
    }

    /// The part of the page to show for several drawings, so that all of them
    /// have the same place and size. It has the shape of the page.
    pub fn part<'a>(&mut self, cels: impl Iterator<Item = &'a Arc<Cel>>, page: [u32; 2]) -> Part {
        let page = page.map(|n| n.max(1) as f32);
        let mut cels = cels.peekable();
        // Pictures from files can be anywhere.
        let files = |cel: &&Arc<Cel>| cel.art.as_ref().is_some_and(|a| a.all().any(|a| a.picture.is_some()));
        if cels.peek().is_some_and(files) {
            return [0.0, 0.0, page[0], page[1]];
        }
        let all = cels.filter_map(|cel| self.find(cel).bounds).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        let Some([left, top, right, bottom]) = all else { return [0.0, 0.0, page[0], page[1]] };
        // Some room around it, but nothing tiny gets very large.
        let size = (((right - left) / page[0]).max((bottom - top) / page[1]) * 1.15).max(0.1);
        let [width, height] = page.map(|n| n * size);
        [(left + right - width) / 2.0, (top + bottom - height) / 2.0, width, height]
    }

    /// The picture of a drawing. What it showed before has to do if there are no
    /// more new ones `left` for this redraw. `image` is from the file that the
    /// drawing shows, if it has one.
    pub fn get(&mut self, ctx: &Context, cel: &Arc<Cel>, image: Option<Arc<Image>>, part: Part, swatches: &Swatches, left: &mut usize) -> Option<TextureHandle> {
        let made = self.find(cel);
        if made.picture.as_ref().is_none_or(|p| p.1 != part || p.0.as_ref().map(Arc::as_ptr) != image.as_ref().map(Arc::as_ptr))
            && let Some(art) = &cel.art
        {
            if *left == 0 {
                ctx.request_repaint();
            } else {
                *left -= 1;
                let drawn = picture(art, image.as_deref(), part, |c| on_screen(swatches.resolve(c).unwrap_or([1.0, 0.0, 1.0, 1.0])));
                made.picture = Some((image, part, ctx.load_texture("thumbnail", drawn, TextureOptions::LINEAR)));
            }
        }
        made.picture.as_ref().map(|p| p.2.clone())
    }
}

fn bounds(art: &Art) -> Option<[f32; 4]> {
    let strokes = art.all().flat_map(|a| &a.strokes).flat_map(|s| s.points.iter().map(|p| (p.path.position, s.width_at(p) / 2.0)));
    let fills = art.all().flat_map(|a| &a.fills).flat_map(|f| &f.contours).flatten().map(|p| (p.position, 0.0));
    let all = strokes.chain(fills).map(|([x, y], r)| [x - r, y - r, x + r, y + r]);
    all.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// The size of a picture that is this wide.
pub fn height(width: f32, page: [u32; 2]) -> f32 {
    width * page[1] as f32 / page[0].max(1) as f32
}

/// The points of a path, with something that changes along it.
fn flat(points: impl Iterator<Item = (PathPoint, f32)>) -> Vec<([f32; 2], f32)> {
    let points: Vec<_> = points.collect();
    let mut out: Vec<_> = points.first().map(|(p, w)| (p.position, *w)).into_iter().collect();
    for pair in points.windows(2) {
        let ((a, from), (b, to)) = (&pair[0], &pair[1]);
        let c = [0, 1].map(|k| [a.position[k], a.position[k] + a.handle_out[k], b.position[k] + b.handle_in[k], b.position[k]]);
        out.extend((1..=STEPS).map(|i| {
            let t = i as f32 / STEPS as f32;
            let s = 1.0 - t;
            let at = c.map(|c| s * s * s * c[0] + 3.0 * s * s * t * c[1] + 3.0 * s * t * t * c[2] + t * t * t * c[3]);
            (at, s * from + t * to)
        }));
    }
    out
}

struct Canvas {
    size: [usize; 2],
    corner: [f32; 2],
    scale: f32,
    pixels: Vec<Color32>,
}

impl Canvas {
    fn place(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|k| (p[k] - self.corner[k]) * self.scale)
    }
    fn range(&self, from: f32, to: f32, axis: usize) -> std::ops::Range<usize> {
        let end = |n: f32| n.clamp(0.0, self.size[axis] as f32) as usize;
        end(from.floor())..end(to.ceil())
    }
    fn paint(&mut self, x: usize, y: usize, color: Color32) {
        let at = &mut self.pixels[y * self.size[0] + x];
        *at = at.blend(color);
    }

    /// A picture in the middle, as large as there is room for.
    fn image(&mut self, image: &Image) {
        let [wide, tall] = image.size.map(|n| n as f32);
        let scale = (self.size[0] as f32 / wide).min(self.size[1] as f32 / tall);
        let corner = [(self.size[0] as f32 - wide * scale) / 2.0, (self.size[1] as f32 - tall * scale) / 2.0];
        for y in self.range(corner[1], corner[1] + tall * scale, 1) {
            for x in self.range(corner[0], corner[0] + wide * scale, 0) {
                let from = [(x as f32 + 0.5 - corner[0]) / scale, (y as f32 + 0.5 - corner[1]) / scale];
                if from[0] >= 0.0 && from[1] >= 0.0 && from[0] < wide && from[1] < tall {
                    let [r, g, b, a] = image.pixels[from[1] as usize * image.size[0] + from[0] as usize];
                    self.paint(x, y, Color32::from_rgba_unmultiplied(r, g, b, a));
                }
            }
        }
    }

    /// Everything that the contours go around.
    fn fill(&mut self, contours: &[Vec<PathPoint>], color: Color32) {
        let mut edges = vec![];
        for contour in contours {
            let around = contour.iter().chain(contour.first()).map(|p| (*p, 0.0));
            let path: Vec<_> = flat(around).into_iter().map(|p| self.place(p.0)).collect();
            edges.extend(path.windows(2).map(|p| (p[0], p[1])).filter(|(a, b)| a[1] != b[1]));
        }
        for y in 0..self.size[1] {
            let middle = y as f32 + 0.5;
            let crosses = edges.iter().filter(|(a, b)| (a[1] <= middle) != (b[1] <= middle));
            let mut crossings: Vec<(f32, i32)> = crosses.map(|(a, b)| (a[0] + (middle - a[1]) / (b[1] - a[1]) * (b[0] - a[0]), if b[1] > a[1] { 1 } else { -1 })).collect();
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in crossings.windows(2) {
                winding += pair[0].1;
                if winding != 0 {
                    for x in self.range((pair[0].0 - 0.5).ceil(), (pair[1].0 - 0.5).ceil(), 0) {
                        self.paint(x, y, color);
                    }
                }
            }
        }
    }

    fn stroke(&mut self, stroke: &Stroke, color: Color32) {
        let mut path = flat(stroke.points.iter().map(|p| (p.path, stroke.width_at(p))));
        path.extend(path.first().copied().filter(|_| path.len() == 1));
        // Each pixel gets the color once, so that a stroke can be see-through.
        let mut done = vec![false; self.pixels.len()];
        for pair in path.windows(2) {
            let [(a, from), (b, to)] = [0, 1].map(|i| (self.place(pair[i].0), (pair[i].1 * self.scale / 2.0).max(0.6)));
            let most = from.max(to);
            let along = [b[0] - a[0], b[1] - a[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            for y in self.range(a[1].min(b[1]) - most, a[1].max(b[1]) + most, 1) {
                for x in self.range(a[0].min(b[0]) - most, a[0].max(b[0]) + most, 0) {
                    let p = [x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]];
                    let t = if length > 0.0 { ((p[0] * along[0] + p[1] * along[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
                    let away = [p[0] - t * along[0], p[1] - t * along[1]];
                    let done = &mut done[y * self.size[0] + x];
                    if !*done && away[0].hypot(away[1]) <= from + t * (to - from) {
                        *done = true;
                        self.paint(x, y, color);
                    }
                }
            }
        }
    }
}

fn picture(art: &Art, file: Option<&Image>, part: Part, color: impl Fn(&Color) -> Color32) -> ColorImage {
    let tall = (WIDE as f32 * part[3] / part[2]).round().clamp(1.0, 1000.0) as usize;
    let size = [WIDE * FINE, tall * FINE];
    let mut canvas = Canvas { size, corner: [part[0], part[1]], scale: size[0] as f32 / part[2], pixels: vec![Color32::TRANSPARENT; size[0] * size[1]] };
    if let Some(file) = file {
        canvas.image(file);
    }
    for fill in art.all().flat_map(|a| &a.fills) {
        canvas.fill(&fill.contours, color(&fill.color));
    }
    // The strokes of the first Brush come last, so that they are in front.
    for stroke in art.more.values().chain([art]).flat_map(|a| &a.strokes) {
        canvas.stroke(stroke, color(&stroke.color));
    }
    let small = |i: usize| {
        let (x, y) = (i % WIDE * FINE, i / WIDE * FINE);
        let mut sum = [0u32; 4];
        for (dx, dy) in (0..FINE * FINE).map(|i| (i % FINE, i / FINE)) {
            let all = canvas.pixels[(y + dy) * size[0] + x + dx].to_array();
            sum = std::array::from_fn(|k| sum[k] + u32::from(all[k]));
        }
        let [r, g, b, a] = sum.map(|n| (n / (FINE * FINE) as u32) as u8);
        Color32::from_rgba_premultiplied(r, g, b, a)
    };
    ColorImage::new([WIDE, tall], (0..WIDE * tall).map(small).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Fill, Id, StrokePoint};

    #[test]
    fn drawings_have_their_fills_with_holes_under_their_strokes() {
        let point = |x: f32, y: f32| PathPoint { position: [x, y], handle_in: [0.0; 2], handle_out: [0.0; 2] };
        let square = |from: f32, to: f32| vec![point(from, from), point(to, from), point(to, to), point(from, to)];
        let hole: Vec<_> = square(40.0, 60.0).into_iter().rev().collect();
        let (red, blue) = (studio_compiler::color::fixed([1.0, 0.0, 0.0, 1.0]), studio_compiler::color::fixed([0.0, 0.0, 1.0, 1.0]));
        let fill = Fill { id: Id::new("f"), color: red, contours: vec![square(20.0, 80.0), hole], extra: vec![] };
        let points = [point(0.0, 90.0), point(100.0, 90.0)].map(|path| StrokePoint { path, width: 10.0 }).to_vec();
        let stroke = Stroke { id: Id::new("s"), color: blue.clone(), points, pencil: None, brush: vec![], extra: vec![] };
        let art = Art { fills: vec![fill], strokes: vec![stroke], ..Art::default() };
        let image = picture(&art, None, [0.0, 0.0, 100.0, 100.0], |c| if *c == blue { Color32::BLUE } else { Color32::RED });
        assert_eq!(image.resolution(), [144, 144]);
        let at = |x: f32, y: f32| image.pixels()[(y * 1.44) as usize * 144 + (x * 1.44) as usize];
        assert_eq!([at(30.0, 30.0), at(50.0, 50.0), at(10.0, 30.0)], [Color32::RED, Color32::TRANSPARENT, Color32::TRANSPARENT]);
        assert_eq!(bounds(&art), Some([-5.0, 20.0, 105.0, 95.0]));
        assert_eq!([at(50.0, 90.0), at(50.0, 83.0), at(50.0, 97.0)], [Color32::BLUE, Color32::TRANSPARENT, Color32::TRANSPARENT]);
    }
}
