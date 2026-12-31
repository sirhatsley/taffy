//! The parts of filling that don't depend on the interface.

use super::curve::{cubic, split};
use super::region;
use std::sync::Arc;
use studio_model::{Art, Cel, Color, Fill, Id, Stroke};

/// Fills the area around a point. Filling the same area again changes its color.
pub fn fill(art: &mut Art, point: [f32; 2], gap: f32, color: Color) -> Result<(), &'static str> {
    if art.lines.is_empty() {
        return Err("There is nothing to fill yet. Draw an outline first, with a Brush or the Line tool");
    }
    let contours = region::find(&art.lines, point, gap)
        .ok_or("This area isn't closed. Try a larger gap size, or close it with the Line tool")?;
    match art.fills.iter_mut().rev().find(|f| region::alike(&f.contours, &contours)) {
        Some(old) => (old.contours, old.color) = (contours, color),
        None => art.fills.push(Fill { id: Id::new("f"), color, contours, extra: vec![] }),
    }
    Ok(())
}

/// Whether boundary lines still have to be generated before filling.
pub fn needs_lines(art: &Art, strokes: &[Stroke]) -> bool {
    !strokes.is_empty() && !art.lines.iter().any(Stroke::is_generated)
}

/// Removes the front fill at a point. Returns whether there was one.
pub fn unfill(art: &mut Art, point: [f32; 2]) -> bool {
    let found = art.fills.iter().rposition(|f| region::covers(&f.contours, point));
    found.map(|i| art.fills.remove(i)).is_some()
}

/// What to show over the picture while filling, in the drawing's own units.
/// Only worked out again when the drawing or the gap size changes.
#[derive(Default)]
pub struct Guides {
    made_for: Option<(Arc<Cel>, f32)>,
    /// Boundary lines, and whether each was generated.
    pub lines: Vec<(Vec<[f32; 2]>, bool)>,
    /// Gaps that will be closed.
    pub gaps: Vec<[[f32; 2]; 2]>,
}

impl Guides {
    pub fn update(&mut self, cel: &Arc<Cel>, gap: f32) {
        if self.made_for.as_ref().is_some_and(|(c, g)| Arc::ptr_eq(c, cel) && *g == gap) {
            return;
        }
        self.made_for = Some((cel.clone(), gap));
        let lines = cel.art.as_ref().map_or(&[][..], |art| &art.lines);
        self.lines = lines.iter().map(|l| (straight(l), l.is_generated())).collect();
        self.gaps = region::gaps(lines, gap);
    }
}

/// Short straight pieces along a line, fine enough to look at.
fn straight(line: &Stroke) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = line.points.first().map(|p| p.path.position).into_iter().collect();
    for pair in line.points.windows(2) {
        let c = cubic(&pair[0], &pair[1]);
        let steps = if pair[0].path.handle_out == [0.0; 2] && pair[1].path.handle_in == [0.0; 2] { 1 } else { 12 };
        out.extend((1..=steps).map(|i| split(c, f64::from(i) / f64::from(steps)).0[3].map(|n| n as f32)));
    }
    out
}
