//! Keyframes: values that change over time.

use crate::expression::{Expression, Scope};
use crate::json::{Fields, Result, Value, err, list};
use std::sync::Arc;

/// The type of a keyframe: how a value goes from it to the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ease {
    /// Without sudden turns, and never past the values of the keys.
    #[default]
    Smooth,
    /// In a straight line, with a sudden turn at the key.
    Sharp,
    /// Stays until the next key.
    Hold,
    /// Along a Bézier curve, whose handles the user can drag.
    Curve,
    /// Whatever a formula gives, until the next key.
    Expression,
}

impl Ease {
    pub const ALL: [Ease; 5] = [Ease::Smooth, Ease::Sharp, Ease::Hold, Ease::Curve, Ease::Expression];
    /// The ones that a setting can have that is a whole list of numbers.
    pub const FOR_LISTS: [Ease; 3] = [Ease::Smooth, Ease::Sharp, Ease::Hold];
}

/// The two sides of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A keyframe of one setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    /// Counted from the start of the block, or of the scene for a node that
    /// isn't in one.
    pub frame: i32,
    /// What the setting is here. For a list this is 0.
    pub value: f32,
    /// For a setting that is a whole list of numbers, such as the grid of a
    /// deformer. They all go to the next key together. Empty for a number.
    pub list: Arc<[f32]>,
    pub ease: Ease,
    /// For [`Ease::Curve`]: where the handles are from here, in frames and in
    /// value. The first one is to the left, so its frames are below 0.
    pub handles: [[f32; 2]; 2],
    /// Whether each handle has a direction of its own, so that the curve can turn
    /// suddenly.
    pub corner: bool,
    /// For [`Ease::Expression`].
    pub expression: Option<Expression>,
}

impl Key {
    pub fn number(frame: i32, value: f32, ease: Ease) -> Key {
        Key { frame, value, list: Arc::default(), ease, handles: [[0.0; 2]; 2], corner: false, expression: None }
    }
    pub fn list(frame: i32, list: Arc<[f32]>, ease: Ease) -> Key {
        Key { list, ..Key::number(frame, 0.0, ease) }
    }
    /// What it has, as it is saved.
    pub fn saved(&self) -> Value {
        if self.list.is_empty() { Value::float(self.value) } else { write_list(&self.list) }
    }
    pub(crate) fn is_valid(&self) -> bool {
        self.value.is_finite() && self.list.iter().chain(self.handles.iter().flatten()).all(|n| n.is_finite())
    }
    /// Changes the type, and leaves out what only another type needs.
    pub(crate) fn set_ease(&mut self, ease: Ease) {
        self.ease = ease;
        if ease != Ease::Curve {
            (self.handles, self.corner) = ([[0.0; 2]; 2], false);
        }
        if ease != Ease::Expression {
            self.expression = None;
        }
    }
}

/// Lists are saved as numbers with at most three decimals, since they are long.
pub fn write_list(list: &[f32]) -> Value {
    Value::Array(list.iter().map(|n| Value::float((n * 1000.0).round() / 1000.0 + 0.0)).collect())
}
pub fn read_list(value: &Value) -> Result<Arc<[f32]>> {
    Ok(list(value, Value::as_float)?.into())
}

/// When something is asked for: frames within the content, and in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct When {
    /// The frame that keys count, which can be between two of them.
    pub time: f32,
    /// The frame of the scene, from 0.
    pub now: f32,
    /// The length of content that repeats. Then the last key leads back to the
    /// first.
    pub looped: Option<i32>,
}

impl When {
    /// For something that starts with the scene and doesn't repeat.
    pub fn plain(time: f32) -> When {
        When { time, now: time, looped: None }
    }
    /// What a key's formula sees at some time.
    fn scope(&self, key: &Key, time: f32) -> Scope {
        let t = self.looped.map_or(time, |length| time.rem_euclid(length.max(1) as f32));
        Scope { frame: self.now + time - self.time + 1.0, t, value: key.value }
    }
    /// The number at a key, or at a time after it, for a formula.
    fn number(&self, key: &Key, time: f32) -> f32 {
        let formula = key.expression.as_ref().filter(|_| key.ease == Ease::Expression);
        formula.and_then(|e| e.at(self.scope(key, time))).unwrap_or(key.value)
    }
}

/// The value at a time, or `None` without any keys. Before the first key and
/// after the last one it stays the same, except that a formula goes on.
pub fn value_at(keys: &[Key], when: When) -> Option<f32> {
    let all = when.looped.map(|length| unrolled(keys, length));
    let keys = all.as_deref().unwrap_or(keys);
    let after = keys.partition_point(|k| k.frame as f32 <= when.time);
    if let Some(key) = after.checked_sub(1).map(|i| &keys[i]).filter(|k| k.ease == Ease::Expression) {
        return Some(when.number(key, when.time));
    }
    between(keys, when.time, &|k| when.number(k, k.frame as f32))
}

/// The same for a setting that is a list. An empty one counts as zeros. Where the
/// lists of two keys differ in length otherwise, there is nothing in between, so
/// the first one stays.
pub fn list_at(keys: &[Key], time: f32, looped: Option<i32>) -> Option<Arc<[f32]>> {
    let all = looped.map(|length| unrolled(keys, length));
    let keys = all.as_deref().unwrap_or(keys);
    let after = keys.partition_point(|k| k.frame as f32 <= time);
    let from = keys.get(after.saturating_sub(1))?;
    let still = after == 0 || from.frame as f32 == time || from.ease == Ease::Hold || keys.get(after).is_none();
    let to = keys.get(after).map_or(0, |to| to.list.len());
    let still = still || to != from.list.len() && to != 0 && !from.list.is_empty();
    if still {
        return Some(from.list.clone());
    }
    Some((0..from.list.len().max(to)).map(|i| between(keys, time, &|k| k.list.get(i).copied().unwrap_or(0.0)).unwrap_or(0.0)).collect())
}

/// The keys of content that repeats, with those of the rounds before and after.
fn unrolled(keys: &[Key], length: i32) -> Vec<Key> {
    let inside = || keys.iter().filter(move |k| (0..length).contains(&k.frame));
    if inside().next().is_none() {
        return keys.to_vec();
    }
    let shifted = |by: i32| inside().map(move |k| Key { frame: k.frame.saturating_add(by), ..k.clone() });
    shifted(-length).chain(shifted(0)).chain(shifted(length)).collect()
}

fn span(a: &Key, b: &Key) -> f32 {
    (i64::from(b.frame) - i64::from(a.frame)) as f32
}

fn between(keys: &[Key], time: f32, value: &dyn Fn(&Key) -> f32) -> Option<f32> {
    let after = keys.partition_point(|k| k.frame as f32 <= time);
    let Some(from) = after.checked_sub(1) else { return keys.first().map(value) };
    let (a, start) = (&keys[from], value(&keys[from]));
    let Some(b) = keys.get(after) else { return Some(start) };
    let change = value(b) - start;
    let length = span(a, b);
    let t = (time - a.frame as f32) / length;
    // A list has no handles, so it goes along a plain smooth curve.
    let curve = a.ease == Ease::Curve && a.list.is_empty();
    Some(match a.ease {
        Ease::Hold | Ease::Expression => start,
        Ease::Sharp => start + change * t,
        Ease::Curve if curve => {
            let (p, q) = (fitted(a.handles[1], length), arriving(keys, after, value));
            start + bezier([p[0] / length, 1.0 + q[0] / length], [p[1], change + q[1], change], t)
        }
        Ease::Smooth | Ease::Curve => {
            let (from, to) = (slope(keys, from, Side::Right, value) * length, slope(keys, after, Side::Left, value) * length);
            let (t2, t3) = (t * t, t * t * t);
            let blend = 3.0 * t2 - 2.0 * t3;
            start + change * blend + from * (t3 - 2.0 * t2 + t) + to * (t3 - t2)
        }
    })
}

/// Shortens a handle that goes further than the next key, so that there is only
/// one value at each time.
fn fitted(handle: [f32; 2], length: f32) -> [f32; 2] {
    let long = (handle[0].abs() / length).max(1.0);
    handle.map(|n| n / long)
}

/// The handle to the left of a key, as a curve from the key before sees it.
fn arriving(keys: &[Key], i: usize, value: &dyn Fn(&Key) -> f32) -> [f32; 2] {
    let length = span(&keys[i - 1], &keys[i]);
    if keys[i].ease == Ease::Curve {
        return fitted(keys[i].handles[0], length);
    }
    [-length / 3.0, -length / 3.0 * slope(keys, i, Side::Left, value)]
}

/// The height of a Bézier curve from (0, 0) to (1, last) where it is `t` across.
/// `x` has the places of the handles across, which are from 0 to 1.
fn bezier(x: [f32; 2], y: [f32; 3], t: f32) -> f32 {
    let at = |a: f64, b: f64, c: f64, s: f64| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s * c
    };
    let (x, t) = (x.map(f64::from), f64::from(t));
    // It never goes back, so halving finds the only place.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..32 {
        let middle = (low + high) / 2.0;
        if at(x[0], x[1], 1.0, middle) < t { low = middle } else { high = middle }
    }
    let y = y.map(f64::from);
    at(y[0], y[1], y[2], (low + high) / 2.0) as f32
}

/// How fast the value changes at a key. It is zero at the ends and wherever the
/// value turns around, and otherwise low enough not to overshoot. A key with
/// handles goes by those.
fn slope(keys: &[Key], i: usize, side: Side, value: &dyn Fn(&Key) -> f32) -> f32 {
    let key = &keys[i];
    let [x, y] = key.handles[if side == Side::Left { 0 } else { 1 }];
    if key.ease == Ease::Curve && key.list.is_empty() && x != 0.0 {
        return y / x;
    }
    let (Some(before), Some(after)) = (i.checked_sub(1).and_then(|i| keys.get(i)), keys.get(i + 1)) else { return 0.0 };
    let here = value(key);
    let (h0, h1) = (span(before, key), span(key, after));
    let (d0, d1) = ((here - value(before)) / h0, (value(after) - here) / h1);
    if d0 * d1 <= 0.0 {
        return 0.0;
    }
    let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (w0 + w1) / (w0 / d0 + w1 / d1)
}

/// Where the handles of a key are, whatever type it has. For one that isn't a
/// curve, they are where they would have to be to give the same shape.
pub fn handles(keys: &[Key], i: usize) -> [[f32; 2]; 2] {
    let value = |k: &Key| k.value;
    let Some(key) = keys.get(i) else { return [[0.0; 2]; 2] };
    let before = i.checked_sub(1).map(|b| &keys[b]);
    let left = before.map(|a| {
        let third = span(a, key) / 3.0;
        match a.ease {
            _ if key.ease == Ease::Curve => fitted(key.handles[0], span(a, key)),
            Ease::Sharp => [-third, (a.value - key.value) / 3.0],
            Ease::Hold | Ease::Expression => [-third, 0.0],
            Ease::Smooth | Ease::Curve => [-third, -third * slope(keys, i, Side::Left, &value)],
        }
    });
    let right = keys.get(i + 1).map(|b| {
        let third = span(key, b) / 3.0;
        match key.ease {
            Ease::Curve => fitted(key.handles[1], span(key, b)),
            Ease::Sharp => [third, (b.value - key.value) / 3.0],
            Ease::Hold | Ease::Expression => [third, 0.0],
            Ease::Smooth => [third, third * slope(keys, i, Side::Right, &value)],
        }
    });
    let own = |side: usize, way: f32| if key.ease == Ease::Curve { key.handles[side] } else { [way * 4.0, 0.0] };
    [left.unwrap_or(own(0, -1.0)), right.unwrap_or(own(1, 1.0))]
}

/// Makes a key a curve, without changing the shape around it more than needed.
pub(crate) fn make_curve(keys: &mut [Key], i: usize) {
    if keys[i].ease == Ease::Curve || !keys[i].list.is_empty() {
        return;
    }
    let both = handles(keys, i);
    let key = &mut keys[i];
    key.set_ease(Ease::Curve);
    key.handles = both;
    // Where the two sides go in different directions, they keep doing so.
    let [[lx, ly], [rx, ry]] = both;
    let steep = |x: f32, y: f32| if x == 0.0 { 0.0 } else { y / x };
    let (l, r) = (steep(lx, ly), steep(rx, ry));
    key.corner = (l - r).abs() > 1e-3 * l.abs().max(r.abs()).max(1e-3);
}

/// Puts a key into a curve without changing its shape, if the key is on it.
pub(crate) fn split_curve(keys: &mut [Key], i: usize) {
    if i == 0 || i + 1 >= keys.len() || keys[i - 1].ease != Ease::Curve || !keys[i].list.is_empty() {
        return;
    }
    let (a, m, b) = (keys[i - 1].clone(), keys[i].clone(), keys[i + 1].clone());
    let without = [a.clone(), b.clone()];
    let value = |k: &Key| k.value;
    let length = span(&a, &b);
    // What comes after the next key also counts, so leave the slope there alone.
    let q = if b.ease == Ease::Curve { fitted(b.handles[0], length) } else { arriving(&without, 1, &value) };
    let p = fitted(a.handles[1], length);
    let points = [[0.0, 0.0], p, [length + q[0], b.value - a.value + q[1]], [length, b.value - a.value]].map(|p| p.map(f64::from));
    let wanted = f64::from(span(&a, &m));
    let mix = |a: [f64; 2], b: [f64; 2], s: f64| [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s];
    let cut = |s: f64| {
        let [ab, bc, cd] = [0, 1, 2].map(|k| mix(points[k], points[k + 1], s));
        let (abc, bcd) = (mix(ab, bc, s), mix(bc, cd, s));
        (ab, abc, mix(abc, bcd, s), bcd, cd)
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let middle = (low + high) / 2.0;
        if cut(middle).2[0] < wanted { low = middle } else { high = middle }
    }
    let (ab, abc, at, bcd, cd) = cut((low + high) / 2.0);
    let way = |to: [f64; 2], from: [f64; 2]| [(to[0] - from[0]) as f32, (to[1] - from[1]) as f32];
    keys[i].set_ease(Ease::Curve);
    keys[i].handles = [way(abc, at), way(bcd, at)];
    // A value that is somewhere else keeps the directions.
    keys[i - 1].handles[1] = way(ab, points[0]);
    if b.ease == Ease::Curve {
        keys[i + 1].handles[0] = way(cd, points[3]);
    }
}

/// Keys are saved as `[frame, value]`, followed by the type unless it's smooth.
/// The value is a number or a list of them. A type that needs more is an object
/// in the place of its name: `{ "curve": [x, y, x, y] }` with both handles, and
/// `"corner": true` if they have directions of their own, or
/// `{ "expression": "value + 1" }`.
pub(crate) fn read(value: Value) -> Result<Vec<Key>> {
    list(&value, |key| {
        let (frame, value, ease) = match key.as_array()? {
            [frame, value] => (frame, value, None),
            [frame, value, ease] => (frame, value, Some(ease)),
            _ => return err("expected [frame, value, type]"),
        };
        let frame = frame.as_int()?;
        let mut out = if matches!(value, Value::Array(_)) { Key::list(frame, read_list(value)?, Ease::Smooth) } else { Key::number(frame, value.as_float()?, Ease::Smooth) };
        match ease {
            None => {}
            Some(more @ Value::Object(_)) => {
                let mut f = Fields::new(more.clone())?;
                if let Some(text) = f.optional("expression") {
                    (out.ease, out.expression) = (Ease::Expression, Some(Expression::new(text.as_str()?)));
                } else {
                    let [lx, ly, rx, ry] = f.read("curve", |v| crate::record::numbers(&v))?;
                    (out.ease, out.handles) = (Ease::Curve, [[lx, ly], [rx, ry]]);
                    out.corner = f.read_or("corner", false, |v| v.as_bool())?;
                }
            }
            Some(name) => {
                out.ease = match name.as_str()? {
                    "smooth" => Ease::Smooth,
                    "sharp" | "linear" => Ease::Sharp,
                    "hold" => Ease::Hold,
                    other => return err(format!("unknown type of keyframe \"{other}\"")),
                }
            }
        }
        Ok(out)
    })
}

pub(crate) fn write(keys: &[Key]) -> Value {
    let one = |k: &Key| {
        let mut out = vec![Value::int(k.frame.into()), k.saved()];
        match k.ease {
            Ease::Smooth => {}
            Ease::Sharp => out.push(Value::text("sharp")),
            Ease::Hold => out.push(Value::text("hold")),
            Ease::Curve => {
                let mut more = vec![("curve".to_string(), crate::record::write_numbers(k.handles.as_flattened()))];
                if k.corner {
                    more.push(("corner".into(), Value::Bool(true)));
                }
                out.push(Value::Object(more));
            }
            Ease::Expression => {
                let text = k.expression.as_ref().map_or("value", |e| e.text());
                out.push(Value::Object(vec![("expression".into(), Value::text(text))]));
            }
        }
        Value::Array(out)
    };
    Value::Array(keys.iter().map(one).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(all: &[(i32, f32, Ease)]) -> Vec<Key> {
        all.iter().map(|(frame, value, ease)| Key::number(*frame, *value, *ease)).collect()
    }

    fn at(keys: &[Key], time: f32, looped: Option<i32>) -> Option<f32> {
        value_at(keys, When { time, now: time, looped })
    }

    #[test]
    fn values_pass_through_every_key_and_never_beyond() {
        use Ease::*;
        let k = keys(&[(0, 0.0, Smooth), (10, 1.0, Smooth), (14, 1.2, Smooth), (20, 5.0, Sharp), (30, 0.0, Hold), (40, 3.0, Smooth)]);
        for key in &k {
            assert_eq!(at(&k, key.frame as f32, None), Some(key.value));
        }
        assert_eq!((at(&k, -5.0, None), at(&k, 99.0, None)), (Some(0.0), Some(3.0)));
        assert_eq!((at(&k, 25.0, None), at(&k, 39.9, None)), (Some(2.5), Some(0.0)));
        // Rising keys give a rising value.
        let samples: Vec<f32> = (0..=200).map(|i| at(&k, i as f32 / 10.0, None).unwrap()).collect();
        assert!(samples.windows(2).all(|w| w[1] >= w[0] - 1e-5), "{samples:?}");
        assert_eq!(at(&[], 1.0, None), None);
        // It starts and ends gently.
        let two = keys(&[(0, 0.0, Smooth), (10, 1.0, Smooth)]);
        assert!(at(&two, 1.0, None).unwrap() < 0.05 && at(&two, 5.0, None) == Some(0.5));
    }

    #[test]
    fn looping_blends_from_the_last_key_to_the_first() {
        let k = keys(&[(2, 0.0, Ease::Sharp), (6, 1.0, Ease::Sharp)]);
        let on = |t: f32| at(&k, t, Some(8)).unwrap();
        assert_eq!((on(2.0), on(4.0), on(6.0), on(7.0)), (0.0, 0.5, 1.0, 0.75));
        // The first frame is on the way back as well.
        assert_eq!((on(0.0), on(1.0)), (0.5, 0.25));
        assert_eq!(at(&k[..1], 5.0, Some(8)), Some(0.0));
    }

    #[test]
    fn each_number_of_a_list_moves_like_a_number_on_its_own() {
        let ends = [[0.0, 4.0], [10.0, -4.0], [12.0, 0.0]];
        for ease in Ease::FOR_LISTS {
            let lists: Vec<Key> = ends.iter().zip([0, 10, 14]).map(|(l, frame)| Key::list(frame, l.to_vec().into(), ease)).collect();
            for looped in [None, Some(20)] {
                for t in [-3.0, 0.0, 2.5, 10.0, 13.0, 14.0, 17.0, 50.0] {
                    let each: Vec<f32> = (0..2).map(|i| at(&ends.iter().zip([0, 10, 14]).map(|(l, f)| Key::number(f, l[i], ease)).collect::<Vec<_>>(), t, looped).unwrap()).collect();
                    assert_eq!(*list_at(&lists, t, looped).unwrap(), *each, "{ease:?} at {t}");
                }
            }
            assert_eq!(read(write(&lists)).unwrap(), lists);
        }
        // Lists that don't match can't blend.
        let odd = [Key::list(0, vec![1.0].into(), Ease::Smooth), Key::list(4, vec![5.0, 5.0].into(), Ease::Smooth)];
        assert_eq!(*list_at(&odd, 3.0, None).unwrap(), [1.0]);
        assert_eq!(list_at(&[], 3.0, None), None);
        // Nothing yet is the same as zeros.
        let grows = [Key::list(0, Arc::default(), Ease::Sharp), Key::list(4, vec![8.0, 4.0].into(), Ease::Sharp)];
        assert_eq!(*list_at(&grows, 1.0, None).unwrap(), [2.0, 1.0]);
    }

    #[test]
    fn older_projects_have_other_names_for_the_types() {
        let read = |text: &str| read(crate::json::parse(text).unwrap()).unwrap()[0].ease;
        assert_eq!([read("[[0, 1]]"), read(r#"[[0, 1, "linear"]]"#), read(r#"[[0, 1, "hold"]]"#)], [Ease::Smooth, Ease::Sharp, Ease::Hold]);
    }

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 2e-3, "{a} should be {b}");
    }

    #[test]
    fn a_key_becomes_a_curve_without_changing_the_shape() {
        use Ease::*;
        let before = keys(&[(0, 0.0, Smooth), (10, 4.0, Smooth), (16, 5.0, Smooth), (30, 12.0, Smooth)]);
        for chosen in [&[1usize][..], &[2, 1], &[0, 1, 2, 3]] {
            let mut after = before.clone();
            chosen.iter().for_each(|i| make_curve(&mut after, *i));
            for t in 0..=300 {
                near(at(&after, t as f32 / 10.0, None).unwrap(), at(&before, t as f32 / 10.0, None).unwrap());
            }
            assert!(after.iter().all(|k| !k.corner));
            assert_eq!(read(write(&after)).unwrap(), after);
        }
        // One between two straight lines keeps its corner.
        let mut sharp = keys(&[(0, 0.0, Sharp), (10, 10.0, Sharp), (20, 0.0, Sharp)]);
        make_curve(&mut sharp, 1);
        assert!(sharp[1].corner);
        assert_eq!(read(write(&sharp)).unwrap(), sharp);
    }

    #[test]
    fn handles_shape_a_curve_which_never_goes_back() {
        let mut k = keys(&[(0, 0.0, Ease::Curve), (10, 10.0, Ease::Curve)]);
        // Slow at both ends.
        (k[0].handles[1], k[1].handles[0]) = ([5.0, 0.0], [-5.0, 0.0]);
        near(at(&k, 5.0, None).unwrap(), 5.0);
        assert!(at(&k, 2.0, None).unwrap() < 1.0 && at(&k, 8.0, None).unwrap() > 9.0);
        // Up handles go past the values, which other types never do.
        (k[0].handles[1], k[1].handles[0]) = ([3.0, 30.0], [-3.0, 0.0]);
        assert!((0..=100).any(|t| at(&k, t as f32 / 10.0, None).unwrap() > 12.0));
        // Ones that are too long are shortened, so there are no jumps.
        (k[0].handles[1], k[1].handles[0]) = ([400.0, 0.0], [-400.0, 0.0]);
        let path: Vec<f32> = (0..=1000).map(|t| at(&k, t as f32 / 100.0, None).unwrap()).collect();
        assert!(path.windows(2).all(|w| w[1] >= w[0] - 1e-4) && path[0].abs() < 1e-4);
        near(path[1000], 10.0);

        // A new key in the middle leaves the shape as it is.
        (k[0].handles[1], k[1].handles[0]) = ([6.0, 8.0], [-2.0, 7.0]);
        let whole = k.clone();
        k.insert(1, Key::number(4, at(&whole, 4.0, None).unwrap(), Ease::Smooth));
        split_curve(&mut k, 1);
        for t in 0..=100 {
            near(at(&k, t as f32 / 10.0, None).unwrap(), at(&whole, t as f32 / 10.0, None).unwrap());
        }
    }

    #[test]
    fn a_formula_counts_until_the_next_key() {
        let mut k = keys(&[(0, 1.0, Ease::Sharp), (10, 100.0, Ease::Expression), (20, 7.0, Ease::Hold)]);
        k[1].expression = Some(Expression::new("value + t"));
        let on = |k: &[Key], t: f32| at(k, t, None).unwrap();
        // What comes before goes to where the formula starts.
        assert_eq!((on(&k, 5.0), on(&k, 10.0), on(&k, 15.5), on(&k, 20.0)), (55.5, 110.0, 115.5, 7.0));
        assert_eq!(read(write(&k)).unwrap(), k);
        // As the last one, it goes on. The frame of the scene counts from 1.
        k.truncate(2);
        k[1].expression = Some(Expression::new("frame"));
        assert_eq!(value_at(&k, When { time: 50.0, now: 80.0, looped: None }), Some(81.0));
        // In something that repeats, t starts over, and frame doesn't.
        k.remove(0);
        k[0].expression = Some(Expression::new("t * 1000 + frame"));
        assert_eq!(value_at(&k, When { time: 3.0, now: 43.0, looped: Some(20) }), Some(3044.0));
        // With a mistake, the number of the key counts.
        k[0].expression = Some(Expression::new("1 / "));
        assert_eq!(on(&k, 15.0), 100.0);
    }
}
