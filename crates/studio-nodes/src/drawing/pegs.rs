//! The pegs of a drawing: named points that other things can follow.

use super::*;
use studio_api::{Description, Interact};
use studio_api::node::{Drag, Handle, Look};
use studio_model::Peg;
use studio_model::commands::{DRAWING_PEG, PEGS};

/// Places the pegs of a drawing. It gets its timing from the Brush node, like the
/// fills, so its pegs change on the same frames. Its output is how
/// other nodes get the pegs. Each of those chooses one, and the program works out
/// where that shows: see `Walker::peg`.
pub struct DrawingPeg;

const PEG: &str = "peg";

impl DrawingPeg {
    /// The pegs' handles are numbered in the order they are saved.
    fn pegs<'a>(&self, eval: &Eval<'a>) -> &'a [Peg] {
        eval.art().map_or(&[], |a| &a.pegs)
    }
    /// The name for the next peg: one that other drawings on the layer have and
    /// this one doesn't, or else a new one.
    fn next_name(&self, eval: &Eval) -> String {
        let here = |name: &String| self.pegs(eval).iter().any(|p| p.name == *name);
        let missing = eval.peg_names().iter().find(|n| !here(n)).cloned();
        let free = |n: &String| !here(n) && !eval.peg_names().contains(n);
        missing.or_else(|| (1..).map(|n| format!("peg-{n}")).find(free)).expect("there is always another number")
    }
}

impl NodeType for DrawingPeg {
    fn describe(&self) -> Description {
        Description {
            label: "Drawing Pegs".into(),
            group: "Drawing".into(),
            about: "Named points on a drawing that other things can follow. Connect its output to them".into(),
            in_drawing: true,
            inputs: const { &[Socket::new(TIMING, "Timing", ValueType::Timing)] }.into(),
            outputs: const { &[Socket::new(PEGS, "Pegs", ValueType::Pegs)] }.into(),
            tools: const {
                &[Tool {
                    key: Some('P'),
                    stays: true,
                    ..Tool::new(PEG, "Peg", "Click to place a peg, and drag pegs to move them. Other things can follow them", icons::PEG)
                }]
            }.into(),
            ..Description::new(DRAWING_PEG, Role::Value)
        }
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for DrawingPeg {
    fn first_tool(&self, _eval: &Eval) -> Option<&'static str> {
        Some(PEG)
    }
    fn pointer(&self, eval: &Eval, pointer: &Pointer) -> Changes {
        let (Some(PEG), Some(art)) = (eval.tool, eval.art()) else { return Changes::none() };
        let mut art = art.clone();
        match pointer.action {
            Action::Press | Action::DoublePress => {
                art.pegs.push(Peg { name: self.next_name(eval), at: pointer.at, extra: vec![] });
            }
            // The one that the press made.
            Action::Drag => match art.pegs.last_mut() {
                Some(peg) => peg.at = pointer.at,
                None => return Changes::none(),
            },
            _ => return Changes::none(),
        }
        Changes::draw("Place peg", art)
    }
    fn overlay(&self, eval: &Eval) -> Overlay {
        let handle = |(i, peg): (usize, &Peg)| Handle { name: peg.name.clone(), ..Handle::new(i, peg.at, Look::Peg, "Drag to move this peg") };
        Overlay { lines: vec![], handles: self.pegs(eval).iter().enumerate().map(handle).collect() }
    }
    fn drag(&self, eval: &Eval, drag: &Drag) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::none() };
        let Some(peg) = art.pegs.get_mut(drag.handle) else { return Changes::none() };
        peg.at = drag.to;
        Changes::draw("Move peg", art)
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let fields = self.pegs(eval).iter().enumerate().flat_map(|(i, peg)| {
            let name = Field {
                id: format!("name {i}"),
                label: String::new(),
                hint: "The peg's name. Drawings on this layer use the same name for the same peg, so renaming it changes all of them".into(),
                kind: FieldKind::Text { value: peg.name.clone() },
            };
            let remove = Field {
                id: format!("remove {i}"),
                label: "x".into(),
                hint: format!("Remove \"{}\" from this drawing", peg.name),
                kind: FieldKind::Button { enabled: true, warn: false },
            };
            [name, remove]
        });
        fields.collect()
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        let Some((what, i)) = id.split_once(' ').and_then(|(what, i)| Some((what, i.parse::<usize>().ok()?))) else { return Changes::none() };
        let (Some(peg), Some(art)) = (self.pegs(eval).get(i), eval.art()) else { return Changes::none() };
        match (what, input) {
            ("name", FieldInput::Text(name)) => Changes { rename_peg: Some((peg.name.clone(), name.clone())), ..Changes::none() },
            ("remove", FieldInput::Pressed) => {
                let mut art = art.clone();
                art.pegs.remove(i);
                Changes::draw("Remove peg", art)
            }
            _ => Changes::none(),
        }
    }
    fn copy(&self, eval: &Eval) -> Option<Value> {
        let art = eval.art().filter(|a| !a.pegs.is_empty())?;
        Some(Art { pegs: art.pegs.clone(), ..Art::default() }.write())
    }
    fn paste(&self, eval: &Eval, value: &Value) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        let new = copied(value);
        if new.pegs.is_empty() {
            return Changes::say("There are no pegs in what was copied. Select the node that it was copied from");
        }
        // One that is here already stays where it is.
        for peg in new.pegs {
            if !art.pegs.iter().any(|p| p.name == peg.name) {
                art.pegs.push(peg);
            }
        }
        Changes::draw("Paste pegs", art)
    }
    fn clear(&self, eval: &Eval) -> Changes {
        let Some(mut art) = eval.art().cloned() else { return Changes::say(NO_ART) };
        art.pegs = vec![];
        Changes::draw("Clear pegs", art)
    }
}
