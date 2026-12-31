//! What is above the tracks: markers for the onion skin, and changes of the
//! frame rate. Also the menu that shows and hides these.

use super::*;
use crate::controls::paint_icon;
use crate::onion;
use studio_compiler::icons;

pub const MARKERS: f32 = 17.0;
pub const RATES: f32 = 21.0;

/// Parts of the timeline that the user can hide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shows {
    /// The row with changes of the frame rate.
    pub rates: bool,
    /// The markers of the onion skin, while that is on.
    pub markers: bool,
    /// The button on each layer for the onion skin.
    pub layer_onion: bool,
    /// Rows with the keyframes of nodes that have no block.
    pub keys: bool,
    /// An open layer keeps room for its drawing with the most rows.
    pub reserve: bool,
}

impl Default for Shows {
    fn default() -> Shows {
        Shows { rates: false, markers: true, layer_onion: true, keys: true, reserve: false }
    }
}

impl Shows {
    pub fn menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(210.0);
        ui.checkbox(&mut self.rates, "Frame rate row").on_hover_text("A row where the animation changes between ones, twos, threes and so on");
        ui.checkbox(&mut self.markers, "Onion skin markers").on_hover_text("Which other frames show. They are above the frame numbers while the onion skin is on");
        ui.checkbox(&mut self.layer_onion, "Onion skin button on layers").on_hover_text("Includes a layer in the onion skin, or leaves it out");
        ui.checkbox(&mut self.keys, "Keyframes of other nodes").on_hover_text("A row for each animated node inside a drawing, or only in the graph");
        ui.checkbox(&mut self.reserve, "Keep room for open drawings").on_hover_text("The rows below an open layer stay where they are, however many rows its drawings have");
    }
}

const NAMED: [&str; 4] = ["ones", "twos", "threes", "fours"];

/// What animators call a rate, such as "twos".
pub fn rate_name(step: i32) -> String {
    usize::try_from(step - 1).ok().and_then(|i| NAMED.get(i)).map_or(format!("{step}s"), |name| name.to_string())
}

fn color(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

impl Timeline {
    /// How high the markers and the row for the frame rate are.
    pub(super) fn marks_height(&self) -> [f32; 2] {
        let markers = self.onion.on && self.shows.markers;
        [if markers { MARKERS } else { 0.0 }, if self.shows.rates { RATES } else { 0.0 }]
    }

    /// The corner above the names.
    pub(super) fn corner(&mut self, ui: &mut Ui, area: Rect, selected: Option<&Id>, actions: &mut Vec<Action>) {
        ui.painter().rect_filled(area, 0.0, crate::theme::BAR);
        let [markers, rates] = self.marks_height();
        let weak = ui.visuals().weak_text_color();
        let label = |ui: &Ui, top: f32, height: f32, text: &str| {
            ui.painter_at(area).text(pos2(area.left() + 8.0, top + height / 2.0), Align2::LEFT_CENTER, text, FontId::proportional(11.0), weak);
        };
        if markers > 0.0 {
            label(ui, area.top(), markers, "Onion skin");
        }
        if rates > 0.0 {
            label(ui, area.bottom() - rates, rates, "Frame rate");
        }
        let place = Rect::from_min_size(pos2(area.left() + 4.0, area.top() + markers), vec2(area.width() - 8.0, RULER));
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("corner").max_rect(place).layout(egui::Layout::left_to_right(egui::Align::Center)));
        inner.style_mut().override_font_id = Some(FontId::proportional(11.0));
        let button = egui::containers::menu::MenuButton::new("Show")
            .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside));
        button.ui(&mut inner, |ui| self.shows.menu(ui)).0.on_hover_text("What the timeline shows");
        inner.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            for what in [NewRow::Group, NewRow::Layer] {
                let (rect, response) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, what.label()));
                let color = theme::paint_button(ui, rect, &response, false);
                paint_icon(ui.painter(), rect.center(), 0.62, what.icon(), color);
                if response.on_hover_text(format!("{} ({})", what.label(), ui.ctx().format_shortcut(&what.keys()))).clicked() {
                    actions.push(Action::New { what, above: selected.cloned() });
                }
            }
        });
    }

    /// The markers of the onion skin.
    pub(super) fn markers(&mut self, ui: &mut Ui, area: Rect, frames: Range<i32>, scene: &Scene, player: &Player) {
        let response = ui.interact(area, ui.scope_id().with("markers"), Sense::click());
        let now = scene.shown_frame(player.frame());
        let on = |p: Pos2| self.frame_at(p.x, area).clamp(0, player.length() - 1);
        let over = response.hover_pos().map(on);
        let clicked = response.interact_pointer_pos().map(on);
        if response.secondary_clicked() {
            self.marked = clicked.unwrap_or(now);
        }
        // How many pictures from the current one, if that isn't too far.
        let distance = |frame: i32| (-onion::FAR..=onion::FAR).find(|n| *n != 0 && scene.shown_after(now, *n) == scene.shown_frame(frame));
        if response.clicked()
            && let Some(frame) = clicked.filter(|f| scene.shown_frame(*f) != now)
        {
            if ui.input(|i| i.modifiers.shift) {
                onion::toggle(&mut self.fixed, frame);
            } else if let Some(n) = distance(frame) {
                onion::toggle(&mut self.onion.relative, n);
            }
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, ui.visuals().faint_bg_color);
        let middle = |frame: i32| pos2(self.x(frame, area) + self.width / 2.0, area.center().y);
        let size = (self.width / 2.0).clamp(3.0, 5.0);
        let tint = |frame: i32| color(if frame < now { self.onion.before } else { self.onion.after });
        if let Some(frame) = over.filter(|f| scene.shown_frame(*f) != now) {
            painter.add(diamond(middle(frame), size, Color32::TRANSPARENT, Stroke::new(1.0, Color32::from_white_alpha(110))));
        }
        for (frame, _) in self.onion.frames(scene, now).into_iter().filter(|(f, _)| frames.contains(f)) {
            painter.add(diamond(middle(frame), size, tint(frame), Stroke::NONE));
        }
        for frame in self.fixed.iter().copied().filter(|f| frames.contains(f)) {
            // A square, so that both kinds can be on one frame.
            let square = Rect::from_center_size(middle(frame), Vec2::splat(2.0 * size + 2.0));
            painter.rect_stroke(square, 1.0, Stroke::new(1.6, if frame == now { ui.visuals().text_color() } else { tint(frame) }), StrokeKind::Inside);
        }
        painter.circle_filled(middle(player.frame()), 2.5, PLAYHEAD);
        response.context_menu(|ui| {
            ui.set_min_width(210.0);
            let frame = self.marked;
            let pick = |ui: &mut Ui, on: bool, enabled: bool, text: String| {
                let clicked = ui.add_enabled(enabled, egui::Checkbox::new(&mut { on }, text)).clicked();
                if clicked {
                    ui.close();
                }
                clicked
            };
            let n = distance(frame);
            let text = match n {
                Some(n) => format!("{} {}", n.abs(), if n < 0 { "before the current one" } else { "after the current one" }),
                None => "Relative to the current one".into(),
            };
            if pick(ui, n.is_some_and(|n| self.onion.relative.contains(&n)), n.is_some(), text)
                && let Some(n) = n
            {
                onion::toggle(&mut self.onion.relative, n);
            }
            if pick(ui, self.fixed.contains(&frame), true, format!("Always frame {}", frame + 1)) {
                onion::toggle(&mut self.fixed, frame);
            }
            ui.separator();
            for (what, list) in [("Clear relative markers", &mut self.onion.relative), ("Clear fixed markers", &mut self.fixed)] {
                if ui.add_enabled(!list.is_empty(), egui::Button::new(what)).clicked() {
                    list.clear();
                    ui.close();
                }
            }
            if ui.button("Turn the onion skin off").clicked() {
                self.onion.on = false;
                ui.close();
            }
            ui.separator();
            ui.menu_button("Show", |ui| self.shows.menu(ui));
        });
        response.on_hover_text("Click to show this frame relative to the current one.\nShift+click to always show this frame");
    }

    /// The row where the frame rate changes.
    pub(super) fn rates(&mut self, ui: &mut Ui, area: Rect, frames: Range<i32>, scene: &Scene, player: &Player, actions: &mut Vec<Action>) {
        let response = ui.interact(area, ui.scope_id().with("rates"), Sense::click_and_drag());
        let (left, width) = (self.x(0, area), self.width);
        let x = |frame: i32| left + frame as f32 * width;
        let near = |p: Pos2| {
            let distance = |frame: i32| (x(frame) + 5.0 - p.x).abs();
            let all = scene.info.rates.iter().map(|r| r.0).filter(|f| distance(*f) <= 8.0);
            all.min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        };
        let on = |p: Pos2| (((p.x - left) / width).floor() as i32).clamp(0, player.length() - 1);
        let origin = ui.input(|i| i.pointer.press_origin());
        let mut drag = self.moved_rate;
        if response.drag_started_by(PointerButton::Primary) {
            drag = origin.and_then(near).map(|from| (from, from));
        }
        if response.clicked() || response.secondary_clicked() {
            let p = response.interact_pointer_pos();
            self.marked = p.map_or(0, |p| near(p).unwrap_or(on(p)));
        }
        if let (Some((from, to)), Some(p)) = (&mut drag, ui.input(|i| i.pointer.latest_pos())) {
            *to = on(p);
            ui.set_cursor_icon(CursorIcon::Grabbing);
            if response.drag_stopped() {
                if from != to {
                    actions.push(Action::Change(cmd::move_rate(scene, *from, *to).map_err(|e| e.to_string())));
                }
                drag = None;
            }
        } else if response.hover_pos().and_then(near).is_some() {
            ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        self.moved_rate = drag.filter(|_| ui.input(|i| i.pointer.any_down()));

        // Shows the row as it will be after dragging.
        let moved = drag.and_then(|(from, to)| cmd::move_rate(scene, from, to).ok()).map(|t| scene.with(&t));
        let shown = moved.as_ref().unwrap_or(scene);
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, ui.visuals().faint_bg_color);
        let end = player.length();
        // Where a new picture shows.
        for frame in frames.start.max(0)..frames.end.min(end) {
            let (from, step) = shown.rate_at(frame);
            if shown.shown_frame(frame) == frame && step as f32 * width >= 4.0 && frame > from {
                painter.vline(x(frame), area.bottom() - 4.0..=area.bottom(), Stroke::new(1.0, Color32::from_white_alpha(80)));
            }
        }
        let rates = &shown.info.rates;
        for (i, (start, step)) in rates.iter().enumerate() {
            let until = rates.get(i + 1).map_or(end, |r| r.0).min(end);
            let (left, right) = (x(*start), x(until));
            if *step > 1 {
                painter.rect_filled(Rect::from_x_y_ranges(left..=right, area.y_range()), 0.0, RATE.gamma_multiply(0.18));
            }
            let flag = [[0.0, 3.0], [9.0, 3.0], [9.0, area.height() - 8.0], [0.0, area.height() - 4.0]];
            let corner = pos2(left + 1.0, area.top());
            painter.add(Shape::convex_polygon(flag.map(|p| corner + Vec2::from(p)).to_vec(), RATE, Stroke::NONE));
            painter.vline(left + 1.0, area.y_range(), Stroke::new(1.5, RATE));
            let text = painter.layout_no_wrap(format!("On {}", rate_name(*step)), FontId::proportional(11.0), Color32::from_white_alpha(220));
            let text = if left + 14.0 + text.size().x < right { text } else { painter.layout_no_wrap(step.to_string(), FontId::proportional(11.0), Color32::from_white_alpha(220)) };
            if left + 14.0 + text.size().x < right {
                painter.galley(pos2(left + 13.0, area.center().y - text.size().y / 2.0), text, Color32::WHITE);
            }
        }
        if rates.is_empty() {
            let at = pos2(area.left() + 8.0, area.center().y);
            painter.text(at, Align2::LEFT_CENTER, "On ones. Click a frame to change the rate from there on", FontId::proportional(11.0), ui.visuals().weak_text_color());
        }
        let hovered = response.hover_pos().filter(|_| drag.is_none() && !response.is_pointer_button_down_on());
        if let Some(frame) = hovered.map(|p| near(p).unwrap_or(on(p))) {
            painter.vline(x(frame) + 1.0, area.y_range(), Stroke::new(1.0, Color32::from_white_alpha(120)));
        }
        painter.vline(x(player.frame()), area.y_range(), Stroke::new(1.0, PLAYHEAD));

        let open = response.clicked() || response.secondary_clicked();
        let popup = egui::Popup::menu(&response).open_memory(open.then_some(egui::SetOpenCommand::Bool(true)));
        popup.at_pointer_fixed().show(|ui| self.rate_menu(ui, scene, actions));
    }

    fn rate_menu(&mut self, ui: &mut Ui, scene: &Scene, actions: &mut Vec<Action>) {
        let frame = self.marked;
        ui.set_min_width(170.0);
        ui.weak(format!("From frame {}", frame + 1));
        let here = scene.info.rates.iter().find(|r| r.0 == frame).map(|r| r.1);
        let mut change = None;
        for (step, name) in (1..).zip(NAMED) {
            let hint = if step == 1 { "Every frame is a new picture".into() } else { format!("Each picture stays for {step} frames") };
            if ui.add(egui::Button::selectable(here == Some(step), format!("On {name}"))).on_hover_text(hint).clicked() {
                change = Some(cmd::set_rate(scene, frame, step));
            }
        }
        ui.horizontal(|ui| {
            ui.label("Every");
            let mut step = here.unwrap_or(scene.rate_at(frame).1);
            let field = egui::DragValue::new(&mut step).range(1..=1000).speed(0.05).update_while_editing(false);
            if ui.add(field).changed() {
                let t = cmd::set_rate(scene, frame, step).map(|t| t.merged(&Id::parse("frame-rate").expect("a valid ID")));
                actions.push(Action::Change(t.map_err(|e| e.to_string())));
            }
            ui.label("frames");
        });
        ui.separator();
        if ui.add_enabled(here.is_some(), egui::Button::new("Remove this change")).clicked() {
            change = Some(cmd::remove_rate(scene, frame));
        }
        ui.separator();
        ui.menu_button("Show", |ui| self.shows.menu(ui));
        if let Some(change) = change {
            actions.push(Action::Change(change.map_err(|e| e.to_string())));
            ui.close();
        }
    }

    /// The button on a row that includes it in the onion skin. Returns how much
    /// room it took.
    pub(super) fn onion_button(&self, ui: &mut Ui, row: Rect, area: Rect, scene: &Scene, id: &Id, actions: &mut Vec<Action>) -> f32 {
        let layers = cmd::layers_in(scene, id);
        // Effects don't have anything of their own to show.
        if !self.shows.layer_onion || !layers.iter().any(|l| cmd::layer_holds(scene, l) != Some(Holds::Effects)) {
            return 0.0;
        }
        let place = Rect::from_center_size(pos2(row.right() - 14.0, row.center().y), Vec2::splat(18.0));
        let button = ui.interact(place.intersect(area), ui.scope_id().with(("onion", id.as_str())), Sense::click());
        let on = cmd::in_onion_skin(scene, id);
        button.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, "Include in onion skin"));
        let strength = match (on, button.hovered()) {
            (true, true) => 255,
            (true, false) => 190,
            (false, true) => 130,
            (false, false) => 50,
        };
        let color = Color32::from_white_alpha(strength);
        paint_icon(&ui.painter_at(area), place.center(), 0.62, &icons::ONION, color);
        if !on {
            let corner = Vec2::splat(6.0);
            ui.painter_at(area).line_segment([place.center() - corner, place.center() + corner], Stroke::new(1.4, color));
        }
        if button.clicked() {
            actions.push(Action::Change(cmd::set_onion_skin(scene, id, !on).map_err(|e| e.to_string())));
        }
        button.on_hover_text(if on { "In the onion skin. Click to leave it out" } else { "Not in the onion skin. Click to include it" });
        24.0
    }
}
