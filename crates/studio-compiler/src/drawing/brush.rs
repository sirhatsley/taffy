//! Turns pen input into strokes.

use super::fit::{Sample, fit};
use studio_model::StrokePoint;

pub struct Brush {
    /// The width at full pressure, in scene units.
    pub size: f32,
    /// The width at the lightest touch, as a part of `size`.
    pub lightest: f32,
}

/// Turns pen input into a stroke. `scale` is how much larger things are in the
/// drawing than in the picture.
pub fn shape(points: &[([f32; 2], Option<f32>)], brush: &Brush, scale: f32, tolerance: f32) -> Vec<StrokePoint> {
    // A pen reports no pressure when it is zero. A mouse never reports any.
    let missing = if points.iter().any(|p| p.1.is_some()) { 0.0 } else { 1.0 };
    let mut pressures: Vec<f32> = points.iter().map(|p| p.1.unwrap_or(missing)).collect();
    let mut positions: Vec<[f32; 2]> = points.iter().map(|p| p.0).collect();
    // Light smoothing takes out the pen's own noise.
    for _ in 0..3 {
        smooth(&mut pressures, |a, b, c| (a + 2.0 * b + c) / 4.0);
    }
    smooth(&mut positions, |a, b, c| [0, 1].map(|i| (a[i] + 2.0 * b[i] + c[i]) / 4.0));
    let width = |p: f32| brush.size * scale * (brush.lightest + (1.0 - brush.lightest) * p);
    let samples = positions.into_iter().zip(pressures);
    let samples: Vec<Sample> = samples.map(|(position, p)| Sample { position, width: width(p) }).collect();
    fit(&samples, tolerance)
}

/// Replaces each value but the first and last, using its neighbours.
fn smooth<T: Copy>(values: &mut [T], mix: impl Fn(T, T, T) -> T) {
    let Some(mut before) = values.first().copied() else { return };
    for i in 1..values.len().max(2) - 1 {
        let now = values[i];
        values[i] = mix(before, now, values[i + 1]);
        before = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brush() -> Brush {
        Brush { size: 10.0, lightest: 0.2 }
    }

    #[test]
    fn pressure_sets_the_width_and_a_mouse_draws_at_full_width() {
        let line = |pressure: fn(i32) -> Option<f32>| -> Vec<_> {
            (0..100).map(|i| ([i as f32 * 3.0, 0.0], pressure(i))).collect()
        };
        let widths = |points: &[_]| -> Vec<f32> { shape(points, &brush(), 1.0, 0.3).iter().map(|p| p.width).collect() };
        assert_eq!(widths(&line(|_| None)), [10.0, 10.0]);
        // Pressing harder along the way. The first sample has no pressure yet.
        let pen = widths(&line(|i| (i > 0).then_some(i as f32 / 99.0)));
        assert!(pen.is_sorted() && pen[0] == 2.0 && *pen.last().unwrap() == 10.0, "{pen:?}");
        // The same stroke in a drawing that is shown at half its size.
        assert_eq!(shape(&line(|_| None), &brush(), 2.0, 0.6)[0].width, 20.0);
    }

    #[test]
    fn a_tap_makes_a_dot() {
        let tap = [([5.0, 5.0], None), ([5.0, 5.0], Some(0.5)), ([5.0, 5.0], None)];
        let dot = shape(&tap, &brush(), 1.0, 0.3);
        assert!(dot.len() == 1 && dot[0].width > 2.0, "{dot:?}");
    }

    #[test]
    fn smoothing_leaves_the_ends_alone() {
        for n in 0..4 {
            let mut v: Vec<f32> = (0..n).map(|i| (i * i) as f32).collect();
            let ends = (v.first().copied(), v.last().copied());
            smooth(&mut v, |a, b, c| (a + 2.0 * b + c) / 4.0);
            assert_eq!((v.first().copied(), v.last().copied()), ends);
        }
    }
}
