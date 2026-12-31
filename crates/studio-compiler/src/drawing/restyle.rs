//! Gives strokes another brush or color, and takes a brush from a stroke.

use super::curve::{cubic, split};
use super::NO_ART;
use super::stroke::On;
use crate::ink;
use crate::node::{Action, Changes, Eval, Gesture, Pointer, Preview};
use studio_model::json::Value;
use studio_model::{Art, Record, Stroke};

pub const WHAT: [&str; 3] = ["Brush and color", "Only the brush", "Only the color"];

type P = [f32; 2];

fn distance(p: P, a: P, b: P) -> f32 {
    super::curve::distance(p.map(f64::from), a.map(f64::from), b.map(f64::from)) as f32
}

/// The middle of a stroke, as straight lines that are close to it.
pub fn path(stroke: &Stroke) -> Vec<P> {
    places(stroke).into_iter().map(|p| p.0).collect()
}
/// The same, with half the width.
fn places(stroke: &Stroke) -> Vec<(P, f32)> {
    let half = |w: f32| stroke.pencil.unwrap_or(w) / 2.0;
    let mut out: Vec<(P, f32)> = stroke.points.first().map(|p| (p.path.position, half(p.width))).into_iter().collect();
    for pair in stroke.points.windows(2) {
        let c = cubic(&pair[0], &pair[1]);
        out.extend((1..=12).map(|i| {
            let t = f64::from(i) / 12.0;
            (split(c, t).0[3].map(|n| n as f32), half(pair[0].width + (pair[1].width - pair[0].width) * t as f32))
        }));
    }
    out
}

/// How far a stroke is from a straight move of the pointer. 0 on the stroke.
fn away(stroke: &Stroke, from: P, to: P) -> f32 {
    let places = places(stroke);
    // Looking from both sides finds everything but lines that cross in between,
    // which the caller avoids with short moves.
    places.iter().map(|(p, half)| (distance(*p, from, to) - half).max(0.0)).chain(places.windows(2).map(|w| (distance(to, w[0].0, w[1].0) - w[0].1.min(w[1].1)).max(0.0))).fold(f32::MAX, f32::min)
}

/// The stroke at a point, or else the nearest within reach. The one in front
/// counts first.
pub fn nearest(strokes: &[Stroke], p: P, reach: f32) -> Option<usize> {
    let all = strokes.iter().enumerate().rev().map(|(i, s)| (i, away(s, p, p))).filter(|a| a.1 <= reach);
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// Goes on with the brush of the stroke at the pointer.
pub fn pick(on: On, eval: &Eval, pointer: &Pointer, brush: &'static str) -> Changes {
    if !matches!(pointer.action, Action::Press | Action::DoublePress) {
        return Changes::none();
    }
    if eval.art().is_none() {
        return Changes::say(NO_ART);
    }
    let strokes = on.here(eval);
    let Some(i) = nearest(strokes, pointer.at, 12.0 * eval.unit) else { return Changes::say("There is no stroke here on the selected drawing") };
    let stroke = &strokes[i];
    let mut settings = ink::load(stroke, eval.scale);
    settings.push(("color".into(), stroke.color.write()));
    Changes { settings, tool: Some(Some(brush)), say: Some("The brush is now the one of this stroke".into()), ..Changes::none() }
}

/// The stroke with the brush that is chosen now. Its widths change as much as
/// the size of the brush does.
fn restyled(stroke: &Stroke, eval: &Eval) -> Stroke {
    let values = eval.tool_values();
    let full = eval.tool_number("size", 8.0) * eval.scale;
    let factor = full / ink::full(stroke);
    let mut out = stroke.clone();
    let seed = stroke.brush.iter().find(|(key, _)| key == "seed").and_then(|(_, v)| v.as_int().ok());
    let seed = seed.unwrap_or_else(|| stroke.id.as_str().bytes().fold(7, |n: u32, b| n.wrapping_mul(31).wrapping_add(b.into())));
    out.brush = ink::save(values, full, eval.tool_number("lightest", 10.0) / 100.0, eval.scale, seed);
    match &mut out.pencil {
        Some(width) => *width = full,
        None => out.points.iter_mut().for_each(|p| p.width *= factor),
    }
    // Where it starts along the brush is the stroke's own.
    let start: Option<&(String, Value)> = stroke.brush.iter().find(|(key, _)| key == "start");
    if !out.brush.is_empty() {
        out.brush.extend(start.cloned());
    }
    out
}

pub struct Restyling {
    on: On,
    what: usize,
    reach: f32,
    at: Option<P>,
    strokes: Vec<Stroke>,
    done: Vec<bool>,
    news: bool,
}

impl Restyling {
    pub fn new(on: On, eval: &Eval) -> Restyling {
        let strokes = on.here(eval).to_vec();
        Restyling { on, what: eval.tool_choice("what", &WHAT), reach: 6.0 * eval.unit, at: None, done: vec![false; strokes.len()], strokes, news: false }
    }
    fn art(&self, eval: &Eval) -> Option<Art> {
        self.on.with(eval, self.strokes.clone())
    }
    fn touch(&mut self, eval: &Eval, i: usize) {
        self.done[i] = true;
        let stroke = &mut self.strokes[i];
        if self.what != 2 {
            *stroke = restyled(stroke, eval);
        }
        if self.what != 1 {
            stroke.color = eval.tool_color("color", self.on.color());
        }
        self.news = true;
    }
}

impl Gesture for Restyling {
    fn pen(&mut self, eval: &Eval, pointer: &Pointer) {
        let to = pointer.at;
        let Some(from) = self.at.replace(to) else {
            // A click changes only what is in front.
            if let Some(i) = nearest(&self.strokes, to, self.reach) {
                self.touch(eval, i);
            }
            return;
        };
        let long = (to[0] - from[0]).hypot(to[1] - from[1]);
        if long == 0.0 {
            return;
        }
        let count = (long / self.reach.max(1e-3)).ceil().clamp(1.0, 200.0);
        let place = |i: f32| [0, 1].map(|k| from[k] + (to[k] - from[k]) * i / count);
        for i in 0..self.strokes.len() {
            if !self.done[i] && (0..count as u32).any(|n| away(&self.strokes[i], place(n as f32), place(n as f32 + 1.0)) <= 0.5 * self.reach) {
                self.touch(eval, i);
            }
        }
    }
    fn outside(&mut self) -> bool {
        self.at = None;
        true
    }
    fn preview(&mut self, eval: &Eval) -> Preview {
        let art = if std::mem::take(&mut self.news) { self.art(eval) } else { None };
        Preview { art, ..Preview::default() }
    }
    fn finish(self: Box<Self>, eval: &Eval) -> Changes {
        if !self.done.contains(&true) {
            return Changes::say("There is no stroke here on the selected drawing");
        }
        self.art(eval).map_or(Changes::none(), |art| Changes::draw("Restyle strokes", art))
    }
}
