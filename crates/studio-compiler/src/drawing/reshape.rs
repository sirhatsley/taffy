//! Changes strokes that are there already with a brush: where they go, how
//! smooth they are, and how wide.

use super::brush::{Sample, resample};
use super::curve::{cubic, split};
use super::fit::fit;
use super::stroke::On;
use super::tolerance;
use crate::node::{Changes, Eval, Gesture, Pointer, Preview};
use studio_model::{Art, Stroke};

pub const HOW: [&str; 4] = ["Push", "Smooth", "Thicken", "Thin"];

type P = [f32; 2];

fn distance(a: P, b: P) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

struct Target {
    stroke: Stroke,
    /// `[left, top, right, bottom]`
    bounds: [f32; 4],
    /// Places along the stroke that are close together. Made when the brush first
    /// comes near.
    samples: Vec<Sample>,
    /// The stroke from the samples, if they have changed.
    now: Option<Stroke>,
    /// Whether the samples have changed since then.
    stale: bool,
}

pub struct Reshaping {
    on: On,
    how: usize,
    radius: f32,
    strength: f32,
    /// The least distance between samples.
    fine: f32,
    at: Option<P>,
    strokes: Vec<Target>,
}

fn samples(stroke: &Stroke, step: f32) -> Vec<Sample> {
    let mut out: Vec<Sample> = stroke.points.first().map(|p| Sample { position: p.path.position, width: p.width }).into_iter().collect();
    for pair in stroke.points.windows(2) {
        let c = cubic(&pair[0], &pair[1]);
        out.extend((1..=32).map(|i| {
            let t = f64::from(i) / 32.0;
            Sample { position: split(c, t).0[3].map(|n| n as f32), width: pair[0].width + (pair[1].width - pair[0].width) * t as f32 }
        }));
    }
    if out.len() < 2 { out } else { resample(&out, step) }
}

impl Reshaping {
    pub fn new(on: On, eval: &Eval) -> Reshaping {
        let target = |stroke: &Stroke| {
            let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for p in &stroke.points {
                for h in [[0.0; 2], p.path.handle_in, p.path.handle_out] {
                    let [x, y] = [p.path.position[0] + h[0], p.path.position[1] + h[1]];
                    bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
                }
            }
            Target { stroke: stroke.clone(), bounds, samples: vec![], now: None, stale: false }
        };
        let radius = eval.tool_number("reach", 60.0) / 2.0 * eval.scale;
        Reshaping {
            on,
            how: eval.tool_choice("how", &HOW),
            radius: radius.max(1e-3),
            strength: eval.tool_number("strength", 50.0) / 100.0,
            fine: tolerance(eval) * 2.0,
            at: None,
            strokes: on.here(eval).iter().map(target).collect(),
        }
    }

    /// One short move of the brush.
    fn step(&mut self, from: P, to: P, pressure: f32) {
        let (radius, how) = (self.radius, self.how);
        let moved = [to[0] - from[0], to[1] - from[1]];
        // A brush that rests still does something, but less.
        let much = self.strength * pressure * (0.08 + (distance(from, to) / radius).min(1.0));
        for target in &mut self.strokes {
            let [left, top, right, bottom] = target.bounds;
            if to[0] < left - radius || to[0] > right + radius || to[1] < top - radius || to[1] > bottom + radius {
                continue;
            }
            if target.samples.is_empty() {
                target.samples = samples(&target.stroke, (radius / 12.0).max(self.fine));
            }
            let weight = |s: &Sample| {
                let t = distance(s.position, to) / radius;
                if t < 1.0 { (1.0 - t * t) * (1.0 - t * t) } else { 0.0 }
            };
            let weights: Vec<f32> = target.samples.iter().map(weight).collect();
            if weights.iter().all(|w| *w == 0.0) {
                continue;
            }
            target.stale = true;
            let last = target.samples.len() - 1;
            match how {
                0 => {
                    // At full strength, what is in the middle stays under the pen.
                    let part = self.strength.sqrt() * pressure;
                    for (s, w) in target.samples.iter_mut().zip(weights) {
                        s.position = [0, 1].map(|k| s.position[k] + moved[k] * w * part);
                        let [x, y] = s.position;
                        target.bounds = [target.bounds[0].min(x), target.bounds[1].min(y), target.bounds[2].max(x), target.bounds[3].max(y)];
                    }
                }
                1 => {
                    for _ in 0..4 {
                        let old = target.samples.clone();
                        for i in 1..last.max(1) {
                            let n = 3.min(i).min(last - i);
                            let w = (weights[i] * much * 2.0).min(1.0);
                            let mean = |f: fn(&Sample) -> f32| old[i - n..=i + n].iter().map(f).sum::<f32>() / (2 * n + 1) as f32;
                            let to = [mean(|s| s.position[0]), mean(|s| s.position[1]), mean(|s| s.width)];
                            let s = &mut target.samples[i];
                            s.position = [0, 1].map(|k| s.position[k] + (to[k] - s.position[k]) * w);
                            s.width += (to[2] - s.width) * w;
                        }
                    }
                }
                _ => {
                    let most = if target.stroke.pencil.is_some() { 1.0 } else { f32::MAX };
                    let factor = |w: f32| if how == 2 { 1.0 + 0.5 * much * w } else { 1.0 / (1.0 + 0.5 * much * w) };
                    // Something without any width could never get wider.
                    let least = if how == 2 { self.fine * 0.2 } else { 0.0 };
                    for (s, w) in target.samples.iter_mut().zip(weights) {
                        s.width = (s.width.max(least * w) * factor(w)).min(most);
                    }
                }
            }
        }
    }

    /// Turns samples that have changed back into strokes. Returns whether there
    /// were any.
    fn refit(&mut self, tolerance: f32) -> bool {
        let mut any = false;
        for target in self.strokes.iter_mut().filter(|t| t.stale) {
            (target.stale, any) = (false, true);
            // An opacity is fitted as if it was a width. See `drawn` in `stroke.rs`.
            let most = if target.stroke.pencil.is_some() { 100.0 * tolerance } else { 1.0 };
            let samples: Vec<Sample> = target.samples.iter().map(|s| Sample { width: s.width * most, ..*s }).collect();
            let mut points = fit(&samples, tolerance);
            points.iter_mut().for_each(|p| p.width /= most);
            target.now = Some(Stroke { points, ..target.stroke.clone() });
        }
        any
    }

    fn art(&self, eval: &Eval) -> Option<Art> {
        self.on.with(eval, self.strokes.iter().map(|t| t.now.as_ref().unwrap_or(&t.stroke).clone()).collect())
    }
}

impl Gesture for Reshaping {
    fn pen(&mut self, _eval: &Eval, pointer: &Pointer) {
        let to = pointer.at;
        let from = self.at.replace(to).unwrap_or(to);
        // Long moves are done in pieces, so that nothing is skipped.
        let count = (distance(from, to) / (self.radius / 4.0)).ceil().clamp(1.0, 64.0);
        let place = |i: f32| [0, 1].map(|k| from[k] + (to[k] - from[k]) * i / count);
        for i in 0..count as u32 {
            self.step(place(i as f32), place(i as f32 + 1.0), pointer.pressure.unwrap_or(1.0));
        }
    }
    fn outside(&mut self) -> bool {
        self.at = None;
        true
    }
    fn preview(&mut self, eval: &Eval) -> Preview {
        let art = if self.refit(tolerance(eval)) { self.art(eval) } else { None };
        Preview { art, ..Preview::default() }
    }
    fn finish(mut self: Box<Self>, eval: &Eval) -> Changes {
        self.refit(tolerance(eval));
        if self.strokes.iter().all(|t| t.now.is_none()) {
            return Changes::say("There are no strokes here on the selected drawing");
        }
        let label = ["Push strokes", "Smooth strokes", "Thicken strokes", "Thin strokes"][self.how];
        self.art(eval).map_or(Changes::none(), |art| Changes::draw(label, art))
    }
}
