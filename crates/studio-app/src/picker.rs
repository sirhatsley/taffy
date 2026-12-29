//! Color buttons, and the panel of a color picker. What is in the panel comes
//! from the picker itself: see `ColorPicker` in `studio-compiler`.

use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use std::sync::Arc;
use studio_compiler::color::{from_linear, picker_of};
use studio_compiler::{Image, PickerInput, Swatches, Widget};
use studio_model::{Color, Id};

/// The state shared by all color buttons. One panel can be open at a time.
#[derive(Default)]
pub struct Picker {
    open: Option<Open>,
    /// Images that are on the graphics card.
    textures: Vec<(Arc<Image>, TextureHandle)>,
    /// A picker asked for files. The program shows a dialog and calls `added`.
    wants: Option<usize>,
    added: Option<(usize, Vec<Id>)>,
    /// Makes everything until the button is released one step.
    step: Option<Id>,
}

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

fn checks(ui: &Ui, rect: Rect) {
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
            self.step = None;
            return None;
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

    fn panel(&mut self, ui: &Ui, button: Rect, color: &Color, swatches: &Swatches) -> Option<Color> {
        let registry = swatches.registry();
        let (id, version, params) = picker_of(color);
        let (mut id, mut version, mut params) = (id.to_string(), version, params);
        let mut changed = false;
        let mut inputs = vec![];
        let area = egui::Area::new(ui.scope_id().with("picker")).order(egui::Order::Foreground).fixed_pos(button.left_bottom() + vec2(0.0, 4.0));
        let area = area.constrain_to(ui.ctx().content_rect()).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(230.0);
                ui.horizontal_wrapped(|ui| {
                    for picker in registry.pickers() {
                        let on = picker.id() == id;
                        if ui.add(egui::Button::selectable(on, picker.label())).clicked() && !on {
                            let from = swatches.resolve(color).unwrap_or([0.5, 0.5, 0.5, 1.0]);
                            (id, version, params) = (picker.id().into(), picker.version(), picker.start(from, swatches));
                            changed = true;
                        }
                    }
                });
                ui.separator();
                let Some(picker) = registry.picker(&id, version) else {
                    ui.label(format!("The color picker {id} is not installed. The color is kept."));
                    return;
                };
                for widget in picker.view(&params, swatches) {
                    self.widget(ui, widget, &mut inputs);
                }
            });
        });
        if let Some((id, images)) = self.added.take() {
            inputs.push(PickerInput::Added { id, images });
        }
        if let Some(picker) = registry.picker(&id, version) {
            for input in inputs {
                if let Some(new) = picker.input(&params, &input, swatches) {
                    (params, changed) = (new, true);
                }
            }
        }
        let open = self.open.as_mut()?;
        open.seen = true;
        let outside = |p: Pos2| !area.response.rect.contains(p) && !button.contains(p);
        // Menus of the panel are other layers in front of it.
        let above = |p: Pos2| ui.ctx().layer_id_at(p).is_some_and(|l| l.order == egui::Order::Foreground && l != area.response.layer_id);
        let (escape, press) = ui.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()));
        if !std::mem::take(&mut open.fresh) && self.wants.is_none() && (escape || press.is_some_and(|p| outside(p) && !above(p))) {
            self.open = None;
        }
        changed.then_some(Color::Picked { picker: id, version, params })
    }

    fn widget(&mut self, ui: &mut Ui, widget: Widget, out: &mut Vec<PickerInput>) {
        match widget {
            Widget::Text(text) => drop(ui.label(text)),
            Widget::AddImages { id, label } => {
                if ui.button(label).clicked() {
                    self.wants = Some(id);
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
                    let (rect, response) = ui.allocate_exact_size(vec2(118.0, 16.0), Sense::click_and_drag());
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
            Widget::Image { id, image, mark, width } => {
                let texture = match self.textures.iter().find(|t| Arc::ptr_eq(&t.0, &image)) {
                    Some((_, texture)) => texture.clone(),
                    None => {
                        let pixels = image.pixels.iter().map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(*r, *g, *b, *a)).collect();
                        let picture = egui::ColorImage::new(image.size, pixels);
                        // Small pictures show their pixels.
                        let filter = if width.is_none() && image.size[0] < 200 { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR };
                        let texture = ui.ctx().load_texture(&image.name, picture, filter);
                        self.textures.push((image.clone(), texture.clone()));
                        texture
                    }
                };
                let whole = Vec2::from(image.size.map(|n| n.max(1) as f32));
                let zoom = width.map_or((230.0 / whole.x).min(320.0 / whole.y), |w| w / whole.x);
                ui.vertical_centered(|ui| {
                    let (rect, response) = ui.allocate_exact_size(whole * zoom, Sense::click_and_drag());
                    if width.is_none() {
                        checks(ui, rect);
                    }
                    ui.painter().image(texture.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    if let Some([x, y]) = mark {
                        // The middle of a pixel, if it has a size here.
                        let half = if width.is_none() { 0.5 } else { 0.0 };
                        let at = rect.min + (vec2(x, y) + Vec2::splat(half)) * zoom;
                        let size = (zoom / 2.0).clamp(5.0, 12.0);
                        ui.painter().circle_stroke(at, size + 1.0, Stroke::new(1.5, Color32::BLACK));
                        ui.painter().circle_stroke(at, size, Stroke::new(1.5, Color32::WHITE));
                    }
                    if let Some(p) = response.interact_pointer_pos() {
                        out.push(PickerInput::Point { id, at: ((p - rect.min) / zoom).into() });
                    }
                    if response.hovered() {
                        ui.set_cursor_icon(egui::CursorIcon::Crosshair);
                    }
                });
            }
        }
    }
}
