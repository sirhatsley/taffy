//! The window for plugins: what is installed, importing more, and turning them on
//! and off. It works without a project too, so that a plugin that stops the graphics
//! card can be turned off before anything is opened.

use crate::app::Open;
use crate::theme;
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};
use studio_compiler::Registry;
use studio_model::Scene;
use studio_plugins::{FILE_TYPES, Installed, Package, Plugins, Replaces, missing};

/// Seconds between looking whether the author of a linked plugin has changed it.
const LOOK: f64 = 0.5;

const SAFE: &str = "Plugins only have shaders. They can't read your files or use the internet, but a slow one can make the picture slow.";

/// Something that needs an answer first.
enum Ask {
    Install { package: Box<Package>, replaces: Replaces },
    Remove { id: String, name: String },
}

/// What the user did in the list.
enum Wish {
    Import,
    Link,
    Turn(String, bool),
    Remove(String, String),
}

pub struct Manager {
    pub show: bool,
    plugins: Plugins,
    /// The node types with those of the plugins, as of the last change.
    registry: Registry,
    asking: Option<Ask>,
    /// How the last thing went, and whether it went well.
    said: Option<(String, bool)>,
    looked: f64,
    /// Whether the open project has other node types than these.
    changed: bool,
}

/// Whether a file can only be a plugin.
pub fn is_plugin(path: &Path) -> bool {
    path.is_file() && path.extension().and_then(|e| e.to_str()).is_some_and(|e| FILE_TYPES.iter().any(|t| e.eq_ignore_ascii_case(t)))
}

impl Manager {
    pub fn new(plugins: Plugins) -> Manager {
        Manager { show: false, registry: plugins.registry(), plugins, asking: None, said: None, looked: 0.0, changed: false }
    }

    pub fn registry(&self) -> Registry {
        self.registry.clone()
    }
    /// Call after the list of plugins changed.
    fn change(&mut self) {
        self.registry = self.plugins.registry();
        self.changed = true;
    }

    /// Reads a plugin, and asks whether to install it.
    pub fn import(&mut self, path: &Path) {
        self.show = true;
        match Package::read(path) {
            Ok(package) => {
                let replaces = self.plugins.replaces(&package);
                (self.asking, self.said) = (Some(Ask::Install { package: Box::new(package), replaces }), None);
            }
            Err(e) => {
                let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                self.said = Some((format!("{name} can't be imported.\n{e}"), false));
            }
        }
    }

    fn done(&mut self, result: Result<(), String>, good: String) {
        // Even if saving failed, the list may be different.
        self.change();
        self.said = Some(match result {
            Ok(()) => (good, true),
            Err(e) => (e, false),
        });
    }

    fn link(&mut self, path: &Path) {
        let result = self.plugins.link(path);
        self.done(result, "The plugin is used from its folder. Changes that you save there show right away".into());
    }

    /// Notices changes to linked plugins. Returns something to tell the user.
    fn look(&mut self, ctx: &egui::Context, now: f64) -> Option<String> {
        if !self.plugins.all().iter().any(|p| p.linked.is_some()) {
            return None;
        }
        ctx.request_repaint_after_secs(LOOK as f32);
        if now - self.looked < LOOK {
            return None;
        }
        self.looked = now;
        let news = self.plugins.refresh();
        let first = news.first()?;
        self.change();
        self.said = None;
        let plugin = self.plugins.get(first)?;
        Some(match &plugin.problem {
            Some(_) => format!("{} has a mistake now, so the last version that worked is used. File > Plugins... says what is wrong", plugin.name()),
            None => format!("{} was loaded again", plugin.name()),
        })
    }

    /// Shows the window if it is open, and hands changes over to the open project.
    pub fn ui(&mut self, ui: &Ui, mut open: Option<&mut Open>, now: f64) {
        let news = self.look(ui.ctx(), now);
        if let (Some(news), Some(open)) = (news, &mut open) {
            open.say(news);
        }
        if self.show {
            let scene = open.as_ref().map(|o| o.editor.scene().clone());
            let wish = self.window(ui, scene.as_ref());
            if let Some(wish) = wish {
                self.grant(wish);
            }
        }
        self.ask(ui.ctx());
        // Not in the middle of a stroke, which belongs to a node as it was.
        if self.changed
            && let Some(open) = open.filter(|o| !o.controls.holding())
        {
            open.set_registry(self.registry());
            self.changed = false;
        }
    }

    fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::Import => {
                let dialog = rfd::FileDialog::new().set_title("Import a plugin").add_filter("Plugins", &FILE_TYPES);
                if let Some(file) = dialog.pick_file() {
                    self.import(&file);
                }
            }
            Wish::Link => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Choose the folder with the plugin.json").pick_folder() {
                    self.link(&dir);
                }
            }
            Wish::Turn(id, on) => {
                let result = self.plugins.set_on(&id, on);
                self.change();
                self.said = result.err().map(|e| (e, false));
            }
            Wish::Remove(id, name) => self.asking = Some(Ask::Remove { id, name }),
        }
    }

    fn window(&mut self, ui: &Ui, scene: Option<&Scene>) -> Option<Wish> {
        let (mut show, mut wish) = (true, None);
        let center = ui.ctx().content_rect().center();
        egui::Window::new("Plugins").order(egui::Order::Foreground).open(&mut show).collapsible(false).resizable([false, true]).default_width(460.0).default_height(420.0).pivot(egui::Align2::CENTER_CENTER).default_pos(center).show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            ui.horizontal(|ui| {
                if theme::main_button(ui, "Import plugin...").on_hover_text("Choose a .taffyplugin or .zip file. You can also drop one on the window").clicked() {
                    wish = Some(Wish::Import);
                }
                if ui.button("Use a folder...").on_hover_text("For making plugins: uses the files where they are, and loads them again when you save one").clicked() {
                    wish = Some(Wish::Link);
                }
            });
            if let Some((text, good)) = &self.said {
                ui.add_space(4.0);
                let color = if *good { ui.visuals().text_color() } else { ui.visuals().warn_fg_color };
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                if let Some(scene) = scene {
                    self.needed(ui, scene, &mut wish);
                }
                for plugin in self.plugins.all() {
                    card(ui, |ui| entry(ui, plugin, &mut wish));
                }
                if self.plugins.all().is_empty() {
                    ui.add_space(10.0);
                    ui.label("There are no plugins yet.");
                    ui.weak("A plugin adds nodes to Taffy. They show in the Node Library and in every list of nodes, like the ones that come with it.");
                    ui.add_space(10.0);
                }
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(SAFE).color(theme::WEAK).size(11.0)).wrap());
            });
        });
        self.show = show;
        wish
    }

    /// The plugins that the open scene uses and that aren't there.
    fn needed(&self, ui: &mut Ui, scene: &Scene, wish: &mut Option<Wish>) {
        let missing = missing(scene, &self.registry);
        if missing.is_empty() {
            return;
        }
        card(ui, |ui| {
            ui.colored_label(ui.visuals().warn_fg_color, "This scene has nodes that aren't available");
            for (id, nodes) in &missing {
                ui.horizontal_wrapped(|ui| {
                    let here = self.plugins.get(id);
                    ui.label(RichText::new(here.map_or(&**id, Installed::name)).font(theme::bold(12.5)));
                    ui.weak(nodes.iter().map(String::as_str).collect::<Vec<_>>().join(", "));
                    match here {
                        None => drop(ui.weak("- not installed")),
                        Some(p) if !p.on => {
                            if ui.small_button("Turn on").clicked() {
                                *wish = Some(Wish::Turn(id.clone(), true));
                            }
                        }
                        Some(_) => drop(ui.weak("- not in the version that is installed")),
                    }
                });
            }
            ui.weak("They keep their settings and connections until then.");
        });
    }

    fn ask(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.asking else { return };
        let answer = theme::modal(egui::Id::unique("plugin")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            let yes = match ask {
                Ask::Install { package, replaces } => {
                    install(ui, package, replaces);
                    if *replaces == Replaces::Nothing { "Install" } else { "Replace" }
                }
                Ask::Remove { id, name } => {
                    ui.label(format!("Remove \"{name}\"?"));
                    ui.weak(match self.plugins.get(id).is_some_and(|p| p.linked.is_some()) {
                        true => "It is only taken off the list. Your folder stays as it is.",
                        false => "Its files are deleted. Scenes that use it keep its nodes and their settings, but don't show them until it is installed again.",
                    });
                    "Remove"
                }
            };
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let yes = theme::main_button(ui, yes).clicked().then_some(true);
                let no = ui.button("Cancel").clicked().then_some(false);
                yes.or(no)
            })
            .inner
        });
        match answer.inner.or(answer.should_close().then_some(false)) {
            None => {}
            Some(false) => self.asking = None,
            Some(true) => match self.asking.take() {
                Some(Ask::Install { package, .. }) => {
                    let result = self.plugins.install(&package);
                    let count = package.labels().len();
                    self.done(result, format!("\"{}\" is installed. Its {} in the Node Library", package.about.name, if count == 1 { "node is".into() } else { format!("{count} nodes are") }));
                }
                Some(Ask::Remove { id, name }) => {
                    let result = self.plugins.remove(&id);
                    self.done(result, format!("\"{name}\" was removed"));
                }
                None => {}
            },
        }
    }
}

fn card(ui: &mut Ui, inside: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE.fill(theme::RAISED).corner_radius(8.0).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        inside(ui);
    });
    ui.add_space(2.0);
}

/// Who made something, if that is known.
fn by(package: &Package) -> String {
    let a = &package.about;
    [(!a.author.is_empty()).then(|| format!("by {}", a.author)), (!a.license.is_empty()).then(|| a.license.clone())].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn nodes(package: &Package) -> String {
    let all = package.labels();
    format!("{}: {}", if all.len() == 1 { "Node" } else { "Nodes" }, all.join(", "))
}

fn wrapped(ui: &mut Ui, text: impl Into<RichText>) {
    ui.add(egui::Label::new(text.into()).wrap());
}

fn entry(ui: &mut Ui, plugin: &Installed, wish: &mut Option<Wish>) {
    ui.horizontal(|ui| {
        let mut on = plugin.on;
        let title = RichText::new(plugin.name()).font(theme::bold(13.0)).color(if on { theme::STRONG } else { theme::WEAK });
        if ui.checkbox(&mut on, title).on_hover_text(if plugin.on { "Turn it off" } else { "Turn it on" }).changed() {
            *wish = Some(Wish::Turn(plugin.id.clone(), on));
        }
        if let Some(p) = &plugin.package {
            ui.weak(p.about.version.to_string());
            ui.weak(by(p));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Remove").clicked() {
                *wish = Some(Wish::Remove(plugin.id.clone(), plugin.name().into()));
            }
        });
    });
    if let Some(p) = &plugin.package {
        if !p.about.about.is_empty() {
            wrapped(ui, &p.about.about);
        }
        wrapped(ui, RichText::new(nodes(p)).color(theme::WEAK));
        if !p.about.website.is_empty() {
            ui.hyperlink(&p.about.website);
        }
    }
    if let Some(dir) = &plugin.linked {
        wrapped(ui, RichText::new(format!("Used from {}", dir.display())).color(theme::WEAK).size(11.0));
        // These are for its author.
        for warning in plugin.package.iter().flat_map(|p| &p.warnings) {
            wrapped(ui, RichText::new(warning).color(theme::WEAK).size(11.0));
        }
    }
    if let Some(problem) = &plugin.problem {
        let what = if plugin.package.is_some() { "It has a mistake now, so the last version that worked is used:" } else { "It can't be used:" };
        wrapped(ui, RichText::new(format!("{what}\n{problem}")).color(ui.visuals().warn_fg_color));
    }
}

fn install(ui: &mut Ui, package: &Package, replaces: &Replaces) {
    let a = &package.about;
    ui.label(RichText::new(format!("{} {}", a.name, a.version)).font(theme::bold(15.0)).color(theme::STRONG));
    let by = by(package);
    if !by.is_empty() {
        ui.weak(by);
    }
    if !a.about.is_empty() {
        wrapped(ui, &a.about);
    }
    wrapped(ui, RichText::new(nodes(package)).color(theme::WEAK));
    let Replaces::Installed { version, gone } = replaces else { return };
    ui.add_space(6.0);
    wrapped(ui, match version {
        Some(v) if *v > a.version => format!("This is older than the version that is installed, which is {v}."),
        Some(v) if *v == a.version => "This version is installed already. It is replaced with this file.".into(),
        Some(v) => format!("This replaces version {v}."),
        None => "This replaces the one that is installed and can't be read.".into(),
    });
    if !gone.is_empty() {
        let text = format!("It no longer has some nodes. Scenes with these won't show them:\n{}", gone.join("\n"));
        wrapped(ui, RichText::new(text).color(ui.visuals().warn_fg_color));
    }
}

/// The plugins of this user.
pub fn installed(dir: Option<PathBuf>) -> Manager {
    Manager::new(Plugins::load(dir))
}

impl Open {
    /// Goes on with other types of nodes, after plugins changed. Nothing in the scene
    /// changes, and undo still works.
    pub fn set_registry(&mut self, registry: Registry) {
        self.compiler.set_registry(registry);
        let catalog = std::sync::Arc::new(self.compiler.registry().catalog());
        if let Some(saved) = &mut self.saved {
            saved.catalog = catalog.clone();
        }
        self.editor.set_catalog(catalog);
        self.update_nodes();
        self.changed();
    }

    /// Updates nodes whose version isn't there any more, such as after a plugin was
    /// updated. It can be undone, in case the old version comes back.
    pub fn update_nodes(&mut self) {
        if let Some(change) = studio_model::upgrade(self.editor.scene()) {
            self.apply(Ok::<_, String>(change));
            self.say("Some nodes were updated to the version that is installed now");
        }
    }

    #[cfg(test)]
    fn compiler_has(&self, kind: &str) -> bool {
        self.compiler.registry().newest(kind).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Id, Node, commands as cmd};

    /// Redraws a window, and returns all the text in it with its place.
    fn redraw(ctx: &egui::Context, manager: &mut Manager, open: &mut Open, time: f64, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0)));
        let input = egui::RawInput { screen_rect, events, time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| manager.ui(ui, Some(&mut *open), time));
        output.textures_delta.clear();
        let mut all = vec![];
        for shape in output.shapes {
            if let egui::Shape::Text(text) = shape.shape {
                all.push((text.galley.text().to_string(), text.pos + text.galley.size() / 2.0));
            }
        }
        all
    }

    #[test]
    fn plugins_come_and_go_while_a_project_is_open() {
        let dir = std::env::temp_dir().join(format!("studio-app-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        let mut open = Open::empty(&dir);
        let mut manager = installed(Some(dir.join("plugins")));
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut time = 0.0;
        let mut show = |manager: &mut Manager, open: &mut Open, click: Option<&str>| {
            for _ in 0..3 {
                time += 1.0;
                redraw(&ctx, manager, open, time, vec![]);
            }
            let all = redraw(&ctx, manager, open, time + 0.1, vec![]);
            if let Some(name) = click {
                let at = all.iter().rev().find(|t| t.0 == name).unwrap_or_else(|| panic!("no {name}: {all:?}")).1;
                redraw(&ctx, manager, open, time + 0.2, vec![egui::Event::PointerMoved(at)]);
                for (i, pressed) in [true, false].into_iter().enumerate() {
                    let event = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                    redraw(&ctx, manager, open, time + 0.3 + i as f64 / 20.0, vec![event]);
                }
                redraw(&ctx, manager, open, time + 0.5, vec![]);
            }
            all.into_iter().map(|t| t.0).collect::<Vec<_>>().join("\n")
        };
        let has = |open: &Open| open.compiler_has("taffy-examples.sunburst");

        // It asks first.
        manager.import(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/taffy-examples"));
        let text = show(&mut manager, &mut open, None);
        assert!(text.contains("Taffy Examples 1.0.0") && !has(&open), "{text}");
        show(&mut manager, &mut open, Some("Install"));
        assert!(has(&open));

        let node = Node::new("taffy-examples.sunburst");
        let change = cmd::add_graph_node(open.editor.scene(), &Id::root(), node, [0.0; 2]).map(|t| t.0);
        assert!(open.apply(change));
        let nodes = open.editor.scene().nodes.len();

        // Turned off, the scene keeps the node and says what is missing.
        show(&mut manager, &mut open, Some("Taffy Examples"));
        assert!(!has(&open));
        let text = show(&mut manager, &mut open, Some("Turn on"));
        assert!(text.contains("aren't available") && text.contains("sunburst"), "{text}");
        assert!(has(&open));
        assert_eq!(open.editor.scene().nodes.len(), nodes);

        show(&mut manager, &mut open, Some("Remove"));
        let text = show(&mut manager, &mut open, Some("Remove"));
        assert!(text.contains("Remove \"Taffy Examples\"?"), "{text}");
        assert!(!has(&open));
        assert!(show(&mut manager, &mut open, None).contains("not installed"));
        // Undo goes on as if nothing had happened.
        open.undo(false);
        assert_eq!(open.editor.scene().nodes.len(), nodes - 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
