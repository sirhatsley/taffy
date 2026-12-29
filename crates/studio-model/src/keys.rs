//! Keyframes: values that change over time.

use crate::json::{Result, Value, err, list};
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
}

impl Ease {
    pub const ALL: [Ease; 3] = [Ease::Smooth, Ease::Sharp, Ease::Hold];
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
}

impl Key {
    pub fn number(frame: i32, value: f32, ease: Ease) -> Key {
        Key { frame, value, list: Arc::default(), ease }
    }
    pub fn list(frame: i32, list: Arc<[f32]>, ease: Ease) -> Key {
        Key { frame, value: 0.0, list, ease }
    }
    /// What it has, as it is saved.
    pub fn saved(&self) -> Value {
        if self.list.is_empty() { Value::float(self.value) } else { write_list(&self.list) }
    }
    pub(crate) fn is_valid(&self) -> bool {
        self.value.is_finite() && self.list.iter().all(|n| n.is_finite())
    }
}

/// Lists are saved as numbers with at most three decimals, since they are long.
pub fn write_list(list: &[f32]) -> Value {
    Value::Array(list.iter().map(|n| Value::float((n * 1000.0).round() / 1000.0 + 0.0)).collect())
}
pub fn read_list(value: &Value) -> Result<Arc<[f32]>> {
    Ok(list(value, Value::as_float)?.into())
}

/// The value at a time, or `None` without any keys. Before the first key and
/// after the last one it stays the same. `looped` is the length of content that
/// repeats: then the last key leads back to the first.
pub fn value_at(keys: &[Key], time: f32, looped: Option<i32>) -> Option<f32> {
    match looped {
        Some(length) => between(&unrolled(keys, length), time, &|k| k.value),
        None => between(keys, time, &|k| k.value),
    }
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

fn between(keys: &[Key], time: f32, value: &dyn Fn(&Key) -> f32) -> Option<f32> {
    let after = keys.partition_point(|k| k.frame as f32 <= time);
    let Some(from) = after.checked_sub(1) else { return keys.first().map(value) };
    let (a, start) = (&keys[from], value(&keys[from]));
    let Some(b) = keys.get(after) else { return Some(start) };
    let change = value(b) - start;
    let length = (i64::from(b.frame) - i64::from(a.frame)) as f32;
    let t = (time - a.frame as f32) / length;
    Some(match a.ease {
        Ease::Hold => start,
        Ease::Sharp => start + change * t,
        Ease::Smooth => {
            let (from, to) = (slope(keys, from, value) * length, slope(keys, after, value) * length);
            let (t2, t3) = (t * t, t * t * t);
            let blend = 3.0 * t2 - 2.0 * t3;
            start + change * blend + from * (t3 - 2.0 * t2 + t) + to * (t3 - t2)
        }
    })
}

/// How fast the value changes at a key. It is zero at the ends and wherever the
/// value turns around, and otherwise low enough not to overshoot.
fn slope(keys: &[Key], i: usize, value: &dyn Fn(&Key) -> f32) -> f32 {
    let (Some(before), Some(after)) = (i.checked_sub(1).and_then(|i| keys.get(i)), keys.get(i + 1)) else { return 0.0 };
    let (key, here) = (&keys[i], value(&keys[i]));
    let (h0, h1) = ((key.frame - before.frame) as f32, (after.frame - key.frame) as f32);
    let (d0, d1) = ((here - value(before)) / h0, (value(after) - here) / h1);
    if d0 * d1 <= 0.0 {
        return 0.0;
    }
    let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (w0 + w1) / (w0 / d0 + w1 / d1)
}

/// Keys are saved as `[frame, value]`, followed by the type unless it's smooth.
/// The value is a number or a list of them. A type of keyframe that needs more,
/// such as an expression, can become an object in the place of its name.
pub(crate) fn read(value: Value) -> Result<Vec<Key>> {
    list(&value, |key| {
        let (frame, value, ease) = match key.as_array()? {
            [frame, value] => (frame, value, Ease::Smooth),
            [frame, value, ease] => {
                let ease = match ease.as_str()? {
                    "smooth" => Ease::Smooth,
                    "sharp" | "linear" => Ease::Sharp,
                    "hold" => Ease::Hold,
                    other => return err(format!("unknown type of keyframe \"{other}\"")),
                };
                (frame, value, ease)
            }
            _ => return err("expected [frame, value, type]"),
        };
        let frame = frame.as_int()?;
        Ok(if matches!(value, Value::Array(_)) { Key::list(frame, read_list(value)?, ease) } else { Key::number(frame, value.as_float()?, ease) })
    })
}

pub(crate) fn write(keys: &[Key]) -> Value {
    let one = |k: &Key| {
        let mut out = vec![Value::int(k.frame.into()), k.saved()];
        match k.ease {
            Ease::Smooth => {}
            Ease::Sharp => out.push(Value::text("sharp")),
            Ease::Hold => out.push(Value::text("hold")),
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

    #[test]
    fn values_pass_through_every_key_and_never_beyond() {
        use Ease::*;
        let k = keys(&[(0, 0.0, Smooth), (10, 1.0, Smooth), (14, 1.2, Smooth), (20, 5.0, Sharp), (30, 0.0, Hold), (40, 3.0, Smooth)]);
        for key in &k {
            assert_eq!(value_at(&k, key.frame as f32, None), Some(key.value));
        }
        assert_eq!((value_at(&k, -5.0, None), value_at(&k, 99.0, None)), (Some(0.0), Some(3.0)));
        assert_eq!((value_at(&k, 25.0, None), value_at(&k, 39.9, None)), (Some(2.5), Some(0.0)));
        // Rising keys give a rising value.
        let samples: Vec<f32> = (0..=200).map(|i| value_at(&k, i as f32 / 10.0, None).unwrap()).collect();
        assert!(samples.windows(2).all(|w| w[1] >= w[0] - 1e-5), "{samples:?}");
        assert_eq!(value_at(&[], 1.0, None), None);
        // It starts and ends gently.
        let two = keys(&[(0, 0.0, Smooth), (10, 1.0, Smooth)]);
        assert!(value_at(&two, 1.0, None).unwrap() < 0.05 && value_at(&two, 5.0, None) == Some(0.5));
    }

    #[test]
    fn looping_blends_from_the_last_key_to_the_first() {
        let k = keys(&[(2, 0.0, Ease::Sharp), (6, 1.0, Ease::Sharp)]);
        let at = |t: f32| value_at(&k, t, Some(8)).unwrap();
        assert_eq!((at(2.0), at(4.0), at(6.0), at(7.0)), (0.0, 0.5, 1.0, 0.75));
        // The first frame is on the way back as well.
        assert_eq!((at(0.0), at(1.0)), (0.5, 0.25));
        assert_eq!(value_at(&k[..1], 5.0, Some(8)), Some(0.0));
    }

    #[test]
    fn each_number_of_a_list_moves_like_a_number_on_its_own() {
        let ends = [[0.0, 4.0], [10.0, -4.0], [12.0, 0.0]];
        for ease in Ease::ALL {
            let lists: Vec<Key> = ends.iter().zip([0, 10, 14]).map(|(l, frame)| Key::list(frame, l.to_vec().into(), ease)).collect();
            for looped in [None, Some(20)] {
                for t in [-3.0, 0.0, 2.5, 10.0, 13.0, 14.0, 17.0, 50.0] {
                    let each: Vec<f32> = (0..2).map(|i| value_at(&ends.iter().zip([0, 10, 14]).map(|(l, f)| Key::number(f, l[i], ease)).collect::<Vec<_>>(), t, looped).unwrap()).collect();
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
}
