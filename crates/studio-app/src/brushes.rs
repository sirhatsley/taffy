//! The Brushes panel: every preset of a node's tools with a picture of what it
//! draws, the user's own ones, and all settings. What there is comes from the
//! node type: see `NodeType::presets`, `NodeType::sample` and `Tool::more`.

use crate::controls::paint_icon;
use crate::library::heading;
use crate::theme;
use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Key, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use studio_compiler::{Control, Input, NodeType, Setting, Tool};
use studio_model::json::{self, Fields, Object, Value};

const ROW: f32 = 40.0;
/// The least width of a column in the list.
const COLUMN: f32 = 225.0;
/// The size of the pictures in the list, in pixels. They show at half of it on
/// screens with an ordinary resolution.
const PICTURE: [usize; 2] = [192, 64];
const LARGE: [usize; 2] = [432, 84];
/// The most pictures to draw for each redraw, so that the program stays quick.
const DRAWN: usize = 2;
const INK: [u8; 3] = [34, 26, 32];
const FAVORITES: &str = "Favorites";
const OWN: &str = "My brushes";
const STAR: studio_compiler::Icon = studio_compiler::Icon {
    lines: &[&[
        [12.0, 3.5], [14.6, 9.0], [20.6, 9.7], [16.1, 13.7], [17.4, 19.7], [12.0, 16.7], [6.6, 19.7], [7.9, 13.7], [3.4, 9.7], [9.4, 9.0], [12.0, 3.5],
    ]],
    filled: &[],
};

/// A brush that the user saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    /// The type of the node it was made with, and the name of the tool.
    pub kind: String,
    pub tool: String,
    pub name: String,
    pub values: Object,
}

impl Own {
    pub fn read(v: Value) -> json::Result<Own> {
        let mut f = Fields::new(v)?;
        Ok(Own { kind: f.string("node")?, tool: f.string("tool")?, name: f.string("name")?, values: f.read("values", Value::into_object)? })
    }
    pub fn write(&self) -> Value {
        let text = |name: &str, value: &str| (name.to_string(), Value::text(value));
        Value::Object(vec![text("node", &self.kind), text("tool", &self.tool), text("name", &self.name), ("values".into(), Value::Object(self.values.clone()))])
    }
}

/// What is kept between sessions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub own: Vec<Own>,
    /// Names of brushes that also come first.
    pub favorites: BTreeSet<String>,
}

#[derive(Default)]
pub struct Brushes {
    pub kept: Kept,
    text: String,
    /// Shows the settings instead of the list.
    editing: bool,
    /// The brush that was picked last, for nodes that share their tool settings.
    chosen: BTreeMap<String, String>,
    /// The ones that the panel is for now.
    home: String,
    closed: BTreeSet<String>,
    /// By the settings they show, as text.
    pictures: BTreeMap<String, TextureHandle>,
    /// The one at the top, which changes often.
    now: Option<(String, TextureHandle)>,
    /// A name that is being typed, and the brush that gets it. None for a new one.
    naming: Option<(Option<String>, String)>,
}

/// What came of a redraw.
#[derive(Default)]
pub struct Outcome {
    /// A tool to use, by its name.
    pub tool: Option<&'static str>,
    pub say: Option<String>,
}

/// One brush in the list.
struct Entry {
    name: String,
    group: String,
    hint: String,
    tool: &'static str,
    values: Object,
    own: bool,
}

fn find<'a>(values: &'a Object, name: &str) -> Option<&'a Value> {
    values.iter().find(|(key, _)| key == name).map(|(_, v)| v)
}
fn put(values: &mut Object, name: &str, value: Value) {
    match values.iter_mut().find(|(key, _)| key == name) {
        Some(old) => old.1 = value,
        None => values.push((name.into(), value)),
    }
}

/// What a brush is, out of the settings of a tool: everything that isn't the
/// default, without colors and what belongs to the hand.
fn essence(tool: &Tool, values: &Object) -> Object {
    let own = tool.all_settings().filter(|s| !tool.keeps.contains(&s.name));
    own.filter_map(|s| Some((s.name.to_string(), find(values, s.name).filter(|v| !same(v, &s.default_value()))?.clone()))).collect()
}
fn same(value: &Value, default: &Option<Value>) -> bool {
    let Some(default) = default else { return true };
    match (value.as_float(), default.as_float()) {
        (Ok(a), Ok(b)) => a == b,
        _ => value == default,
    }
}
fn key(tool: &Tool, values: &Object) -> String {
    json::write(&Value::Object(essence(tool, values)))
}

/// Whether a node has the tool that a brush is for. Until version 0.2, sketches had a
/// node of their own, and brushes that were made with it are still there.
fn fits(own: &Own, kind: &dyn NodeType) -> bool {
    own.kind == kind.id() || kind.presets().iter().any(|p| p.tool == own.tool)
}

fn entries(kind: &dyn NodeType, kept: &Kept) -> Vec<Entry> {
    let own = kept.own.iter().filter(|o| fits(o, kind)).filter_map(|o| {
        let tool = kind.tools().iter().find(|t| t.name == o.tool)?;
        Some(Entry { name: o.name.clone(), group: OWN.into(), hint: "One of your brushes. Right-click to rename or delete it".into(), tool: tool.name, values: o.values.clone(), own: true })
    });
    let ready = kind.presets().iter().map(|p| Entry {
        name: p.name.into(),
        group: p.group.into(),
        hint: p.hint.into(),
        tool: p.tool,
        values: p.values.iter().map(|(name, v)| (name.to_string(), v.value())).collect(),
        own: false,
    });
    own.chain(ready).collect()
}

fn picture(ctx: &egui::Context, kind: &dyn NodeType, tool: &str, values: &Object, size: [usize; 2]) -> Option<TextureHandle> {
    let pixels = kind.sample(tool, values, INK, size)?;
    let pixels = pixels.into_iter().map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)).collect();
    Some(ctx.load_texture("brush", ColorImage::new(size, pixels), TextureOptions::LINEAR))
}
fn paper(ui: &Ui, rect: Rect, picture: Option<&TextureHandle>) {
    ui.painter().rect_filled(rect, 4.0, theme::STRONG);
    if let Some(picture) = picture {
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let size = picture.resolution_vec2();
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        ui.painter().image(picture.id(), Rect::from_center_size(rect.center(), size * scale), whole, Color32::WHITE);
    }
}

/// A control for a number, a switch or a choice of a tool.
fn control(ui: &mut Ui, setting: &Setting, values: &mut Object) {
    let label = ui.label(setting.label);
    if !setting.hint.is_empty() {
        label.on_hover_text(setting.hint);
    }
    let stored = find(values, setting.name).cloned();
    match setting.input {
        Input::Number { default, min, max, speed } => {
            let before = stored.and_then(|v| v.as_float().ok()).unwrap_or(default);
            let mut now = before;
            let response = if setting.control == Control::Field {
                ui.add(egui::DragValue::new(&mut now).range(min..=max).speed(speed).max_decimals(0))
            } else {
                ui.spacing_mut().slider_width = (ui.available_width() - 56.0).clamp(60.0, 220.0);
                ui.add(egui::Slider::new(&mut now, min..=max).logarithmic(setting.control == Control::Logarithmic).max_decimals(1))
            };
            if response.double_clicked() {
                now = default;
            }
            response.on_hover_text(format!("{}\nDouble-click for the default", setting.hint).trim_start());
            if now != before {
                put(values, setting.name, Value::float(now));
            }
        }
        Input::Switch { default } => {
            let mut on = stored.and_then(|v| v.as_bool().ok()).unwrap_or(default);
            if ui.checkbox(&mut on, "").on_hover_text(setting.hint).changed() {
                put(values, setting.name, Value::Bool(on));
            }
        }
        Input::Choice { options } => {
            let before = options.iter().position(|o| stored.as_ref().is_some_and(|v| v.as_str() == Ok(*o))).unwrap_or(0);
            let mut now = before;
            egui::ComboBox::from_id_salt(setting.name).width(120.0).selected_text(options[before]).show_ui(ui, |ui| {
                for (i, option) in options.iter().enumerate() {
                    ui.selectable_value(&mut now, i, *option);
                }
            });
            if now != before {
                put(values, setting.name, Value::text(options[now]));
            }
        }
        // The bar at the top has the color.
        _ => {}
    }
}

impl Brushes {
    /// The name of the brush that was picked last, and whether it was changed since.
    /// `home` stands for the nodes that share these values.
    pub fn name(&self, home: &str, kind: &dyn NodeType, tool: &Tool, values: &Object) -> (String, bool) {
        let all = entries(kind, &self.kept);
        let chosen = self.chosen.get(home).and_then(|name| all.iter().find(|e| e.name == *name && e.tool == tool.name));
        let now = key(tool, values);
        // Without having picked one, it still can be one of these.
        let Some(entry) = chosen.or_else(|| all.iter().find(|e| e.tool == tool.name && key(tool, &e.values) == now)) else { return ("Custom".into(), false) };
        (entry.name.clone(), key(tool, &entry.values) != now)
    }
    /// The settings came from somewhere else, such as a stroke.
    pub fn forget(&mut self, home: &str) {
        self.chosen.remove(home);
    }

    fn choose(&mut self, kind: &dyn NodeType, entry: &Entry, values: &mut Object, out: &mut Outcome) {
        if let Some(tool) = kind.tools().iter().find(|t| t.name == entry.tool) {
            tool.apply(&entry.values, values);
            self.chosen.insert(self.home.clone(), entry.name.clone());
            out.tool = Some(tool.name);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, home: &str, kind: &dyn NodeType, values: &mut Object) -> Outcome {
        let mut out = Outcome::default();
        self.home = home.into();
        // The tool that the brushes are for.
        let Some(tool) = kind.presets().first().and_then(|p| kind.tools().iter().find(|t| t.name == p.tool)) else { return out };
        egui::Frame::NONE.inner_margin(8.0).show(ui, |ui| {
            self.head(ui, kind, tool, values, &mut out);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.editing, false, "Library");
                ui.selectable_value(&mut self.editing, true, "Settings");
                if !self.editing {
                    ui.add(egui::TextEdit::singleline(&mut self.text).hint_text("Search...").desired_width(f32::INFINITY));
                }
            });
            ui.add_space(4.0);
            if self.editing {
                self.settings(ui, tool, values);
            } else {
                self.list(ui, kind, values, &mut out);
            }
        });
        out
    }

    /// The brush as it is now, and what can be done with it.
    fn head(&mut self, ui: &mut Ui, kind: &dyn NodeType, tool: &Tool, values: &mut Object, out: &mut Outcome) {
        let now = key(tool, values);
        if self.now.as_ref().is_none_or(|n| n.0 != now)
            && let Some(picture) = picture(ui.ctx(), kind, tool.name, values, LARGE)
        {
            self.now = Some((now, picture));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
        paper(ui, rect, self.now.as_ref().map(|n| &n.1));
        ui.add_space(2.0);
        let (name, changed) = self.name(&self.home, kind, tool, values);
        let own = self.kept.own.iter().position(|o| o.name == name && fits(o, kind));
        if let Some((which, text)) = &mut self.naming {
            let edit = ui.add(egui::TextEdit::singleline(text).hint_text("Name of the brush").desired_width(f32::INFINITY));
            if edit.lost_focus() {
                let (which, text) = (which.clone(), text.trim().to_string());
                self.naming = None;
                if !ui.input(|i| i.key_pressed(Key::Escape)) && !text.is_empty() {
                    self.named(kind, tool, values, which, text, out);
                }
            } else if !edit.has_focus() {
                edit.request_focus();
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let title = if changed { format!("{name} (changed)") } else { name.clone() };
            ui.label(RichText::new(title).font(theme::bold(12.5)).color(theme::STRONG));
            if ui.button("Save as...").on_hover_text("Keep these settings as a brush of your own").clicked() {
                self.naming = Some((None, if changed { format!("{name} 2") } else { String::new() }));
            }
            if let Some(i) = own.filter(|_| changed)
                && ui.button("Update").on_hover_text("Change your brush to these settings").clicked()
            {
                self.kept.own[i].values = essence(tool, values);
            }
            if changed && ui.button("Reset").on_hover_text("Go back to the brush as it was saved").clicked()
                && let Some(entry) = entries(kind, &self.kept).iter().find(|e| e.name == name)
            {
                self.choose(kind, entry, values, out);
            }
            ui.menu_button("More", |ui| {
                if ui.button("Import brushes...").clicked() {
                    ui.close();
                    if let Some(file) = rfd::FileDialog::new().set_title("Import brushes").add_filter("Brushes", &["json"]).pick_file() {
                        out.say = Some(self.import(&file).unwrap_or_else(|e| format!("These brushes could not be read. {e}")));
                    }
                }
                if ui.add_enabled(!self.kept.own.is_empty(), egui::Button::new("Export my brushes...")).clicked() {
                    ui.close();
                    if let Some(file) = rfd::FileDialog::new().set_title("Export my brushes").set_file_name("brushes.json").add_filter("Brushes", &["json"]).save_file() {
                        let done = std::fs::write(&file, write(&self.kept.own));
                        out.say = Some(done.map_or_else(|e| format!("The brushes could not be saved. {e}"), |()| "Your brushes were saved".into()));
                    }
                }
            });
        });
    }

    /// Saves a new brush, or gives one another name.
    fn named(&mut self, kind: &dyn NodeType, tool: &Tool, values: &Object, which: Option<String>, name: String, out: &mut Outcome) {
        if which.as_deref() == Some(&*name) {
            return;
        }
        if entries(kind, &self.kept).iter().any(|e| e.name == name) {
            out.say = Some(format!("There is already a brush called \"{name}\""));
            return;
        }
        match which {
            Some(old) => {
                for own in self.kept.own.iter_mut().filter(|o| o.name == old && fits(o, kind)) {
                    own.name = name.clone();
                }
                if self.kept.favorites.remove(&old) {
                    self.kept.favorites.insert(name.clone());
                }
                self.chosen.values_mut().filter(|n| **n == old).for_each(|n| n.clone_from(&name));
            }
            None => {
                self.kept.own.push(Own { kind: kind.id().into(), tool: tool.name.into(), name: name.clone(), values: essence(tool, values) });
                self.chosen.insert(self.home.clone(), name);
            }
        }
    }

    /// Adds the brushes in a file. Those with a name that is taken get another one.
    fn import(&mut self, file: &Path) -> Result<String, String> {
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        let new = read(&text).map_err(|e| e.to_string())?;
        let count = new.len();
        for mut own in new {
            if self.kept.own.contains(&own) {
                continue;
            }
            let taken = |name: &str| self.kept.own.iter().any(|o| o.name == name);
            if taken(&own.name) {
                own.name = (2..).map(|n| format!("{} {n}", own.name)).find(|n| !taken(n)).unwrap_or_default();
            }
            self.kept.own.push(own);
        }
        Ok(if count == 1 { "1 brush was imported".into() } else { format!("{count} brushes were imported") })
    }

    fn list(&mut self, ui: &mut Ui, kind: &dyn NodeType, values: &mut Object, out: &mut Outcome) {
        let all = entries(kind, &self.kept);
        let wanted = self.text.trim().to_lowercase();
        let fits = |e: &&Entry| [&e.name, &e.group, &e.hint].iter().any(|t| t.to_lowercase().contains(&wanted));
        let mut groups: Vec<(&str, Vec<&Entry>)> = vec![];
        if wanted.is_empty() {
            let favorites: Vec<&Entry> = all.iter().filter(|e| self.kept.favorites.contains(&e.name)).collect();
            if !favorites.is_empty() {
                groups.push((FAVORITES, favorites));
            }
        }
        for entry in all.iter().filter(fits) {
            match groups.iter_mut().find(|g| g.0 == entry.group) {
                Some(group) => group.1.push(entry),
                None => groups.push((&entry.group, vec![entry])),
            }
        }
        let mut left = DRAWN;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if groups.is_empty() {
                ui.weak("Nothing found");
            }
            for (group, entries) in groups {
                let open = !wanted.is_empty() || !self.closed.contains(group);
                if heading(ui, group, entries.len(), open).clicked() && !self.closed.remove(group) {
                    self.closed.insert(group.into());
                }
                if !open {
                    continue;
                }
                let columns = ((ui.available_width() / COLUMN) as usize).max(1);
                let width = ui.available_width() / columns as f32;
                for entries in entries.chunks(columns) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for entry in entries {
                            self.row(ui, kind, group, entry, width, values, &mut left, out);
                        }
                    });
                }
            }
        });
    }

    #[expect(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, kind: &dyn NodeType, group: &str, entry: &Entry, width: f32, values: &mut Object, left: &mut usize, out: &mut Outcome) {
        let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &entry.name));
        if !ui.is_rect_visible(rect) {
            return;
        }
        let chosen = self.chosen.get(&self.home) == Some(&entry.name);
        theme::paint_row(ui, rect, &response, chosen);
        let Some(tool) = kind.tools().iter().find(|t| t.name == entry.tool) else { return };
        let key = key(tool, &entry.values);
        if !self.pictures.contains_key(&key) {
            if *left == 0 {
                ui.ctx().request_repaint();
            } else if let Some(new) = picture(ui.ctx(), kind, tool.name, &entry.values, PICTURE) {
                *left -= 1;
                self.pictures.insert(key.clone(), new);
            }
        }
        let place = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(96.0, ROW - 8.0));
        paper(ui, place, self.pictures.get(&key));
        if chosen {
            ui.painter().rect_stroke(place, 4.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Outside);
        }
        let name = pos2(place.right() + 9.0, rect.center().y);
        ui.painter_at(rect.with_max_x(rect.right() - 26.0)).text(name, Align2::LEFT_CENTER, &entry.name, FontId::proportional(12.5), theme::TEXT);
        let favorite = self.kept.favorites.contains(&entry.name);
        if favorite && group != FAVORITES || ui.rect_contains_pointer(rect) {
            let place = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(22.0, ROW));
            let star = ui.interact(place, response.id.with("favorite"), Sense::click());
            paint_icon(ui.painter(), place.center(), 0.6, &STAR, if favorite { theme::ACCENT } else if star.hovered() { theme::STRONG } else { theme::WEAK });
            if star.on_hover_text(if favorite { "Not a favorite any more" } else { "Keep at the top, as a favorite" }).clicked() && !self.kept.favorites.remove(&entry.name) {
                self.kept.favorites.insert(entry.name.clone());
            }
        }
        if response.clicked() {
            self.choose(kind, entry, values, out);
        }
        if entry.own {
            response.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    self.naming = Some((Some(entry.name.clone()), entry.name.clone()));
                    ui.close();
                }
                if ui.button("Delete").clicked() {
                    self.kept.own.retain(|o| o.name != entry.name || !fits(o, kind));
                    self.kept.favorites.remove(&entry.name);
                    ui.close();
                }
            });
        }
        response.on_hover_text(&entry.hint);
    }

    fn settings(&mut self, ui: &mut Ui, tool: &Tool, values: &mut Object) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let grid = |ui: &mut Ui, name: &str, settings: &[Setting], values: &mut Object| {
                egui::Grid::new(name).num_columns(2).min_col_width(74.0).spacing([8.0, 5.0]).show(ui, |ui| {
                    for setting in settings.iter().filter(|s| !matches!(s.input, Input::Color { .. })) {
                        control(ui, setting, values);
                        ui.end_row();
                    }
                });
            };
            grid(ui, "brush", tool.settings, values);
            for section in tool.more {
                let matters = (section.matters)(values);
                let title = RichText::new(section.label).color(if matters { theme::TEXT } else { theme::WEAK });
                egui::CollapsingHeader::new(title).id_salt(section.label).default_open(matters).show(ui, |ui| {
                    ui.add_enabled_ui(matters, |ui| grid(ui, section.label, section.settings, values));
                });
            }
        });
    }
}

/// A file with brushes.
fn write(all: &[Own]) -> String {
    json::write(&Value::Object(vec![("brushes".into(), Value::Array(all.iter().map(Own::write).collect()))]))
}
fn read(text: &str) -> json::Result<Vec<Own>> {
    Fields::new(json::parse(text)?)?.read("brushes", |v| json::list_owned(v, Own::read))
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_compiler::Registry;
    use studio_model::commands as cmd;

    #[test]
    fn own_brushes_are_saved_renamed_and_imported() {
        let registry = Registry::builtin();
        let kind = registry.get(cmd::STROKE, 1).unwrap();
        let tool = &kind.tools()[0];
        let (mut brushes, mut out) = (Brushes::default(), Outcome::default());
        let mut values: Object = vec![("color".into(), Value::Null), ("smoothing".into(), Value::float(40.0))];
        assert_eq!(brushes.name("", kind, tool, &values), ("Round".into(), false));
        let all = entries(kind, &brushes.kept);
        let charcoal = all.iter().find(|e| e.name == "Charcoal").unwrap();
        brushes.choose(kind, charcoal, &mut values, &mut out);
        assert_eq!((brushes.name("", kind, tool, &values), out.tool), (("Charcoal".into(), false), Some("brush")));
        // What belongs to the hand stays as it is, and so does the color.
        assert_eq!((find(&values, "smoothing"), find(&values, "color")), (Some(&Value::float(40.0)), Some(&Value::Null)));
        put(&mut values, "wet", Value::float(20.0));
        assert_eq!(brushes.name("", kind, tool, &values), ("Charcoal".into(), true));
        brushes.named(kind, tool, &values, None, "Charcoal".into(), &mut out);
        assert!(out.say.take().is_some() && brushes.kept.own.is_empty());
        brushes.named(kind, tool, &values, None, "Mine".into(), &mut out);
        assert_eq!((brushes.name("", kind, tool, &values), brushes.kept.own.len()), (("Mine".into(), false), 1));
        assert!(find(&brushes.kept.own[0].values, "color").is_none() && find(&brushes.kept.own[0].values, "smoothing").is_none());
        brushes.named(kind, tool, &values, Some("Mine".into()), "Other".into(), &mut out);
        assert_eq!(brushes.name("", kind, tool, &values).0, "Other");
        // Going back to a plain brush leaves nothing of it.
        brushes.choose(kind, &all[0], &mut values, &mut out);
        assert!(essence(tool, &values).is_empty());

        let file = std::env::temp_dir().join(format!("brushes-{}.json", studio_model::Id::new("t")));
        std::fs::write(&file, write(&brushes.kept.own)).unwrap();
        assert_eq!(read(&write(&brushes.kept.own)), Ok(brushes.kept.own.clone()));
        brushes.import(&file).unwrap();
        assert_eq!(brushes.kept.own.len(), 1);
        brushes.kept.own[0].values.clear();
        brushes.import(&file).unwrap();
        assert_eq!(brushes.kept.own.iter().map(|o| &*o.name).collect::<Vec<_>>(), ["Other", "Other 2"]);
        std::fs::write(&file, "nonsense").unwrap();
        assert!(brushes.import(&file).is_err());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn the_panel_draws_every_part() {
        let registry = Registry::builtin();
        let kind = registry.get(cmd::STROKE, 1).unwrap();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let (mut brushes, mut values) = (Brushes::default(), vec![]);
        for editing in [false, true] {
            brushes.editing = editing;
            for _ in 0..3 {
                let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(280.0, 900.0)));
                let mut output = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| drop(brushes.ui(ui, "", kind, &mut values)));
                output.textures_delta.clear();
            }
        }
        assert!(brushes.now.is_some() && brushes.pictures.len() >= 4, "{}", brushes.pictures.len());
        assert!(essence(&kind.tools()[0], &values).is_empty(), "showing the settings changed them: {values:?}");
    }
}
