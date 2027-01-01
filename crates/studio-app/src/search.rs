//! A list of things to add, under headings and with a search box.

use eframe::egui::{self, Align2, Key, Pos2, Rect, Ui, pos2, vec2};
use studio_compiler::NodeType;
use studio_model::{Node, Tag, json::Value};

/// Something in a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The heading it is under. Entries with the same one come together.
    pub group: String,
    pub name: String,
    /// Shows as a dot before the name.
    pub tag: Option<Tag>,
}

impl Entry {
    pub fn new(group: &str, name: &str) -> Entry {
        Entry { group: group.into(), name: name.into(), tag: None }
    }
    pub fn of(kind: &dyn NodeType) -> Entry {
        Entry::new(kind.group(), kind.label())
    }
}

/// The entries that fit a search, under their headings in the order that those
/// first appear. A heading that fits brings everything under it.
pub fn found<'a>(entries: &'a [Entry], text: &str) -> Vec<(&'a str, Vec<usize>)> {
    let wanted = text.trim().to_lowercase();
    let mut out: Vec<(&str, Vec<usize>)> = vec![];
    for (i, entry) in entries.iter().enumerate() {
        if !entry.name.to_lowercase().contains(&wanted) && !entry.group.to_lowercase().contains(&wanted) {
            continue;
        }
        match out.iter_mut().find(|g| g.0 == entry.group) {
            Some(group) => group.1.push(i),
            None => out.push((&entry.group, vec![i])),
        }
    }
    // Names come before headings, so that Enter adds what was typed.
    if !wanted.is_empty() {
        let named = |g: &(&str, Vec<usize>)| !g.1.iter().any(|i| entries[*i].name.to_lowercase().contains(&wanted));
        out.sort_by_key(named);
        // The very name that was typed comes first of all.
        let exact = |i: &usize| entries[*i].name.to_lowercase() != wanted;
        out.iter_mut().for_each(|g| g.1.sort_by_key(exact));
        out.sort_by_key(|g| !g.1.iter().any(|i| !exact(i)));
    }
    out
}

/// Shows a search box with a list under it, beside a point: to its right, or with
/// `left` to its left. Returns what was picked, and the area it takes up.
#[expect(clippy::too_many_arguments)]
pub fn list(
    ui: &Ui,
    id: &str,
    at: Pos2,
    left: bool,
    hint: &str,
    text: &mut String,
    fresh: &mut bool,
    entries: &[Entry],
    marked: impl Fn(usize) -> bool,
) -> (Option<usize>, Rect) {
    let screen = ui.ctx().content_rect().shrink(4.0);
    let spacing = ui.spacing();
    // Room for everything, so that the place doesn't change while typing. Without
    // this, a list near the bottom of the window would only get what is below it.
    let row = spacing.interact_size.y + spacing.item_spacing.y;
    let wanted = entries.len() as f32 * row + found(entries, "").len() as f32 * (row + 4.0);
    let height = wanted.clamp(row, (screen.height() * 0.6).max(120.0));
    let total = height + 2.0 * row + 12.0;
    let top = at.y.min(screen.bottom() - total).max(screen.top());
    let (pivot, x) = if left { (Align2::RIGHT_TOP, at.x - 3.0) } else { (Align2::LEFT_TOP, at.x) };
    let mut picked = None;
    let area = egui::Area::new(ui.scope_id().with(id)).order(egui::Order::Foreground).pivot(pivot).fixed_pos(pos2(x, top));
    let area = area.constrain_to(screen).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(180.0);
            let search = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY));
            if std::mem::take(fresh) {
                search.request_focus();
            }
            let found = found(entries, text);
            let typed = !text.trim().is_empty();
            let first = found.first().and_then(|g| g.1.first()).copied().filter(|_| typed);
            if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                picked = first;
            }
            egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                for (group, all) in &found {
                    ui.add_space(3.0);
                    ui.weak(egui::RichText::new(*group).small());
                    for i in all {
                        // Enter picks the first one that fits.
                        let on = if typed { Some(*i) == first } else { marked(*i) };
                        let dot = entries[*i].tag.map(|tag| egui::Atom::paint(vec2(13.0, 10.0), move |ui, args| crate::tags::paint_dot(ui.painter(), args.rect.center(), 4.6, crate::tags::color(tag))));
                        let name = &*entries[*i].name;
                        let button = match dot {
                            Some(dot) => egui::Button::selectable(on, (dot, name)),
                            None => egui::Button::selectable(on, name),
                        };
                        if ui.add(button.min_size(vec2(ui.available_width(), 0.0))).clicked() {
                            picked = Some(*i);
                        }
                    }
                }
                if found.is_empty() {
                    ui.weak("Nothing found");
                }
            });
        });
    });
    (picked, area.response.rect)
}

/// A list of things to add, until one is picked.
pub struct Search {
    /// Where it opened.
    pub screen: Pos2,
    /// Whether it is on the left of that, beside a menu.
    left: bool,
    /// The left side of the menu, which can open on either side of the pointer.
    edge: f32,
    hint: &'static str,
    text: String,
    fresh: bool,
}

pub enum Answer {
    Waiting,
    /// An index into the entries.
    Picked(usize),
    /// `click` is true if something else was clicked, so that click is used up.
    Closed { click: bool },
}

impl Search {
    pub fn new(screen: Pos2) -> Search {
        Search { screen, left: false, edge: screen.x, hint: "Add...", text: String::new(), fresh: true }
    }
    /// For things that are there already.
    pub fn existing(screen: Pos2) -> Search {
        Search { hint: "Place...", ..Search::new(screen) }
    }
    /// For what something can be connected to.
    pub fn connecting(screen: Pos2) -> Search {
        Search { hint: "Connect to...", ..Search::new(screen) }
    }
    /// For beside the menu of the right mouse button.
    pub fn beside_menu(screen: Pos2) -> Search {
        Search { left: true, ..Search::new(screen) }
    }

    /// Where that menu is.
    pub fn beside(&mut self, menu: Rect) {
        self.edge = menu.left().min(self.screen.x);
    }

    pub fn show(&mut self, ui: &Ui, entries: &[Entry]) -> Answer {
        let at = if self.left { pos2(self.edge, self.screen.y) } else { self.screen };
        let (picked, rect) = list(ui, "add", at, self.left, self.hint, &mut self.text, &mut self.fresh, entries, |_| false);
        let (escape, click, menu) = ui.input(|i| {
            let pressed = i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten();
            (i.key_pressed(Key::Escape), pressed.is_some_and(|p| !rect.contains(p)), i.pointer.secondary_pressed())
        });
        match picked {
            Some(i) => {
                if self.left {
                    egui::Popup::close_all(ui.ctx());
                }
                Answer::Picked(i)
            }
            // Another right click opens the menu again somewhere else.
            None if escape || click => Answer::Closed { click: click && !menu },
            None => Answer::Waiting,
        }
    }
}

/// A new node of a type, with values that suit the size of the page and the frame.
pub fn new_node(kind: &dyn NodeType, page: [u32; 2], frame: i32) -> Node {
    let mut node = Node::new(kind.id());
    node.kind_version = kind.version();
    let values = kind.starting(page.map(|n| n as f32), frame).into_iter();
    node.params = values.map(|(name, v)| (name.to_string(), Value::float(v))).collect();
    for (name, value) in kind.starting_markers() {
        node.keys.insert(name.to_string(), vec![studio_model::Key::number(frame, *value, studio_model::Ease::Hold)]);
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_come_under_the_headings_that_nodes_give() {
        let all = [Entry::new("Deform", "Curve"), Entry::new("Pegs", "Spring"), Entry::new("Deform", "Mesh"), Entry::new("Values", "Deformity")];
        assert_eq!(found(&all, ""), [("Deform", vec![0, 2]), ("Pegs", vec![1]), ("Values", vec![3])]);
        assert_eq!(found(&all, "sPr"), [("Pegs", vec![1])]);
        // A name that fits is more likely what was meant than a heading.
        assert_eq!(found(&all, "deform"), [("Values", vec![3]), ("Deform", vec![0, 2])]);
        assert!(found(&all, "zzz").is_empty());
        // So "time" is the Time node, and not the first one with a longer name.
        let all = [Entry::new("Transform", "Timed Transform"), Entry::new("Values", "Timing Marks"), Entry::new("Values", "Time")];
        assert_eq!(found(&all, "time"), [("Values", vec![2]), ("Transform", vec![0])]);
    }
}
