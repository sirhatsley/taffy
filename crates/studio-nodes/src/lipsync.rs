//! Choosing mouths for what somebody says.

use studio_api::{Description, Interact};
use studio_api::node::{Changes, Data, Done, Eval, Field, FieldInput, FieldKind, Job, NodeType, Role, Setting, Shown, Socket, ValueType};
use studio_model::json::Value;
use studio_model::{TIMING, timing};

/// Listens to a layer with sounds, and says which mouth to show on each frame.
/// The program gets the mouths from Rhubarb Lip Sync, and this node turns them
/// into frames.
///
/// The mouths are drawings with the names that Rhubarb uses, from A to H and X.
pub struct LipSync;

/// The names of the mouths, and what they look like.
pub const MOUTHS: [(&str, &str); 9] = [
    ("A", "closed, for P, B and M"),
    ("B", "slightly open with the teeth together, for K, S, T and EE"),
    ("C", "open, for EH and AE"),
    ("D", "wide open, for AA"),
    ("E", "slightly rounded, for AO and ER"),
    ("F", "puckered, for OO and W"),
    ("G", "upper teeth on the lower lip, for F and V"),
    ("H", "tongue raised behind the teeth, for a long L"),
    ("X", "at rest, in silence"),
];

const VOICE: [&str; 2] = ["English", "Any language"];
const SET: [&str; 2] = ["A to H, and X", "A to F"];
const READ: &str = "heard";

/// Everything that the mouths depend on, to notice when it has changed.
fn source(eval: &Eval) -> Option<String> {
    let sounds = eval.sounds("sound")?;
    let words = eval.value("words").and_then(|v| v.as_str().ok()).unwrap_or_default();
    Some(format!("{sounds} {} {} {} {words}", eval.choice("voice", &VOICE), eval.choice("mouths", &SET), hold(eval)))
}
fn hold(eval: &Eval) -> i32 {
    eval.number("hold", 2.0).round().max(1.0) as i32
}

fn saved(timings: &[(i32, String)]) -> Value {
    Value::Array(timings.iter().map(|(frame, name)| Value::Array(vec![Value::int((*frame).into()), Value::text(name)])).collect())
}

/// Turns times into frames, where each mouth stays for at least `hold` of them.
fn frames(mouths: &[(f32, String)], rate: f32, hold: i32) -> Vec<(i32, String)> {
    // Of several on one frame, the last one counts.
    let mut on: std::collections::BTreeMap<i32, &String> = std::collections::BTreeMap::new();
    on.extend(mouths.iter().map(|(start, name)| ((start * rate).round() as i32, name)));
    let on: Vec<(i32, &String)> = on.into_iter().collect();
    let mut out: Vec<(i32, String)> = vec![];
    for (i, (frame, name)) in on.iter().enumerate() {
        // One that comes too soon waits for the one before, or is left out if the
        // next one is there by then.
        let start = out.last().map_or(*frame, |last| (*frame).max(last.0 + hold));
        let late = on.get(i + 1).is_some_and(|next| next.0 <= start) && !out.is_empty();
        if !late && out.last().is_none_or(|last| last.1 != **name) {
            out.push((start, name.to_string()));
        }
    }
    out
}

impl NodeType for LipSync {
    fn describe(&self) -> Description {
        Description {
            label: "Lip-Sync".into(),
            group: "Drawing".into(),
            about: "Picks the drawing of a mouth on each frame by listening to a sound".into(),
            outputs: const { &[Socket::new(TIMING, "Timing", ValueType::Timing)] }.into(),
            settings: const {
                &[
                    Setting::sound("sound", "Sound").hint("The layer with the voice"),
                    Setting::choice("voice", "Voice", &VOICE).hint("English is more exact, since words are recognized. The other one only goes by the sounds"),
                    Setting::choice("mouths", "Mouths", &SET).hint("Which drawings to use. G, H and X are extra"),
                    Setting::count("hold", "Shortest", 2.0, 1.0, 12.0).hint("For how many frames each mouth stays at least"),
                ]
            }.into(),
            ..Description::new("core.lipSync", Role::Value)
        }
    }
    fn output(&self, eval: &Eval, _name: &str) -> Option<Data> {
        Some(Data::Timing(Shown { name: eval.timing()?.into(), cel: None }))
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for LipSync {
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let (now, heard) = (source(eval), eval.value(READ).and_then(|v| v.as_str().ok()));
        let stale = now.is_some() && now.as_deref() != heard;
        let field = |id: &str, label: String, hint: &str, kind| Field { id: id.into(), label, hint: hint.into(), kind };
        let words = eval.value("words").and_then(|v| v.as_str().ok()).unwrap_or_default().to_string();
        let mut out = vec![
            field("words", "Words".into(), "What is said, if you have it written down. This is optional, and makes the result more exact", FieldKind::Text { value: words }),
            field(
                "read",
                if heard.is_some() { "Listen again".into() } else { "Listen".into() },
                match (&now, stale) {
                    (None, _) => "Pick a layer with sounds first",
                    (_, true) if heard.is_some() => "The sound or a setting has changed since the mouths were worked out",
                    _ => "Work out the mouths from the sound",
                },
                FieldKind::Button { enabled: now.is_some(), warn: stale },
            ),
        ];
        if heard.is_some() {
            out.push(field("earlier", "Earlier".into(), "Move all mouths one frame to the left. They often look better a little before the sound", FieldKind::Button { enabled: true, warn: false }));
            out.push(field("later", "Later".into(), "Move all mouths one frame to the right", FieldKind::Button { enabled: true, warn: false }));
        }
        if let Some((name, looks)) = eval.timing().and_then(|name| MOUTHS.iter().find(|m| m.0 == name)) {
            out.push(field("now", format!("Mouth {name}: {looks}"), "The drawing with this name shows on this frame", FieldKind::Note));
        }
        out
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        match (id, input) {
            ("words", FieldInput::Text(text)) => Changes::none().save("words", Value::text(text.trim())),
            ("read", FieldInput::Pressed) => {
                let Some(layer) = eval.value("sound").and_then(|v| v.as_id().ok()) else { return Changes::none() };
                let words = eval.value("words").and_then(|v| v.as_str().ok()).unwrap_or_default().to_string();
                let job = Job::Mouths { layer, words, english: eval.choice("voice", &VOICE) == 0, extra: eval.choice("mouths", &SET) == 0 };
                Changes { job: Some(job), ..Changes::none() }
            }
            ("earlier" | "later", FieldInput::Pressed) => {
                let by = if id == "earlier" { -1 } else { 1 };
                let all = eval.value(TIMING).and_then(|v| v.as_array().ok()).unwrap_or_default();
                let moved: Vec<(i32, String)> = all.iter().filter_map(timing).map(|(frame, name)| (frame + by, name.to_string())).collect();
                Changes::none().save(TIMING, saved(&moved))
            }
            _ => Changes::none(),
        }
    }
    fn done(&self, eval: &Eval, done: &Done) -> Changes {
        let Done::Mouths { mouths, rate } = done else { return Changes::none() };
        let timings = frames(mouths, *rate, hold(eval));
        let source = source(eval).unwrap_or_default();
        Changes { label: Some("Lip-sync"), ..Changes::none().save(TIMING, saved(&timings)).save(READ, Value::text(source)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouths_become_frames_and_stay_long_enough() {
        let of = |all: &[(f32, &str)]| all.iter().map(|(t, n)| (*t, n.to_string())).collect::<Vec<_>>();
        let heard = of(&[(0.0, "X"), (0.5, "B"), (0.52, "C"), (1.0, "D"), (1.04, "A"), (2.0, "X")]);
        let names = |hold| frames(&heard, 24.0, hold).into_iter().map(|(f, n)| format!("{f}{n}")).collect::<Vec<_>>().join(" ");
        assert_eq!(names(1), "0X 12C 24D 25A 48X");
        assert_eq!(names(2), "0X 12C 24D 26A 48X");
        // The timing only ever goes forward, whatever the sound is like.
        for hold in 1..12 {
            assert!(frames(&heard, 24.0, hold).windows(2).all(|w| w[1].0 >= w[0].0 + hold && w[1].1 != w[0].1));
        }
        assert_eq!(frames(&[], 24.0, 2), []);
    }
}
