use crate::record::*;
use crate::scene::{Scene, SceneInfo, Table};
use crate::validate::{Problem, validate, validate_cel};
use crate::{ColorModel, ColorModels, Id};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

/// Sets one record, or removes it with `None`. Applying an edit yields the edit
/// that reverses it.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Info(Arc<SceneInfo>),
    Node(Id, Option<Arc<Node>>),
    Wire(Id, Option<Arc<Wire>>),
    Group(Id, Option<Arc<Group>>),
    Layer(Id, Option<Arc<Layer>>),
    Block(Id, Option<Arc<Block>>),
    Drawing(Id, Option<Arc<Drawing>>),
    Cel(Id, Option<Arc<Cel>>),
    /// A group of the project's named colors.
    Colors(Id, Option<Box<ColorModel>>),
}

fn swap<T>(table: &mut Table<T>, id: &Id, value: Option<Arc<T>>) -> Option<Arc<T>> {
    let table = Arc::make_mut(table);
    match value {
        Some(value) => table.insert(id.clone(), value),
        None => table.remove(id),
    }
}

impl Scene {
    pub(crate) fn apply(&mut self, edit: Edit) -> Edit {
        macro_rules! set {
            ($kind:ident, $table:ident, $id:ident, $value:ident) => {{
                let old = swap(&mut self.$table, &$id, $value);
                Edit::$kind($id, old)
            }};
        }
        match edit {
            Edit::Info(info) => Edit::Info(std::mem::replace(&mut self.info, info)),
            Edit::Node(id, v) => set!(Node, nodes, id, v),
            Edit::Wire(id, v) => set!(Wire, wires, id, v),
            Edit::Group(id, v) => set!(Group, groups, id, v),
            Edit::Layer(id, v) => set!(Layer, layers, id, v),
            Edit::Block(id, v) => set!(Block, blocks, id, v),
            Edit::Drawing(id, v) => set!(Drawing, drawings, id, v),
            Edit::Cel(id, v) => set!(Cel, cels, id, v),
            Edit::Colors(id, v) => {
                let all = Arc::make_mut(&mut self.colors);
                let old = match v {
                    Some(new) => all.insert(id.clone(), *new),
                    None => all.remove(&id),
                };
                Edit::Colors(id, old.map(Box::new))
            }
        }
    }
}

impl Edit {
    /// Which record this edit sets.
    fn target(&self) -> (std::mem::Discriminant<Edit>, Option<&Id>) {
        let id = match self {
            Edit::Info(_) => None,
            Edit::Node(id, _)
            | Edit::Wire(id, _)
            | Edit::Group(id, _)
            | Edit::Layer(id, _)
            | Edit::Block(id, _)
            | Edit::Drawing(id, _)
            | Edit::Cel(id, _)
            | Edit::Colors(id, _) => Some(id),
        };
        (std::mem::discriminant(self), id)
    }
}

/// A named change that is applied, undone and redone as a whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Transaction {
    pub label: String,
    pub edits: Vec<Edit>,
    /// Consecutive transactions with the same key become one undo step. Use a
    /// fresh key for each drag.
    pub merge_key: Option<Id>,
}

impl Transaction {
    pub fn new(label: &str, edits: Vec<Edit>) -> Transaction {
        Transaction { label: label.into(), edits, merge_key: None }
    }
    /// Follows this with another change, made from the scene as this leaves it.
    pub fn then<E>(self, scene: &Scene, next: impl FnOnce(&Scene) -> Result<Transaction, E>) -> Result<Transaction, E> {
        let next = next(&scene.with(&self))?;
        let edits = self.edits.into_iter().chain(next.edits).collect();
        Ok(Transaction { edits, ..next })
    }
    pub fn merged(mut self, key: &Id) -> Transaction {
        self.merge_key = Some(key.clone());
        self
    }
}

/// The problems a transaction would have caused. The scene is unchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct Rejected(pub Vec<Problem>);

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let all: Vec<_> = self.0.iter().map(|p| p.to_string()).collect();
        f.write_str(&all.join("; "))
    }
}
impl std::error::Error for Rejected {}

struct Step {
    label: String,
    /// Restores the scene when applied in order.
    reverse: Vec<Edit>,
    merge_key: Option<Id>,
}

/// An open scene with its undo history.
pub struct Editor {
    scene: Scene,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Problems the scene already had. They don't block unrelated edits.
    problems: BTreeSet<Problem>,
}

impl Editor {
    pub fn new(scene: Scene) -> Editor {
        let problems = validate(&scene);
        Editor { scene, undo: vec![], redo: vec![], problems }
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    /// Replaces the project's presets, which isn't something to undo.
    pub fn set_presets(&mut self, presets: Arc<crate::Presets>) {
        self.scene.presets = presets;
    }
    /// Says which types of nodes there are. Without this, connections aren't checked.
    pub fn set_catalog(&mut self, catalog: Arc<crate::Catalog>) {
        self.scene.catalog = catalog;
    }
    /// Hands over the project's named colors, which another scene may have changed
    /// meanwhile. Steps from before that would bring back old colors, so they no
    /// longer change any.
    pub fn set_colors(&mut self, colors: Arc<ColorModels>) {
        if self.scene.colors != colors {
            for steps in [&mut self.undo, &mut self.redo] {
                for step in steps.iter_mut() {
                    step.reverse.retain(|e| !matches!(e, Edit::Colors(..)));
                }
                steps.retain(|s| !s.reverse.is_empty());
            }
        }
        self.scene.colors = colors;
    }
    pub fn problems(&self) -> &BTreeSet<Problem> {
        &self.problems
    }
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// What each step that can be undone did, the first one first, and then the
    /// ones that can be done again, the next one first.
    pub fn history(&self) -> (Vec<&str>, Vec<&str>) {
        (self.undo.iter().map(|s| &*s.label).collect(), self.redo.iter().rev().map(|s| &*s.label).collect())
    }

    /// Applies all of a transaction, or none of it if it would break the scene.
    pub fn apply(&mut self, transaction: Transaction) -> Result<(), Rejected> {
        let mut next = self.scene.clone();
        let cels: BTreeSet<Id> = transaction
            .edits
            .iter()
            .filter_map(|e| if let Edit::Cel(id, Some(_)) = e { Some(id.clone()) } else { None })
            .collect();
        let mut reverse: Vec<Edit> = transaction.edits.into_iter().map(|e| next.apply(e)).collect();
        reverse.reverse();

        let problems = validate(&next);
        let mut new: Vec<_> = problems.difference(&self.problems).cloned().collect();
        let check = |scene: &Scene, id: &Id| scene.cels.get(id).and_then(|c| validate_cel(id, c));
        new.extend(cels.iter().filter(|id| check(&self.scene, id).is_none()).filter_map(|id| check(&next, id)));
        if !new.is_empty() {
            return Err(Rejected(new));
        }
        self.scene = next;
        self.problems = problems;
        self.redo.clear();

        if transaction.merge_key.is_some()
            && let Some(last) = self.undo.last_mut()
            && last.merge_key == transaction.merge_key
        {
            // Only the oldest value of each record matters, so a long drag
            // doesn't grow the history.
            reverse.append(&mut last.reverse);
            last.reverse = keep_last(reverse);
        } else {
            self.undo.push(Step { label: transaction.label, reverse, merge_key: transaction.merge_key });
        }
        Ok(())
    }

    /// Returns false if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        let step = self.replay(step);
        self.redo.push(step);
        true
    }

    /// Returns false if there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else { return false };
        let step = self.replay(step);
        self.undo.push(step);
        true
    }

    fn replay(&mut self, step: Step) -> Step {
        let mut reverse: Vec<Edit> = step.reverse.into_iter().map(|e| self.scene.apply(e)).collect();
        reverse.reverse();
        self.problems = validate(&self.scene);
        // A later drag must not merge into a step that has been replayed.
        Step { label: step.label, reverse, merge_key: None }
    }
}

/// Keeps the last edit to each record.
fn keep_last(edits: Vec<Edit>) -> Vec<Edit> {
    let mut seen = HashSet::new();
    let keep: Vec<bool> = edits
        .iter()
        .rev()
        .map(|e| {
            let (kind, id) = e.target();
            seen.insert((kind, id.cloned()))
        })
        .collect();
    let mut keep = keep.into_iter().rev();
    edits.into_iter().filter(|_| keep.next().unwrap()).collect()
}
