//! Color buttons, and the panel of a color picker. What is in the panel comes
//! from the picker itself: see `ColorPicker` in `studio-compiler`.

use crate::colors::Colors;
use crate::theme;
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use std::collections::BTreeMap;
use std::sync::Arc;
use studio_compiler::color::{from_linear, picker_of};
use studio_compiler::pickers::{NAMED, named};
use studio_compiler::{Image, PickerInput, Swatches, Widget};
use studio_model::{Color, Id};

/// The state shared by all color buttons. One panel can be open at a time.
#[derive(Default)]
pub struct Picker {
    open: Option<Open>,
    /// Images that are on the graphics card.
    textures: Vec<(Arc<Image>, TextureHandle)>,
    /// A picker asked for files. The program shows a dialog and calls `added`.
    wants: Option<(egui::Id, usize)>,
    added: Option<((egui::Id, usize), Vec<Id>)>,
    /// Which part of each color model shows, by its name.
    looks: BTreeMap<String, Look>,
    /// A color model is being moved, until the button is released.
    grabbed: bool,
    /// Makes everything until the button is released one step.
    step: Option<Id>,
    /// A kind of picker that only shows, since nothing is chosen in it yet.
    looking: Option<(egui::Id, String)>,
    pub named: Colors,
    /// The brushes that the user saved, for settings that choose one.
    pub presets: Vec<crate::brushes::Own>,
}

/// The width of the panel that a button opens.
const WIDTH: f32 = 230.0;

struct Open {
    key: egui::Id,
    /// The panel ignores the click that opened it.
    fresh: bool,
    seen: bool,
}

/// What a color looks like on an ordinary display.
pub fn on_screen(rgba: [f32; 4]) -> Color32 {
    let [r, g, b] = [rgba[0], rgba[1], rgba[2]].map(|n| (from_linear(n.clamp(0.0, 1.0)) * 255.0).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// What shows behind a color that isn't opaque.
pub fn checks(ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::from_gray(150));
    let size = 5.0;
    for i in 0..(rect.width() / size).ceil() as i32 {
        for j in (i % 2..(rect.height() / size).ceil() as i32).step_by(2) {
            let at = rect.min + vec2(i as f32, j as f32) * size;
            painter.rect_filled(Rect::from_min_size(at, Vec2::splat(size)), 0.0, Color32::from_gray(100));
        }
    }
}

impl Picker {
    /// The key for changes that belong together. It changes when the mouse
    /// button is released.
    pub fn step(&mut self, ui: &Ui) -> Option<Id> {
        if !ui.input(|i| i.pointer.any_down()) {
            // Letting go can still be a change.
            let released = ui.input(|i| i.pointer.any_released());
            return self.step.take().filter(|_| released);
        }
        Some(self.step.get_or_insert_with(|| Id::new("step")).clone())
    }

    /// Whether a picker is waiting for the user to choose files.
    pub fn take_wish(&mut self) -> bool {
        self.wants.is_some() && self.added.is_none()
    }
    /// The files that the user chose, which can be none.
    pub fn added(&mut self, images: Vec<Id>) {
        self.added = self.wants.take().filter(|_| !images.is_empty()).map(|id| (id, images));
    }

    /// Call once per redraw, after everything else. Closes the panel when its
    /// button is gone.
    pub fn tidy(&mut self) {
        if self.open.as_mut().is_some_and(|o| !std::mem::take(&mut o.seen)) {
            self.open = None;
        }
        self.textures.retain(|(image, _)| Arc::strong_count(image) > 1);
    }

    /// Only shows a color.
    pub fn sample(&self, ui: &mut Ui, color: &Color, swatches: &Swatches, size: Vec2) {
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let now = swatches.resolve(color);
        checks(ui, rect);
        ui.painter().rect_filled(rect, 3.0, on_screen(now.clone().unwrap_or([1.0, 0.0, 1.0, 1.0])));
        ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0, Color32::from_white_alpha(90)), StrokeKind::Inside);
        if let Err(e) = now {
            response.on_hover_text(e);
        }
    }

    /// A button with a color, and the panel while it is open. Returns the new
    /// color if the user changed it.
    pub fn button(&mut self, ui: &mut Ui, key: egui::Id, name: &str, color: &Color, swatches: &Swatches, size: Vec2) -> (Response, Option<Color>) {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        let now = swatches.resolve(color);
        checks(ui, rect);
        ui.painter().rect_filled(rect, 3.0, on_screen(now.clone().unwrap_or([1.0, 0.0, 1.0, 1.0])));
        let open = self.open.as_ref().is_some_and(|o| o.key == key);
        let line = if open { Stroke::new(2.0, Color32::WHITE) } else { Stroke::new(1.0, Color32::from_white_alpha(if response.hovered() { 200 } else { 90 })) };
        ui.painter().rect_stroke(rect, 3.0, line, StrokeKind::Inside);
        if response.clicked() {
            self.open = (!open).then_some(Open { key, fresh: true, seen: true });
        }
        if let Some(e) = now.as_ref().err() {
            response.clone().on_hover_text(e);
        }
        let new = if self.open.as_ref().is_some_and(|o| o.key == key) { self.panel(ui, rect, color, swatches) } else { None };
        (response, new)
    }

    /// A picker that is part of a panel. It takes up the room that is left.
    pub fn inline(&mut self, ui: &mut Ui, key: &str, color: &Color, swatches: &Swatches) -> Option<Color> {
        let room = vec2(ui.available_width().max(120.0), f32::INFINITY);
        self.body(ui, egui::Id::unique(("inline picker", key)), color, swatches, room)
    }

    /// The kinds of pickers, and what is in the chosen one. Pictures get at most
    /// `room`, or what is left if that has no end.
    fn body(&mut self, ui: &mut Ui, asker: egui::Id, color: &Color, swatches: &Swatches, room: Vec2) -> Option<Color> {
        let registry = swatches.pickers();
        // A named color that was just added.
        let arrived = self.named.arrived(asker, swatches.models).map(|(group, id)| named(&group, &id));
        let mut changed = arrived.is_some();
        let color = arrived.as_ref().unwrap_or(color);
        let (own, version, params) = picker_of(color);
        let (mut id, mut version, mut params) = (own.to_string(), version, params);
        if changed {
            self.looking = None;
        }
        if let Some((_, shown)) = self.looking.as_ref().filter(|l| l.0 == asker && l.1 != id)
            && let Some(picker) = registry.pickers().into_iter().find(|p| p.id() == shown)
        {
            (id, version, params) = (shown.clone(), picker.version(), vec![]);
        }
        let now = swatches.resolve(color).unwrap_or([0.5, 0.5, 0.5, 1.0]);
        let mut inputs = vec![];
        ui.horizontal_wrapped(|ui| {
            for picker in registry.pickers() {
                let on = picker.id() == id;
                if ui.add(egui::Button::selectable(on, picker.label())).clicked() && !on {
                    self.looking = None;
                    (id, version, params) = if picker.id() == own { (own.to_string(), picker_of(color).1, picker_of(color).2) } else { (picker.id().into(), picker.version(), picker.start(now, swatches)) };
                    if id == own {
                        continue;
                    }
                    if params.is_empty() {
                        // Nothing there fits, so the color stays until one is chosen.
                        self.looking = Some((asker, id.clone()));
                    } else {
                        changed = true;
                    }
                }
            }
        });
        ui.separator();
        if id != NAMED {
            let add = theme::button(ui, &theme::icons::PLUS, "Add to named colors", false);
            if add.on_hover_text("Keep this color under a name. When you change it later, everything that uses it follows").clicked() {
                self.named.add(asker, swatches.models, now);
            }
        }
        match registry.picker(&id, version) {
            Some(picker) => {
                for widget in picker.view(&params, swatches) {
                    match widget {
                        Widget::Named { id, chosen } => self.names(ui, id, chosen, now, asker, swatches, room, &mut inputs),
                        widget => self.widget(ui, widget, asker, room, &mut inputs),
                    }
                }
            }
            None => drop(ui.label(format!("The color picker {id} is not installed. The color is kept."))),
        }
        if let Some(((_, id), images)) = self.added.take_if(|a| a.0.0 == asker) {
            inputs.push(PickerInput::Added { id, images });
        }
        if let Some(picker) = registry.picker(&id, version) {
            for input in inputs {
                if let Some(new) = picker.input(&params, &input, swatches) {
                    (params, changed) = (new, true);
                }
            }
        }
        if changed {
            self.looking = None;
        }
        changed.then_some(Color::Picked { picker: id, version, params })
    }

    fn panel(&mut self, ui: &Ui, button: Rect, color: &Color, swatches: &Swatches) -> Option<Color> {
        let key = self.open.as_ref()?.key;
        let naming = self.named.is_naming(key);
        let area = egui::Area::new(ui.scope_id().with("picker")).order(egui::Order::Foreground).fixed_pos(button.left_bottom() + vec2(0.0, 4.0));
        let area = area.constrain_to(ui.ctx().content_rect()).show(ui.ctx(), |ui| {
            let body = |ui: &mut Ui| {
                ui.set_width(WIDTH);
                self.body(ui, key, color, swatches, vec2(WIDTH, 320.0))
            };
            egui::Frame::popup(ui.style()).show(ui, body).inner
        });
        let open = self.open.as_mut()?;
        open.seen = true;
        let outside = |p: Pos2| !area.response.rect.contains(p) && !button.contains(p);
        // Menus of the panel are other layers in front of it. Floating panels aren't.
        let above = |p: Pos2| ui.ctx().layer_id_at(p).is_some_and(|l| l.order == egui::Order::Foreground && l != area.response.layer_id && !crate::dock::is_floating(ui.ctx(), l));
        let (escape, press) = ui.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()));
        if !std::mem::take(&mut open.fresh) && self.wants.is_none() && (escape && !naming || press.is_some_and(|p| outside(p) && !above(p))) {
            self.open = None;
            self.named.finish(key);
        }
        area.inner
    }

    pub fn widget(&mut self, ui: &mut Ui, widget: Widget, asker: egui::Id, room: Vec2, out: &mut Vec<PickerInput>) {
        match widget {
            Widget::Text(text) => drop(ui.label(text)),
            // `body` shows these, since they need more than what is in them.
            Widget::Named { .. } => {}
            Widget::AddImages { id, label } => {
                if ui.button(label).clicked() {
                    self.wants = Some((asker, id));
                }
            }
            Widget::Choice { id, label, options, chosen } => {
                ui.horizontal(|ui| {
                    ui.label(label);
                    let mut now = chosen;
                    egui::ComboBox::from_id_salt(("choice", id)).selected_text(options.get(chosen).map_or("None", |o| o)).show_ui(ui, |ui| {
                        for (i, option) in options.iter().enumerate() {
                            ui.selectable_value(&mut now, i, option);
                        }
                    });
                    if now != chosen {
                        out.push(PickerInput::Choose { id, index: now });
                    }
                });
            }
            Widget::Colors { id, colors, chosen } => {
                ui.horizontal_wrapped(|ui| {
                    for (i, (name, rgba)) in colors.iter().enumerate() {
                        let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                        ui.painter().rect_filled(rect, 3.0, on_screen(*rgba));
                        let line = if chosen == Some(i) { Stroke::new(2.0, Color32::WHITE) } else { Stroke::new(1.0, Color32::from_white_alpha(70)) };
                        ui.painter().rect_stroke(rect, 3.0, line, StrokeKind::Inside);
                        if response.on_hover_text(name).clicked() {
                            out.push(PickerInput::Choose { id, index: i });
                        }
                    }
                });
            }
            Widget::Slider { id, label, value, min, max, colors } => {
                ui.horizontal(|ui| {
                    ui.add_sized(vec2(64.0, 18.0), egui::Label::new(label).halign(egui::Align::LEFT));
                    let (rect, response) = ui.allocate_exact_size(vec2((room.x - 112.0).max(40.0), 16.0), Sense::click_and_drag());
                    checks(ui, rect);
                    let part = |t: f32| egui::lerp(rect.left()..=rect.right(), t);
                    let mut mesh = Mesh::default();
                    for (i, rgba) in colors.iter().enumerate() {
                        let x = part(i as f32 / (colors.len() - 1).max(1) as f32);
                        let color = on_screen(*rgba);
                        mesh.colored_vertex(pos2(x, rect.top()), color);
                        mesh.colored_vertex(pos2(x, rect.bottom()), color);
                        if i > 0 {
                            let n = i as u32 * 2;
                            mesh.add_triangle(n - 2, n - 1, n);
                            mesh.add_triangle(n - 1, n, n + 1);
                        }
                    }
                    ui.painter().add(Shape::mesh(mesh));
                    let x = part(((value - min) / (max - min)).clamp(0.0, 1.0));
                    let mark = Rect::from_center_size(pos2(x, rect.center().y), vec2(4.0, rect.height() + 2.0));
                    ui.painter().rect(mark, 1.0, Color32::WHITE, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
                    if let Some(p) = response.interact_pointer_pos() {
                        let t = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                        out.push(PickerInput::Slide { id, value: min + t * (max - min) });
                    }
                    let mut typed = value;
                    let field = egui::DragValue::new(&mut typed).range(min..=max).speed((max - min) / 200.0).max_decimals(2).update_while_editing(false);
                    if ui.add(field).changed() {
                        out.push(PickerInput::Slide { id, value: typed });
                    }
                });
            }
            Widget::Image { id, image, mark, width: Some(width) } => {
                let texture = self.texture(ui, &image, egui::TextureOptions::LINEAR);
                let zoom = width / image.size[0].max(1) as f32;
                ui.vertical_centered(|ui| {
                    let (rect, response) = ui.allocate_exact_size(size_of(&image) * zoom, Sense::click_and_drag());
                    ui.painter().image(texture.id(), rect, WHOLE, Color32::WHITE);
                    if let Some(at) = mark {
                        ring(ui.painter(), rect.min + Vec2::from(at) * zoom, 5.0);
                    }
                    if let Some(p) = response.interact_pointer_pos() {
                        out.push(PickerInput::Point { id, at: ((p - rect.min) / zoom).into() });
                    }
                    if response.hovered() {
                        ui.set_cursor_icon(egui::CursorIcon::Crosshair);
                    }
                });
            }
            Widget::Image { id, image, mark, width: None } => self.picture(ui, id, &image, mark, room, out),
        }
    }
    fn texture(&mut self, ui: &Ui, image: &Arc<Image>, options: egui::TextureOptions) -> TextureHandle {
        if let Some((_, texture)) = self.textures.iter().find(|t| Arc::ptr_eq(&t.0, image)) {
            return texture.clone();
        }
        let pixels = image.pixels.iter().map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(*r, *g, *b, *a)).collect();
        let texture = ui.ctx().load_texture(&image.name, egui::ColorImage::new(image.size, pixels), options);
        self.textures.push((image.clone(), texture.clone()));
        texture
    }

    /// A picture to pick colors from, which can be zoomed and moved.
    fn picture(&mut self, ui: &mut Ui, id: usize, image: &Arc<Image>, mark: Option<[f32; 2]>, room: Vec2, out: &mut Vec<PickerInput>) {
        // Up close, it shows its pixels.
        let options = egui::TextureOptions { magnification: egui::TextureFilter::Nearest, ..egui::TextureOptions::LINEAR };
        let texture = self.texture(ui, image, options);
        let whole = size_of(image);
        // Below it are its zoom, and the button to add more.
        let room = if room.y.is_finite() { room } else { vec2(room.x, (ui.available_height() - 60.0).max(100.0)) };
        let height = (whole.y * room.x / whole.x).clamp(LOWEST.min(room.y), room.y);
        let (area, response) = ui.allocate_exact_size(vec2(room.x, height), Sense::click_and_drag());
        let mut look = self.looks.get(&image.name).copied().unwrap_or(Look { zoom: 1.0, center: whole / 2.0 });

        let (space, middle, first, origin) = ui.input(|i| (i.key_down(egui::Key::Space), i.pointer.middle_down(), i.pointer.primary_down(), i.pointer.press_origin()));
        if !ui.input(|i| i.pointer.any_down()) {
            self.grabbed = false;
        } else if response.is_pointer_button_down_on() && (middle || space) {
            // It stays that way until the button is released.
            self.grabbed = true;
        }
        let grabbed = self.grabbed && response.is_pointer_button_down_on();
        if grabbed {
            look.center -= ui.input(|i| i.pointer.delta()) / look.scale(whole, area);
        }
        if let Some(pointer) = response.hover_pos() {
            // Pinching, or the wheel with or without Ctrl, as on the canvas.
            let (pinch, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y));
            look.zoom_at(whole, area, pointer, pinch * (scroll / 200.0).exp());
            // Whatever this is in doesn't scroll as well.
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        look.keep_inside(whole, area);

        let place = look.place(whole, area);
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 3.0, crate::theme::DEEP);
        checks(ui, place.intersect(area));
        painter.image(texture.id(), place, WHOLE, Color32::WHITE);
        let scale = look.scale(whole, area);
        if let Some(at) = mark {
            // The middle of the pixel.
            ring(&painter, place.min + (Vec2::from(at) + Vec2::splat(0.5)) * scale, (scale / 2.0).clamp(5.0, 12.0));
        }
        // A press beside the picture isn't for a color.
        let pressed = (first && response.is_pointer_button_down_on() && origin.is_some_and(|p| place.contains(p))) || response.clicked();
        if !grabbed
            && pressed
            && let Some(p) = response.interact_pointer_pos()
            && (first || place.contains(p))
        {
            // Only what can be seen.
            let p = area.clamp(p);
            out.push(PickerInput::Point { id, at: ((p - place.min) / scale).into() });
        }
        if grabbed {
            ui.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if response.hovered() {
            ui.set_cursor_icon(if space { egui::CursorIcon::Grab } else { egui::CursorIcon::Crosshair });
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (text, name, factor) in [("-", "Zoom out", 1.0 / 1.5), ("+", "Zoom in", 1.5)] {
                let button = ui.add(egui::Button::new(text).min_size(vec2(24.0, 0.0))).on_hover_text(name);
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if button.clicked() {
                    // Towards the color that is chosen, if it can be seen.
                    let at = mark.map(|m| place.min + (Vec2::from(m) + Vec2::splat(0.5)) * scale).filter(|p| area.contains(*p));
                    look.zoom_at(whole, area, at.unwrap_or(area.center()), factor);
                }
            }
            if ui.button("Fit").on_hover_text("Show the whole picture").clicked() {
                look = Look { zoom: 1.0, center: whole / 2.0 };
            }
            let percent = ui.weak(format!("{:.0}%", look.scale(whole, area) * ui.pixels_per_point() * 100.0));
            percent.on_hover_text("Zoom with the wheel. Move the picture with Space+drag or the middle button");
        });
        look.keep_inside(whole, area);
        self.looks.insert(image.name.clone(), look);
    }
}

/// The least height for a picture, so that there is room to zoom in on a wide one.
const LOWEST: f32 = 170.0;
/// The largest that a pixel gets, in points.
const LARGEST: f32 = 48.0;
const WHOLE: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

fn size_of(image: &Image) -> Vec2 {
    Vec2::from(image.size.map(|n| n.max(1) as f32))
}

/// The mark on the color that is chosen.
fn ring(painter: &egui::Painter, at: Pos2, size: f32) {
    painter.circle_stroke(at, size + 1.0, Stroke::new(1.5, Color32::BLACK));
    painter.circle_stroke(at, size, Stroke::new(1.5, Color32::WHITE));
}

/// Which part of a picture shows.
#[derive(Clone, Copy, Debug)]
struct Look {
    /// At 1, the whole picture fits.
    zoom: f32,
    /// What is in the middle, in pixels of the picture.
    center: Vec2,
}

impl Look {
    fn fit(whole: Vec2, area: Rect) -> f32 {
        (area.width() / whole.x).min(area.height() / whole.y).max(1e-4)
    }
    /// The size of a pixel, in points.
    fn scale(&self, whole: Vec2, area: Rect) -> f32 {
        Look::fit(whole, area) * self.zoom
    }
    /// Where the picture is on the screen. Parts can be outside the area.
    fn place(&self, whole: Vec2, area: Rect) -> Rect {
        let scale = self.scale(whole, area);
        Rect::from_min_size(area.center() - self.center * scale, whole * scale)
    }
    /// Zooms while a point on the screen stays where it is.
    fn zoom_at(&mut self, whole: Vec2, area: Rect, at: Pos2, factor: f32) {
        let away = at - area.center();
        let under = self.center + away / self.scale(whole, area);
        self.zoom = (self.zoom * factor).clamp(1.0, (LARGEST / Look::fit(whole, area)).max(1.0));
        self.center = under - away / self.scale(whole, area);
        self.keep_inside(whole, area);
    }
    /// No empty room beside the picture, unless all of it shows.
    fn keep_inside(&mut self, whole: Vec2, area: Rect) {
        let half = area.size() / self.scale(whole, area) / 2.0;
        for k in 0..2 {
            self.center[k] = if whole[k] <= half[k] * 2.0 { whole[k] / 2.0 } else { self.center[k].clamp(half[k], whole[k] - half[k]) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton};
    use studio_compiler::Registry;
    use studio_model::json::Value;

    const AREA: Rect = Rect { min: pos2(10.0, 20.0), max: pos2(210.0, 120.0) };

    #[test]
    fn zooming_keeps_the_pixel_under_the_pointer_and_never_loses_the_picture() {
        let whole = vec2(400.0, 100.0);
        let mut look = Look { zoom: 1.0, center: whole / 2.0 };
        assert_eq!(look.place(whole, AREA), Rect::from_min_size(pos2(10.0, 45.0), vec2(200.0, 50.0)));
        let at = pos2(70.0, 75.0);
        let pixel = |look: &Look| (at - look.place(whole, AREA).min) / look.scale(whole, AREA);
        look.zoom_at(whole, AREA, at, 4.0);
        let before = pixel(&look);
        look.zoom_at(whole, AREA, at, 2.0);
        assert!((pixel(&look) - before).length() < 0.01);
        look.center = vec2(9000.0, -50.0);
        look.keep_inside(whole, AREA);
        assert!(look.place(whole, AREA).expand(0.01).contains_rect(AREA));
        look.zoom_at(whole, AREA, at, 1e-9);
        assert_eq!((look.zoom, look.center), (1.0, whole / 2.0));
        look.zoom_at(whole, AREA, at, 1e9);
        assert!((look.scale(whole, AREA) - LARGEST).abs() < 0.01);
    }

    #[test]
    fn a_color_model_can_be_zoomed_and_moved_without_picking_a_color() {
        let id = Id::parse("the-sheet").unwrap();
        let image = Arc::new(Image { name: "sheet".into(), size: [200, 200], pixels: (0..40_000).map(|i| [(i % 200) as u8, (i / 200) as u8, 0, 255]).collect() });
        let (images, models, registry) = ([(id.clone(), image)].into(), Default::default(), Registry::builtin());
        let swatches = Swatches::new(&registry, &models, &images);
        let ctx = egui::Context::default();
        let mut picker = Picker::default();
        let mut color = Color::Picked { picker: "core.model".into(), version: 1, params: vec![("image".into(), Value::id(&id)), ("x".into(), Value::float(5.0)), ("y".into(), Value::float(5.0))] };
        let (mut time, mut changes) = (0.0, 0);
        let mut redraw = |picker: &mut Picker, events: Vec<Event>| {
            time += 0.1;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 500.0))), events, time: Some(time), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                if let Some(new) = picker.inline(ui, "test", &color, &swatches) {
                    color = new;
                    changes += 1;
                }
            });
            output.textures_delta.clear();
            let Color::Picked { params, .. } = &color else { panic!() };
            let at = |name: &str| params.iter().find(|p| p.0 == name).unwrap().1.as_float().unwrap();
            (changes, [at("x"), at("y")])
        };
        let press = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        let space = |pressed| Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        let (a, b) = (pos2(100.0, 200.0), pos2(130.0, 220.0));
        for _ in 0..3 {
            redraw(&mut picker, vec![Event::PointerMoved(a)]);
        }
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, 300.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel };
        redraw(&mut picker, vec![wheel]);
        for _ in 0..10 {
            redraw(&mut picker, vec![]);
        }
        let zoomed = picker.looks["sheet"];
        assert!(zoomed.zoom > 3.0, "{zoomed:?}");
        // The middle button, and the space bar with the first one.
        for (button, keys) in [(PointerButton::Middle, false), (PointerButton::Primary, true)] {
            let before = picker.looks["sheet"].center;
            if keys {
                redraw(&mut picker, vec![space(true)]);
            }
            redraw(&mut picker, vec![Event::PointerMoved(a)]);
            redraw(&mut picker, vec![press(a, button, true)]);
            redraw(&mut picker, vec![Event::PointerMoved(b)]);
            if keys {
                redraw(&mut picker, vec![space(false)]);
            }
            let (changes, _) = redraw(&mut picker, vec![press(b, button, false)]);
            assert_eq!(changes, 0, "{button:?}");
            assert!(picker.looks["sheet"].center.x < before.x - 3.0, "{button:?}");
        }
        // A click picks what is under it.
        redraw(&mut picker, vec![Event::PointerMoved(a)]);
        redraw(&mut picker, vec![press(a, PointerButton::Primary, true)]);
        let (changes, at) = redraw(&mut picker, vec![press(a, PointerButton::Primary, false)]);
        let center = picker.looks["sheet"].center;
        assert!(changes > 0 && (at[0] - center.x).abs() < 45.0 && at != [5.0, 5.0], "{at:?} {center:?}");
    }
}
