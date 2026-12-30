//! Shows the panels where the workspace has them, and lets the user move them:
//! drag a tab to move a panel, the bar beside the tabs to move all of them, and
//! the lines between panels to resize them.

use crate::theme;
use crate::workspace::{Arranged, Divider, Float, GAP, Group, Layout, Panel, Side, Target, Workspaces};
use eframe::egui::{self, Color32, CursorIcon, Id, Key, LayerId, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};
use std::collections::BTreeMap;

/// The height of the bar with tabs.
const TABS: f32 = 26.0;
/// The handle at the start of a bar.
const GRIP: f32 = 14.0;
/// How close to the edge of the window is along that whole edge.
const NEAR: f32 = 14.0;
/// The smallest that something floating can be.
const SMALLEST: Vec2 = vec2(200.0, 140.0);

#[derive(Default)]
pub struct Dock {
    drag: Option<Drag>,
    /// The line that is dragged, and where it and the part before it started.
    resizing: Option<(Divider, f32, f32)>,
    /// What it was like before and after a panel was closed.
    closed: BTreeMap<Panel, (Layout, Layout)>,
    /// The name for a workspace, and whether it is a new name for this one.
    naming: Option<(String, bool)>,
    deleting: bool,
}

struct Drag {
    group: Group,
}

/// A group on the screen.
struct Shown {
    group: Group,
    rect: Rect,
    /// The layer of something that floats.
    layer: Option<LayerId>,
    tabs: Vec<Rect>,
}

/// What the user asked for. It happens after everything is drawn.
enum Wish {
    Show(Panel),
    Close(Panel),
    /// Lets it float, or puts it back.
    Free(Panel, Rect),
    Dock(Panel),
    Drag(Group),
    /// Moves or resizes something that floats.
    Place(Panel, Vec2, Vec2),
}

fn floating_layers() -> Id {
    Id::unique("floating panels")
}
/// Whether a layer is a floating panel, and not something like a menu.
pub fn is_floating(ctx: &egui::Context, layer: LayerId) -> bool {
    ctx.data(|d| d.get_temp::<Vec<LayerId>>(floating_layers())).is_some_and(|all| all.contains(&layer))
}

impl Dock {
    /// Shows every panel. `draw` adds what is in one.
    pub fn show(&mut self, ui: &mut Ui, layout: &mut Layout, draw: &mut dyn FnMut(&mut Ui, Panel)) {
        let room = ui.available_rect_before_wrap();
        ui.painter().rect_filled(room, 0.0, theme::LINE);
        let Arranged { groups, dividers } = layout.arrange(room);
        let mut wishes = vec![];
        let mut shown = vec![];
        for divider in &dividers {
            self.divider(ui, layout, room, divider);
        }
        // The picture comes last, so that it has what the others changed.
        let (picture, others): (Vec<_>, Vec<_>) = groups.into_iter().partition(|(g, _)| g.panel() == Panel::Picture);
        for (group, rect) in others {
            shown.push(if group.is_bar() { bar(ui, group, rect, &mut wishes, draw) } else { tabs(ui, group, rect, None, &mut wishes, draw) });
        }
        let mut layers = vec![];
        for float in &layout.floats {
            let floating = floating(ui, float, room, &mut wishes, draw);
            layers.extend(floating.layer);
            shown.push(floating);
        }
        ui.ctx().data_mut(|d| d.insert_temp(floating_layers(), layers));
        for (group, rect) in picture {
            inside(ui, Panel::Picture, rect, draw);
            shown.push(Shown { group, rect, layer: None, tabs: vec![] });
        }
        for wish in wishes {
            self.grant(ui, layout, room, wish);
        }
        self.drag(ui, layout, room, &shown);
    }

    fn grant(&mut self, ui: &Ui, layout: &mut Layout, room: Rect, wish: Wish) {
        match wish {
            Wish::Show(panel) => layout.show(panel),
            Wish::Close(panel) => self.close(layout, panel),
            Wish::Free(panel, from) => {
                let size = panel.floating_size().min(room.size());
                let at = (from.min + vec2(20.0, 20.0) - room.min).min(room.size() - size);
                layout.move_to(Group::of(panel), Target::Float { at, size });
            }
            Wish::Dock(panel) => {
                layout.close(&[panel]);
                layout.open(panel);
            }
            Wish::Drag(group) => self.drag = Some(Drag { group }),
            Wish::Place(panel, at, size) => {
                if let Some(float) = layout.floats.iter_mut().find(|f| f.group.panels.contains(&panel)) {
                    (float.at, float.size) = (at, size);
                }
            }
        }
        ui.ctx().request_repaint();
    }

    fn close(&mut self, layout: &mut Layout, panel: Panel) {
        let before = layout.clone();
        layout.close(&[panel]);
        self.closed.insert(panel, (before, layout.clone()));
    }
    /// Opens a panel, or brings its tab to the front.
    pub fn open(&mut self, layout: &mut Layout, panel: Panel) {
        let back = !layout.has(panel) && self.closed.remove(&panel).is_some_and(|(before, after)| layout.reopen(panel, &before, &after));
        if !back {
            layout.open(panel);
        }
    }
    /// Closes a panel that shows, and opens any other.
    pub fn toggle(&mut self, layout: &mut Layout, panel: Panel) {
        if layout.shows(panel) { self.close(layout, panel) } else { self.open(layout, panel) }
    }

    fn divider(&mut self, ui: &Ui, layout: &mut Layout, room: Rect, divider: &Divider) {
        if !divider.moves {
            return;
        }
        let id = Id::unique(("divider", &divider.path, divider.after));
        let response = ui.interact(divider.rect, id, Sense::drag());
        let along = |p: Pos2| if divider.across { p.x } else { p.y };
        if response.drag_started()
            && let (Some(from), Some((size, _))) = (ui.input(|i| i.pointer.press_origin()), layout.sizes(divider, room))
        {
            self.resizing = Some((divider.clone(), along(from), size));
        }
        let mine = self.resizing.as_ref().is_some_and(|r| (&r.0.path, r.0.after) == (&divider.path, divider.after));
        if mine {
            if response.dragged()
                && let (Some((_, from, size)), Some(at)) = (&self.resizing, response.interact_pointer_pos())
            {
                layout.resize(divider, room, size + along(at) - from);
                ui.ctx().request_repaint();
            } else if !response.is_pointer_button_down_on() {
                self.resizing = None;
            }
        }
        if mine || response.hovered() {
            ui.set_cursor_icon(if divider.across { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
            ui.painter().rect_filled(divider.rect, 0.0, if mine { theme::ACCENT } else { theme::EDGE });
        }
    }

    /// Shows where the dragged panels would go, and puts them there.
    fn drag(&mut self, ui: &Ui, layout: &mut Layout, room: Rect, shown: &[Shown]) {
        let Some(drag) = &self.drag else { return };
        let (at, down, stop, free) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.key_pressed(Key::Escape), i.modifiers.command));
        let Some(at) = at.filter(|_| !stop) else {
            self.drag = None;
            return;
        };
        let over = ui.ctx().layer_id_at(at);
        let target = find(shown, room, &drag.group, at, over, free);
        if !down {
            if let Some((target, _)) = target {
                layout.move_to(drag.group.clone(), target);
            }
            self.drag = None;
            ui.ctx().request_repaint();
            return;
        }
        ui.set_cursor_icon(CursorIcon::Grabbing);
        let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("moving panels")));
        if let Some((_, place)) = target {
            painter.rect_filled(place, 4.0, theme::ACCENT.gamma_multiply(0.22));
            painter.rect_stroke(place, 4.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
        }
        let name = drag.group.panels.iter().map(|p| p.label()).collect::<Vec<_>>().join(", ");
        let what = match target.map(|t| t.0) {
            None => "Stays here",
            Some(Target::Float { .. }) => "Floats here",
            Some(Target::Into(..)) => "Shares this place",
            Some(_) if drag.group.is_bar() => "Goes here",
            Some(_) => "Goes here. Ctrl to float",
        };
        let name = painter.layout_no_wrap(name, theme::bold(12.5), theme::STRONG);
        let what = painter.layout_no_wrap(what.into(), egui::FontId::proportional(11.0), theme::WEAK);
        let size = vec2(name.size().x.max(what.size().x), name.size().y + what.size().y + 2.0) + vec2(20.0, 12.0);
        let corner = (at + vec2(14.0, 14.0)).min(room.max - size);
        let label = Rect::from_min_size(corner, size);
        painter.rect(label, 6.0, theme::RAISED, Stroke::new(1.0, theme::EDGE), StrokeKind::Inside);
        let height = name.size().y;
        painter.galley(corner + vec2(10.0, 6.0), name, theme::STRONG);
        painter.galley(corner + vec2(10.0, 8.0 + height), what, theme::WEAK);
    }

    /// What is in the Window menu.
    pub fn menu(&mut self, ui: &mut Ui, workspaces: &mut Workspaces, graph_keys: String) {
        for panel in Panel::FREE {
            let mut button = egui::Button::selectable(workspaces.current().layout.has(panel), panel.label());
            if panel == Panel::Graph {
                button = button.shortcut_text(graph_keys.clone());
            }
            if ui.add(button).on_hover_text(panel.hint()).clicked() {
                self.toggle(workspaces.layout(), panel);
            }
            if matches!(panel, Panel::Exposure | Panel::Groups) {
                ui.separator();
            }
        }
        ui.separator();
        ui.menu_button("Workspace", |ui| self.workspaces(ui, workspaces));
    }

    /// The list of workspaces, and what can be done with them.
    pub fn workspaces(&mut self, ui: &mut Ui, workspaces: &mut Workspaces) {
        ui.set_min_width(190.0);
        let mut chosen = None;
        for (i, workspace) in workspaces.all().iter().enumerate() {
            if ui.add(egui::Button::selectable(i == workspaces.index(), &workspace.name)).clicked() {
                chosen = Some(i);
            }
        }
        if let Some(i) = chosen {
            workspaces.choose(i);
            self.closed.clear();
        }
        ui.separator();
        let (changed, own) = (workspaces.current().is_changed(), !workspaces.current().is_built_in());
        if ui.add_enabled(changed, egui::Button::new("Reset to saved layout")).clicked() {
            workspaces.reset();
            self.closed.clear();
        }
        if own && ui.add_enabled(changed, egui::Button::new("Save changes")).on_hover_text("Resetting goes back to how it is now").clicked() {
            workspaces.save();
        }
        if ui.button("Save as new workspace...").clicked() {
            self.naming = Some((String::new(), false));
        }
        if own {
            if ui.button("Rename...").clicked() {
                self.naming = Some((workspaces.current().name.clone(), true));
            }
            if ui.button("Delete...").clicked() {
                self.deleting = true;
            }
        }
    }

    /// Asks for names, and before deleting something.
    pub fn dialogs(&mut self, ctx: &egui::Context, workspaces: &mut Workspaces) {
        if let Some((mut name, renaming)) = self.naming.take() {
            let answer = theme::modal(Id::unique("name workspace")).show(ctx, |ui| {
                ui.set_width(280.0);
                ui.strong(if renaming { "Rename workspace" } else { "New workspace" });
                ui.add_space(6.0);
                let edit = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Name").desired_width(f32::INFINITY));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !enter && ui.memory(|m| m.focused().is_none()) {
                    edit.request_focus();
                }
                let free = workspaces.is_free(&name, renaming);
                if !free && !name.trim().is_empty() {
                    ui.weak("There already is a workspace with this name.");
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let save = ui.add_enabled_ui(free, |ui| theme::main_button(ui, "Save").clicked()).inner;
                    (save || enter && free, ui.button("Cancel").clicked())
                })
                .inner
            });
            match answer.inner {
                (true, _) if renaming => workspaces.rename(&name),
                (true, _) => workspaces.add(&name),
                (_, true) => {}
                _ if answer.should_close() => {}
                _ => self.naming = Some((name, renaming)),
            }
        }
        if self.deleting {
            let answer = theme::modal(Id::unique("delete workspace")).show(ctx, |ui| {
                ui.set_max_width(340.0);
                ui.label(format!("Delete the workspace \"{}\"?", workspaces.current().name));
                ui.add_space(8.0);
                ui.horizontal(|ui| (ui.button("Delete").clicked(), ui.button("Cancel").clicked())).inner
            });
            if answer.inner.0 {
                workspaces.delete();
                self.closed.clear();
            }
            self.deleting = !(answer.inner.0 || answer.inner.1 || answer.should_close());
        }
    }
}

/// Room for what is in a panel. It keeps its identity wherever it is.
fn inside(ui: &mut Ui, panel: Panel, rect: Rect, draw: &mut dyn FnMut(&mut Ui, Panel)) {
    let mut inner = ui.new_child(UiBuilder::new().scope_id(Id::unique(("panel", panel.name()))).max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    inner.set_clip_rect(rect.intersect(ui.clip_rect()));
    draw(&mut inner, panel);
}

/// A bar such as the one with the tools, with a handle to move it.
fn bar(ui: &mut Ui, group: Group, rect: Rect, wishes: &mut Vec<Wish>, draw: &mut dyn FnMut(&mut Ui, Panel)) -> Shown {
    let panel = group.panel();
    ui.painter().rect_filled(rect, 0.0, theme::BAR);
    let grip = Rect::from_min_size(rect.min, vec2(GRIP, rect.height()));
    let response = ui.interact(grip, Id::unique(("grip", panel.name())), Sense::drag());
    let color = if response.hovered() { theme::TEXT } else { theme::EDGE };
    for x in [-2.0, 2.0] {
        for y in [-6.0, -2.0, 2.0, 6.0] {
            ui.painter().circle_filled(grip.center() + vec2(x + 1.0, y), 1.0, color);
        }
    }
    if response.hovered() {
        ui.set_cursor_icon(CursorIcon::Grab);
    }
    if response.drag_started() {
        wishes.push(Wish::Drag(group.clone()));
    }
    response.on_hover_text("Drag to move this bar");
    let rest = Rect::from_min_max(pos2(grip.right() + 2.0, rect.top()), rect.max - vec2(10.0, 0.0));
    inside(ui, panel, rest, &mut |ui, panel| {
        // In a narrow place, what doesn't fit can be scrolled to.
        egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.set_min_height(rest.height());
            ui.add_space(5.0);
            draw(ui, panel);
        });
    });
    Shown { group, rect, layer: None, tabs: vec![] }
}

/// A group with its tabs. For something that floats, `float` is its place.
fn tabs(ui: &mut Ui, group: Group, rect: Rect, float: Option<(LayerId, Vec2)>, wishes: &mut Vec<Wish>, draw: &mut dyn FnMut(&mut Ui, Panel)) -> Shown {
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), TABS.min(rect.height())));
    let round = if float.is_some() { egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 } } else { egui::CornerRadius::ZERO };
    ui.painter().rect_filled(rect, if float.is_some() { 8.0 } else { 0.0 }, theme::PANEL);
    ui.painter().rect_filled(head, round, theme::BACK);
    let first = group.panels[0];
    // The tabs are in front of this.
    let back = ui.interact(head, Id::unique(("tabs", first.name())), Sense::click_and_drag());
    match float {
        Some((_, at)) if back.dragged() => wishes.push(Wish::Place(first, at + back.drag_delta(), rect.size())),
        None if back.drag_started() => wishes.push(Wish::Drag(group.clone())),
        _ => {}
    }
    let painter = ui.painter_at(head);
    let mut left = head.left() + if float.is_some() { 6.0 } else { 0.0 };
    let mut places = vec![];
    for panel in &group.panels {
        let on = *panel == group.panel();
        let galley = painter.layout_no_wrap(panel.label().into(), theme::bold(11.5), Color32::PLACEHOLDER);
        let tab = Rect::from_min_size(pos2(left, head.top()), vec2(galley.size().x + 40.0, head.height()));
        left = tab.right() + 1.0;
        let response = ui.interact(tab, Id::unique(("tab", panel.name())), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, panel.label()));
        if on {
            painter.rect_filled(tab, 0.0, theme::BAR);
            painter.hline(tab.x_range(), tab.top() + 1.0, Stroke::new(2.0, theme::ACCENT));
        }
        let color = if on || response.hovered() { theme::STRONG } else { theme::WEAK };
        painter.galley(pos2(tab.left() + 12.0, tab.center().y - galley.size().y / 2.0), galley, color);
        let cross = Rect::from_center_size(pos2(tab.right() - 13.0, tab.center().y), Vec2::splat(16.0));
        let close = ui.interact(cross, Id::unique(("close", panel.name())), Sense::click());
        close.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close {}", panel.label())));
        if on || response.hovered() || close.hovered() {
            if close.hovered() {
                painter.rect_filled(cross, 4.0, theme::RAISED);
            }
            let (middle, line) = (cross.center(), Stroke::new(1.0, if close.hovered() { theme::STRONG } else { theme::WEAK }));
            painter.line_segment([middle - vec2(3.0, 3.0), middle + vec2(3.0, 3.0)], line);
            painter.line_segment([middle + vec2(-3.0, 3.0), middle + vec2(3.0, -3.0)], line);
        }
        if close.clicked() {
            wishes.push(Wish::Close(*panel));
        } else if response.drag_started_by(egui::PointerButton::Primary) {
            wishes.push(Wish::Drag(Group::of(*panel)));
        } else if response.clicked() {
            wishes.push(Wish::Show(*panel));
        }
        close.on_hover_text("Close. The Window menu opens it again");
        response.context_menu(|ui| {
            if float.is_some() {
                if ui.button("Dock").clicked() {
                    wishes.push(Wish::Dock(*panel));
                }
            } else if ui.button("Float").clicked() {
                wishes.push(Wish::Free(*panel, rect));
            }
            if ui.button("Close").clicked() {
                wishes.push(Wish::Close(*panel));
            }
        });
        places.push(tab);
    }
    let body = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
    let body = if float.is_some() { Rect::from_min_max(body.min + vec2(1.0, 0.0), body.max - Vec2::splat(GAP)) } else { body };
    inside(ui, group.panel(), body, draw);
    Shown { group, rect, layer: float.map(|f| f.0), tabs: places }
}

/// Something that floats above the others.
fn floating(ui: &Ui, float: &Float, room: Rect, wishes: &mut Vec<Wish>, draw: &mut dyn FnMut(&mut Ui, Panel)) -> Shown {
    let size = float.size.max(SMALLEST).min(room.size());
    // It stays inside, also when the window gets smaller.
    let at = float.at.min(room.size() - size).max(Vec2::ZERO);
    let first = float.group.panels[0];
    // In front of everything on the picture. Menus open in front of it.
    let area = egui::Area::new(Id::unique(("floating", first.name()))).order(Order::Foreground).fixed_pos(room.min + at).constrain(false).fade_in(false);
    let layer = area.layer();
    area.show(ui.ctx(), |ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().add(ui.visuals().popup_shadow.as_shape(rect, 8.0));
        let shown = tabs(ui, float.group.clone(), rect, Some((layer, at)), wishes, draw);
        ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, theme::EDGE), StrokeKind::Inside);
        let side = GAP + 1.0;
        let corner = 14.0;
        let edges = [
            (Rect::from_min_max(pos2(rect.right() - side, rect.top() + TABS), rect.max - vec2(0.0, corner)), vec2(1.0, 0.0), CursorIcon::ResizeHorizontal),
            (Rect::from_min_max(pos2(rect.left(), rect.bottom() - side), rect.max - vec2(corner, 0.0)), vec2(0.0, 1.0), CursorIcon::ResizeVertical),
            (Rect::from_min_max(rect.max - Vec2::splat(corner), rect.max), vec2(1.0, 1.0), CursorIcon::ResizeNwSe),
        ];
        for (i, (place, by, cursor)) in edges.into_iter().enumerate() {
            let response = ui.interact(place, Id::unique(("resize floating", first.name(), i)), Sense::drag());
            if response.hovered() || response.dragged() {
                ui.set_cursor_icon(cursor);
            }
            if response.dragged()
                && let Some(p) = response.interact_pointer_pos()
            {
                let wanted = p - rect.min;
                let new = size * (Vec2::splat(1.0) - by) + wanted * by;
                wishes.push(Wish::Place(first, at, new.max(SMALLEST).min(room.size() - at)));
            }
        }
        let grip = rect.max - vec2(4.0, 4.0);
        for n in [4.0, 8.0] {
            ui.painter().line_segment([grip - vec2(n, 0.0), grip - vec2(0.0, n)], Stroke::new(1.0, theme::WEAK));
        }
        shown
    })
    .inner
}

/// Where dragged panels would go, and the place that shows for it.
fn find(shown: &[Shown], room: Rect, moving: &Group, at: Pos2, over: Option<LayerId>, free: bool) -> Option<(Target, Rect)> {
    let part = |r: Rect, side: Side, part: f32| match side {
        Side::Left => r.with_max_x(egui::lerp(r.left()..=r.right(), part)),
        Side::Right => r.with_min_x(egui::lerp(r.right()..=r.left(), part)),
        Side::Top => r.with_max_y(egui::lerp(r.top()..=r.bottom(), part)),
        Side::Bottom => r.with_min_y(egui::lerp(r.bottom()..=r.top(), part)),
    };
    let own = |s: &Shown| s.group.panels.iter().all(|p| moving.panels.contains(p));
    if moving.is_bar() {
        let line = |r: Rect, side| part(r, side, (40.0 / r.height().max(1.0)).min(0.5));
        for (side, away) in [(Side::Top, at.y - room.top()), (Side::Bottom, room.bottom() - at.y)] {
            if away < NEAR {
                return Some((Target::Edge(side), line(room, side)));
            }
        }
        let s = shown.iter().find(|s| s.layer.is_none() && s.rect.contains(at)).filter(|s| !own(s))?;
        let side = if at.y < s.rect.center().y { Side::Top } else { Side::Bottom };
        return Some((Target::Beside(s.group.panels[0], side), line(s.rect, side)));
    }

    let float = || {
        // Something that already floats keeps its size.
        let now = shown.iter().find(|s| s.layer.is_some() && own(s)).map(|s| s.rect.size());
        let size = now.unwrap_or(moving.panel().floating_size()).min(room.size());
        let corner = (at - vec2(40.0, TABS / 2.0)).min(room.max - size).max(room.min);
        Some((Target::Float { at: corner - room.min, size }, Rect::from_min_size(corner, size)))
    };
    if free || !room.contains(at) {
        return float();
    }
    let above = shown.iter().find(|s| s.layer.is_some() && s.layer == over && s.rect.contains(at)).filter(|s| !own(s));
    if above.is_none() {
        let edges = [(Side::Left, at.x - room.left()), (Side::Right, room.right() - at.x), (Side::Top, at.y - room.top()), (Side::Bottom, room.bottom() - at.y)];
        if let Some((side, _)) = edges.into_iter().find(|e| e.1 < NEAR) {
            return Some((Target::Edge(side), part(room, side, 0.3)));
        }
    }
    let s = above.or_else(|| shown.iter().find(|s| s.layer.is_none() && s.rect.contains(at)))?;
    // In its own group, only another tab can stay behind.
    let near = *s.group.panels.iter().find(|p| !moving.panels.contains(p))?;
    if s.group.is_bar() {
        let side = if at.y < s.rect.center().y { Side::Top } else { Side::Bottom };
        return Some((Target::Beside(near, side), part(s.rect, side, 0.5)));
    }
    if near.is_free() && at.y < s.rect.top() + TABS {
        let next = s.group.panels.iter().zip(&s.tabs).find(|(p, tab)| !moving.panels.contains(p) && at.x < tab.center().x);
        let x = next.map(|n| n.1.left()).or(s.tabs.last().map(|t| t.right())).unwrap_or(s.rect.left());
        return Some((Target::Into(near, next.map(|n| *n.0)), Rect::from_min_size(pos2(x - 2.0, s.rect.top()), vec2(4.0, TABS))));
    }
    let away = (at - s.rect.min) / s.rect.size().max(Vec2::splat(1.0));
    let sides = [(Side::Left, away.x), (Side::Right, 1.0 - away.x), (Side::Top, away.y), (Side::Bottom, 1.0 - away.y)];
    let (side, distance) = sides.into_iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
    if above.is_none() && distance < 0.25 {
        return Some((Target::Beside(near, side), part(s.rect, side, if near == Panel::Picture { 0.3 } else { 0.5 })));
    }
    if near.is_free() { Some((Target::Into(near, None), s.rect)) } else { float() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Panel::*;

    struct Screen {
        ctx: egui::Context,
        dock: Dock,
        layout: Layout,
        time: f64,
        drawn: Vec<(Panel, Rect)>,
    }

    impl Screen {
        fn new() -> Screen {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut out = Screen { ctx, dock: Dock::default(), layout: Layout::simple(), time: 0.0, drawn: vec![] };
            for _ in 0..3 {
                out.redraw(vec![]);
            }
            out
        }
        fn redraw(&mut self, events: Vec<egui::Event>) {
            self.time += 0.1;
            self.drawn.clear();
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0)));
            let input = egui::RawInput { screen_rect, events, time: Some(self.time), ..Default::default() };
            let mut output = self.ctx.run_ui(input, |ui| {
                self.dock.show(ui, &mut self.layout, &mut |ui, panel| self.drawn.push((panel, ui.max_rect())));
            });
            output.textures_delta.clear();
        }
        fn button(&mut self, at: Pos2, pressed: bool) {
            self.redraw(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]);
        }
        fn drag(&mut self, from: Pos2, to: Pos2) {
            for _ in 0..2 {
                self.redraw(vec![egui::Event::PointerMoved(from)]);
            }
            self.button(from, true);
            for t in [0.3, 0.6, 1.0, 1.0] {
                self.redraw(vec![egui::Event::PointerMoved(from + (to - from) * t)]);
            }
            self.button(to, false);
            self.redraw(vec![]);
            self.redraw(vec![]);
        }
        fn rect(&self, panel: Panel) -> Rect {
            self.drawn.iter().find(|d| d.0 == panel).unwrap().1
        }
        /// The middle of a panel's tab, if it is the first one.
        fn tab(&self, panel: Panel) -> Pos2 {
            self.rect(panel).left_top() + vec2(22.0, -TABS / 2.0)
        }
    }

    #[test]
    fn tabs_are_dragged_to_a_side_into_a_group_or_out_of_it() {
        let mut screen = Screen::new();
        // The picture is drawn after whatever can change it.
        assert_eq!(screen.drawn.last().unwrap().0, Picture);
        let picture = screen.rect(Picture);
        screen.drag(screen.tab(Graph), picture.left_center() + vec2(40.0, 0.0));
        assert!(screen.rect(Graph).right() < screen.rect(Picture).left(), "{:?}", screen.layout);
        // Into the tabs of the timeline. Then only one of them shows.
        screen.drag(screen.tab(Graph), screen.tab(Timeline) + vec2(300.0, 0.0));
        assert!(screen.layout.has(Timeline) && !screen.layout.shows(Timeline) && screen.layout.shows(Graph));
        let first = screen.rect(Graph).left_top() + vec2(22.0, -TABS / 2.0);
        screen.button(first, true);
        screen.button(first, false);
        screen.redraw(vec![]);
        assert!(screen.layout.shows(Timeline));
        // Dropped on the middle of the picture, it floats, and can be moved.
        screen.drag(screen.tab(Timeline), screen.rect(Picture).center());
        assert!(screen.layout.floats(Timeline));
        let before = screen.rect(Timeline).min;
        let bar = screen.rect(Timeline).right_top() + vec2(-60.0, -TABS / 2.0);
        screen.drag(bar, bar + vec2(-50.0, 30.0));
        let moved = screen.rect(Timeline).min - before;
        assert!((moved - vec2(-50.0, 30.0)).length() < 12.0, "{moved}");
        let corner = screen.rect(Timeline).max;
        let size = screen.rect(Timeline).size();
        screen.drag(corner, corner - vec2(100.0, 60.0));
        assert!((screen.rect(Timeline).size() - size + vec2(100.0, 60.0)).length() < 8.0);
        // Back to the whole bottom of the window.
        screen.drag(screen.tab(Timeline), pos2(600.0, 796.0));
        assert_eq!(screen.rect(Timeline).x_range(), egui::Rangef::new(0.0, 1280.0));
    }

    #[test]
    fn lines_and_bars_are_dragged_and_escape_stops() {
        let mut screen = Screen::new();
        let (picture, graph) = (screen.rect(Picture), screen.rect(Graph));
        let line = pos2((picture.right() + graph.left()) / 2.0, 300.0);
        screen.drag(line, line + vec2(-200.0, 50.0));
        assert!((screen.rect(Picture).right() - picture.right() + 200.0).abs() < 2.0);
        // The bar goes above the picture.
        let grip = screen.rect(Playback).left_center() - vec2(8.0, 0.0);
        screen.drag(grip, screen.rect(Picture).center_top() + vec2(0.0, 40.0));
        let (bar, picture) = (screen.rect(Playback), screen.rect(Picture));
        assert!(bar.bottom() <= picture.top() && bar.right() <= picture.right());
        // Letting go after Escape changes nothing.
        let before = screen.layout.clone();
        let (from, to) = (screen.tab(Graph), picture.left_center() + vec2(40.0, 0.0));
        screen.redraw(vec![egui::Event::PointerMoved(from)]);
        screen.button(from, true);
        for _ in 0..3 {
            screen.redraw(vec![egui::Event::PointerMoved(to)]);
        }
        assert!(screen.dock.drag.is_some());
        screen.redraw(vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        screen.button(to, false);
        assert_eq!(screen.layout, before);
    }

    #[test]
    fn closed_panels_open_again_in_their_place() {
        let mut screen = Screen::new();
        let place = screen.rect(Graph);
        let cross = screen.tab(Graph) + vec2(38.0, 0.0);
        screen.redraw(vec![egui::Event::PointerMoved(cross)]);
        screen.button(cross, true);
        screen.button(cross, false);
        assert!(!screen.layout.has(Graph));
        screen.dock.toggle(&mut screen.layout, Graph);
        screen.redraw(vec![]);
        assert_eq!(screen.rect(Graph), place);
    }
}
