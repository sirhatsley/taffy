//! Turns pen input into strokes.

pub use super::fit::Sample;
use super::fit::fit;
use studio_model::StrokePoint;

pub struct Brush {
    /// The width at full pressure, in scene units.
    pub size: f32,
    /// The width at the lightest touch, as a part of `size`.
    pub lightest: f32,
    /// How pressure is felt. Above 0, it takes more of it, and below 0 less.
    pub feel: f32,
    /// How much wider a fast stroke is, from -1 to 1.
    pub speed: f32,
    /// How far around each place the path is evened out.
    pub smoothing: f32,
    /// How long the string is that the pen pulls the brush with.
    pub string: f32,
    /// Over which part of its length a stroke gets wider at the start, and
    /// thinner at the end.
    pub taper: [f32; 2],
    /// Goes straight from the first to the last place.
    pub straight: bool,
    /// The distance that counts as slow or fast, which is that of a pixel.
    pub pixel: f32,
}

type P = [f32; 2];

fn between(a: P, b: P, t: f32) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
fn distance(a: P, b: P) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

impl Brush {
    pub fn plain(size: f32, lightest: f32) -> Brush {
        Brush { size, lightest, feel: 0.0, speed: 0.0, smoothing: 0.0, string: 0.0, taper: [0.0; 2], straight: false, pixel: 1.0 }
    }
}

/// Turns pen input into a stroke. `scale` is how much larger things are in the
/// drawing than in the picture. Other distances of the brush are those of the
/// drawing already.
pub fn shape(points: &[(P, Option<f32>)], brush: &Brush, scale: f32, tolerance: f32) -> Vec<StrokePoint> {
    // A pen reports no pressure when it is zero. A mouse never reports any.
    let missing = if points.iter().any(|p| p.1.is_some()) { 0.0 } else { 1.0 };
    let mut pressures: Vec<f32> = points.iter().map(|p| p.1.unwrap_or(missing)).collect();
    let mut positions: Vec<P> = points.iter().map(|p| p.0).collect();
    // Light smoothing takes out the pen's own noise.
    for _ in 0..3 {
        smooth(&mut pressures, |a, b, c| (a + 2.0 * b + c) / 4.0);
    }
    smooth(&mut positions, |a, b, c| [0, 1].map(|i| (a[i] + 2.0 * b[i] + c[i]) / 4.0));
    let fast = if brush.speed == 0.0 { vec![0.0; positions.len()] } else { speeds(&positions, brush.pixel) };
    if brush.straight {
        straighten(&mut positions);
    } else if brush.string > 0.0 {
        pull(&mut positions, brush.string);
    }
    let gamma = 2f32.powf(brush.feel * 2.0);
    let width = |(p, fast): (f32, f32)| {
        let p = if brush.feel == 0.0 { p } else { p.max(0.0).powf(gamma) };
        let less = if brush.speed < 0.0 { -brush.speed * fast } else { brush.speed * (1.0 - fast) };
        brush.size * scale * (brush.lightest + (1.0 - brush.lightest) * p) * (1.0 - 0.9 * less)
    };
    let samples = positions.into_iter().zip(pressures.into_iter().zip(fast));
    let mut samples: Vec<Sample> = samples.map(|(position, p)| Sample { position, width: width(p) }).collect();
    if brush.smoothing > 0.0 && !brush.straight {
        samples = even_out(&samples, brush.smoothing);
    }
    if brush.taper != [0.0; 2] {
        samples = taper(&samples, brush.taper);
    }
    fit(&samples, tolerance)
}

/// How fast the pen is at each place, from 0 to 1. Pens report where they are at
/// a steady rate, so the distance from one report to the next is enough.
fn speeds(positions: &[P], pixel: f32) -> Vec<f32> {
    let mut out: Vec<f32> = vec![0.0];
    out.extend(positions.windows(2).map(|p| distance(p[0], p[1]) / pixel.max(1e-6)));
    if let Some(second) = out.get(1).copied() {
        out[0] = second;
    }
    for _ in 0..12 {
        smooth(&mut out, |a, b, c| (a + b + c) / 3.0);
    }
    out.truncate(positions.len());
    out.into_iter().map(|v| v / (v + 14.0)).collect()
}

/// Keeps how far along each place is, but on a straight line.
fn straighten(positions: &mut [P]) {
    let (Some(first), Some(last)) = (positions.first().copied(), positions.last().copied()) else { return };
    let along = lengths(positions);
    let whole = along.last().copied().unwrap_or(0.0).max(1e-6);
    for (p, at) in positions.iter_mut().zip(along) {
        *p = between(first, last, at / whole);
    }
}

/// Moves the brush only when the string is tight.
fn pull(positions: &mut [P], string: f32) {
    let Some(mut at) = positions.first().copied() else { return };
    for p in positions {
        let away = distance(at, *p);
        if away > string {
            at = between(at, *p, (away - string) / away);
        }
        *p = at;
    }
}

/// How long the path is up to each place.
fn lengths(positions: &[P]) -> Vec<f32> {
    let mut sum = 0.0;
    let mut out = vec![0.0; positions.len().min(1)];
    out.extend(positions.windows(2).map(|p| {
        sum += distance(p[0], p[1]);
        sum
    }));
    out
}

/// The same path with samples that are about `step` apart, and both ends.
pub fn resample(samples: &[Sample], step: f32) -> Vec<Sample> {
    let positions: Vec<P> = samples.iter().map(|s| s.position).collect();
    let along = lengths(&positions);
    let whole = along.last().copied().unwrap_or(0.0);
    if whole <= 0.0 {
        return samples.to_vec();
    }
    let count = (whole / step).ceil().clamp(2.0, 6000.0) as usize;
    let mut i = 0;
    (0..=count).map(|n| {
        let at = whole * n as f32 / count as f32;
        while i + 2 < samples.len() && along[i + 1] < at {
            i += 1;
        }
        let span = along[i + 1] - along[i];
        let t = if span > 0.0 { ((at - along[i]) / span).clamp(0.0, 1.0) } else { 0.0 };
        let (a, b) = (samples[i], samples[i + 1]);
        Sample { position: between(a.position, b.position, t), width: a.width + (b.width - a.width) * t }
    }).collect()
}

/// Replaces each place by the average of what is up to `reach` away along the
/// path, twice. Near the ends, that is less, so they stay where they are.
fn even_out(samples: &[Sample], reach: f32) -> Vec<Sample> {
    if samples.len() < 3 {
        return samples.to_vec();
    }
    let mut out = resample(samples, reach / 10.0);
    let whole: f32 = out.windows(2).map(|p| distance(p[0].position, p[1].position)).sum();
    let step = whole / (out.len() - 1) as f32;
    let around = (reach / step.max(1e-6)).round() as usize;
    for _ in 0..2 {
        let mut sums = vec![[0.0f64; 3]];
        for s in &out {
            let last = sums[sums.len() - 1];
            sums.push([last[0] + f64::from(s.position[0]), last[1] + f64::from(s.position[1]), last[2] + f64::from(s.width)]);
        }
        let last = out.len() - 1;
        for i in 0..=last {
            let n = around.min(i).min(last - i);
            let mean = |k: usize| ((sums[i + n + 1][k] - sums[i - n][k]) / (2 * n + 1) as f64) as f32;
            out[i] = Sample { position: [mean(0), mean(1)], width: mean(2) };
        }
    }
    out
}

/// Starts and ends with no width at all.
fn taper(samples: &[Sample], [start, end]: [f32; 2]) -> Vec<Sample> {
    let long: f32 = samples.windows(2).map(|p| distance(p[0].position, p[1].position)).sum();
    if long <= 0.0 {
        return samples.to_vec();
    }
    let widest = samples.iter().map(|s| s.width).fold(0.0, f32::max);
    let mut out = resample(samples, (long / 96.0).min(widest.max(long / 1000.0)));
    let last = (out.len() - 1) as f32;
    // Together, they can't take more than the whole length.
    let less = (start + end).max(1.0);
    for (i, s) in out.iter_mut().enumerate() {
        let at = i as f32 / last;
        let part = |from: f32, taper: f32| if taper > 0.0 { (from * less / taper).min(1.0) } else { 1.0 };
        let ease = |t: f32| (t * std::f32::consts::FRAC_PI_2).sin();
        s.width *= ease(part(at, start)) * ease(part(1.0 - at, end));
    }
    out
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
        Brush::plain(10.0, 0.2)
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

    /// A shaky line to the right that is 400 long.
    fn shaky() -> Vec<(P, Option<f32>)> {
        (0..=200).map(|i| ([i as f32 * 2.0, if i % 200 == 0 { 0.0 } else { (i * 7 % 5) as f32 - 2.0 + 8.0 * (i as f32 * 0.4).sin() }], None)).collect()
    }
    fn away(points: &[StrokePoint]) -> f32 {
        points.iter().map(|p| p.path.position[1].abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_stabilizer_takes_out_what_the_hand_does_and_keeps_the_ends() {
        let plain = shape(&shaky(), &brush(), 1.0, 0.3);
        let even = shape(&shaky(), &Brush { smoothing: 60.0, ..brush() }, 1.0, 0.3);
        assert!(away(&plain) > 7.0 && away(&even) < 3.0 && even.len() < plain.len() / 2, "{} {}", away(&plain), away(&even));
        let ends = |s: &[StrokePoint]| [s[0].path.position, s.last().unwrap().path.position];
        assert_eq!(ends(&even), [[0.0, 0.0], [400.0, 0.0]]);
        // The string stays slack until the pen is far enough away.
        let pulled = shape(&shaky(), &Brush { string: 30.0, ..brush() }, 1.0, 0.3);
        assert!(away(&pulled) < 4.0 && (pulled.last().unwrap().path.position[0] - 370.0).abs() < 1.0, "{pulled:?}");
        let straight = shape(&shaky(), &Brush { straight: true, ..brush() }, 1.0, 0.3);
        assert!(straight.len() == 2 && away(&straight) == 0.0);
    }

    #[test]
    fn tapers_speed_and_feel_change_the_width() {
        let line: Vec<_> = (0..=100).map(|i| ([i as f32 * 4.0, 0.0], None)).collect();
        let tapered = shape(&line, &Brush { taper: [0.25, 0.5], ..brush() }, 1.0, 0.1);
        let width = |points: &[StrokePoint], x: f32| {
            let pair = points.windows(2).find(|p| p[1].path.position[0] >= x).unwrap();
            let t = (x - pair[0].path.position[0]) / (pair[1].path.position[0] - pair[0].path.position[0]);
            pair[0].width + (pair[1].width - pair[0].width) * t
        };
        assert!(tapered[0].width == 0.0 && tapered.last().unwrap().width == 0.0);
        assert!((width(&tapered, 150.0) - 10.0).abs() < 0.3 && (width(&tapered, 300.0) - 7.07).abs() < 0.5);
        // Slow at first, and then fast.
        let faster: Vec<_> = (0..=100).map(|i| ([(i * i) as f32 / 8.0, 0.0], None)).collect();
        let ends = |speed| {
            let s = shape(&faster, &Brush { speed, ..brush() }, 1.0, 0.1);
            (s[0].width, s.last().unwrap().width)
        };
        assert!(ends(-1.0).0 > ends(-1.0).1 + 2.0 && ends(1.0).0 + 2.0 < ends(1.0).1, "{:?} {:?}", ends(-1.0), ends(1.0));
        let half: Vec<_> = (0..=100).map(|i| ([i as f32 * 4.0, 0.0], Some(0.5))).collect();
        let at = |feel| shape(&half, &Brush { feel, ..brush() }, 1.0, 0.1)[0].width;
        assert!(at(1.0) < at(0.0) && at(0.0) < at(-1.0) && at(-1.0) <= 10.0);
    }

    #[test]
    fn few_points_work_with_everything_turned_on() {
        let all = Brush { feel: 0.5, speed: -1.0, smoothing: 50.0, string: 5.0, taper: [1.0, 1.0], ..brush() };
        for n in 0..5 {
            let points: Vec<_> = (0..n).map(|i| ([i as f32 * 9.0, 0.0], Some(1.0))).collect();
            for straight in [false, true] {
                let stroke = shape(&points, &Brush { straight, ..Brush::plain(10.0, 0.2) }, 1.0, 0.3);
                assert_eq!(stroke.is_empty(), n == 0);
                assert!(shape(&points, &all, 1.0, 0.3).iter().all(|p| p.width.is_finite() && p.path.position[0].is_finite()));
            }
        }
    }
}
