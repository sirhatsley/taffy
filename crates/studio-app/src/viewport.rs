use crate::player::Player;
use eframe::egui::{self, Rect, Sense, Ui, Vec2};
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, wgpu};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use studio_compiler::{Compiler, Frame};
use studio_model::{ColorModel, Id, Scene, Stroke};
use studio_render::{Display, Error, Picture, Renderer, Shown, View};

/// Samples per pixel while playing, and once the image is still.
const PLAYING: u32 = 4;
const STILL: u32 = 64;
/// How long to draw for before letting the interface respond again.
const TIME: Duration = Duration::from_millis(10);
const ZOOM: std::ops::RangeInclusive<f32> = 0.02..=64.0;

/// Shows the scene. Positions are in scene units, and zoom is in physical
/// pixels per unit.
pub struct Viewport {
    center: Vec2,
    zoom: f32,
    /// Keep the whole page in view when the window changes.
    fitted: bool,
    /// The frame number and version of the scene, and the compiled frame.
    frame: Option<((i32, u64), Arc<Frame>)>,
    /// The one that shows, which is older while the driver prepares the next.
    drawn: Option<((i32, u64), Arc<Frame>)>,
    waiting: Option<f64>,
    picture: Option<Picture>,
    /// Which frame the picture is of.
    picture_key: Option<(i32, u64)>,
    shown: Option<Shown>,
    /// Where the view was last drawn, in points.
    rect: Rect,
    /// Where the menu was asked for.
    menu: Option<egui::Pos2>,
    /// What is drawing at the moment.
    source: Option<PenSource>,
    /// The pen's last known pressure, once it has reported any.
    pressure: Option<f32>,
}

#[derive(Clone, Copy, PartialEq)]
enum PenSource {
    /// A pen, or a finger.
    Touch(egui::TouchId),
    Mouse,
}

/// Input for the drawing tool. Positions are in scene units. Pressure goes from
/// 0 to 1, and is `None` for a mouse, or for a pen that isn't pressing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PenEvent {
    Down([f32; 2], Option<f32>),
    Move([f32; 2], Option<f32>),
    Up,
    Cancel,
}

pub struct Gpu {
    pub renderer: Renderer,
    pub display: Display,
}

pub struct Source<'a> {
    pub scene: &'a Scene,
    /// Changes whenever the scene or the live stroke does.
    pub version: u64,
    /// A stroke that is being drawn, and the cel it is on.
    pub live: Option<(&'a Id, &'a Stroke)>,
    pub colors: &'a BTreeMap<Id, ColorModel>,
    pub compiler: &'a mut Compiler,
    /// The size of the page.
    pub resolution: [u32; 2],
}

struct Paint(Shown);
impl CallbackTrait for Paint {
    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, _: &CallbackResources) {
        self.0.draw(pass);
    }
}

/// Where the picture is on the screen.
#[derive(Clone, Copy)]
pub struct Place {
    middle: egui::Pos2,
    center: Vec2,
    zoom: f32,
}

impl Place {
    /// Where a point of the picture is, with the number of pixels per point.
    pub fn on_screen(&self, scale: f32, p: [f32; 2]) -> egui::Pos2 {
        self.middle + (Vec2::from(p) - self.center) * self.zoom / scale
    }
}

impl Viewport {
    pub fn new() -> Viewport {
        Viewport {
            center: Vec2::ZERO,
            zoom: 1.0,
            fitted: true,
            frame: None,
            drawn: None,
            waiting: None,
            picture: None,
            picture_key: None,
            shown: None,
            rect: Rect::ZERO,
            menu: None,
            source: None,
            pressure: None,
        }
    }

    pub fn fit(&mut self) {
        self.fitted = true;
    }
    pub fn zoom(&self) -> f32 {
        self.zoom
    }
    /// Since when the graphics driver has been preparing a new frame, in
    /// seconds. Until it is done, an older one shows.
    pub fn waiting(&self) -> Option<f64> {
        self.waiting
    }
    pub fn samples(&self) -> u32 {
        self.picture.as_ref().map_or(0, Picture::samples)
    }
    /// Things on this frame that couldn't be drawn.
    pub fn problems(&self) -> impl Iterator<Item = String> {
        self.frame.iter().flat_map(|(_, f)| f.problems.iter().map(|p| p.to_string()))
    }

    /// The pen's pressure, if it has ever reported any.
    pub fn pressure(&self) -> Option<f32> {
        self.pressure
    }

    pub fn place(&self) -> Place {
        Place { middle: self.rect.center(), center: self.center, zoom: self.zoom }
    }
    /// The point of the picture at a place on the screen.
    pub fn in_picture(&self, ui: &Ui, p: egui::Pos2) -> [f32; 2] {
        (self.center + (p - self.rect.center()) * ui.pixels_per_point() / self.zoom).into()
    }
    /// Where the right button was clicked since the last redraw.
    pub fn take_menu(&mut self) -> Option<egui::Pos2> {
        self.menu.take()
    }
    #[cfg(test)]
    pub fn center(&self) -> Vec2 {
        self.center
    }
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// The size of the view in physical pixels.
    fn size(&self, ui: &Ui) -> Option<[u32; 2]> {
        let scale = ui.pixels_per_point();
        // Rounded the same way as egui does it, so that pixels line up.
        let pixels = |low: f32, high: f32| (high * scale).round() as i64 - (low * scale).round() as i64;
        let size = [pixels(self.rect.left(), self.rect.right()), pixels(self.rect.top(), self.rect.bottom())];
        size.iter().all(|n| *n > 0).then(|| size.map(|n| n as u32))
    }

    /// Takes up the space, and handles input. With `drawing` off, dragging
    /// moves the view. `brush` is the size of the brush in scene units.
    pub fn input(&mut self, ui: &mut Ui, page: [u32; 2], drawing: bool, brush: f32) -> Vec<PenEvent> {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.rect = rect;
        let Some(size) = self.size(ui) else { return vec![] };
        self.menu = response.secondary_clicked().then(|| response.interact_pointer_pos()).flatten().filter(|_| self.source.is_none());
        // A stroke in progress stays where it is on the screen.
        if self.source.is_none() {
            self.navigate(ui, &response, rect, size, page, drawing);
        }
        if !drawing && self.source.is_none() {
            return vec![];
        }
        let events = self.pen_events(ui, &response);
        if let Some(pointer) = response.hover_pos().or(response.interact_pointer_pos()) {
            ui.set_cursor_icon(egui::CursorIcon::Crosshair);
            let radius = (brush * self.zoom / ui.pixels_per_point() / 2.0).max(1.0);
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, ui.scope_id())).with_clip_rect(rect);
            painter.circle_stroke(pointer, radius + 1.0, egui::Stroke::new(1.0, egui::Color32::from_white_alpha(150)));
            painter.circle_stroke(pointer, radius, egui::Stroke::new(1.0, egui::Color32::from_black_alpha(170)));
        }
        events
    }

    /// Pens can report many positions between two redraws, so this reads every
    /// event and not only the latest position.
    fn pen_events(&mut self, ui: &Ui, response: &egui::Response) -> Vec<PenEvent> {
        let scale = ui.pixels_per_point();
        let place = |p: egui::Pos2| {
            let p = self.center + (p - self.rect.center()) * scale / self.zoom;
            [p.x, p.y]
        };
        // False if something else is on top, such as a menu.
        // Asks for the place of the press, since after a slow redraw the pointer
        // can already be somewhere else, with the button released.
        let free = |p| ui.ctx().layer_id_at(p).is_none_or(|l| l == response.layer_id);
        let starts = |p: egui::Pos2| self.rect.contains(p) && free(p);
        let mut out = vec![];
        let mut source = self.source;
        let mut pressure = self.pressure;
        let events = ui.input(|i| i.events.clone());
        for event in events {
            use egui::{Event, PointerButton::Primary, TouchPhase};
            match event {
                Event::Touch { id, phase, pos, force, .. } => {
                    let force = force.map(|f| f.clamp(0.0, 1.0));
                    if force.is_some() || pressure.is_some() {
                        pressure = Some(force.unwrap_or(0.0));
                    }
                    let same = source == Some(PenSource::Touch(id));
                    match phase {
                        TouchPhase::Start if source.is_none() && starts(pos) => {
                            source = Some(PenSource::Touch(id));
                            out.push(PenEvent::Down(place(pos), force));
                        }
                        TouchPhase::Move if same => out.push(PenEvent::Move(place(pos), force)),
                        TouchPhase::End | TouchPhase::Cancel if same => {
                            source = None;
                            out.push(if phase == TouchPhase::End { PenEvent::Up } else { PenEvent::Cancel });
                        }
                        _ => {}
                    }
                }
                // Pens also send mouse events, which are ignored while the pen draws.
                Event::PointerButton { pos, button: Primary, pressed: true, .. } if source.is_none() && starts(pos) => {
                    source = Some(PenSource::Mouse);
                    out.push(PenEvent::Down(place(pos), None));
                }
                Event::PointerMoved(pos) if source == Some(PenSource::Mouse) => {
                    out.push(PenEvent::Move(place(pos), None));
                }
                Event::PointerButton { button: Primary, pressed: false, .. } | Event::WindowFocused(false)
                    if source == Some(PenSource::Mouse) =>
                {
                    source = None;
                    out.push(PenEvent::Up);
                }
                _ => {}
            }
        }
        (self.source, self.pressure) = (source, pressure);
        out
    }

    /// Draws the scene. Returns whether a new frame was shown.
    pub fn paint(&mut self, ui: &Ui, gpu: &mut Gpu, player: &Player, source: Source) -> Result<bool, Error> {
        let Some(size) = self.size(ui) else { return Ok(false) };
        let unit = 1.0 / self.zoom;
        let origin = [self.center.x - size[0] as f32 * unit / 2.0, self.center.y - size[1] as f32 * unit / 2.0];
        let view = View { origin, pixel_size: unit, size };
        let key = (player.frame(), source.version);
        let changed = self.frame.as_ref().is_none_or(|(k, _)| *k != key);
        if changed {
            let frame = match source.live {
                None => source.compiler.compile(source.scene, source.colors, key.0),
                Some((cel, stroke)) => source.compiler.compile_live(source.scene, source.colors, key.0, cel, stroke),
            };
            // A picture that is held is there already.
            match &mut self.frame {
                Some((old, same)) if old.1 == key.1 && same.problems == frame.problems && same.is_same_picture(&frame) => {
                    let old = std::mem::replace(old, key);
                    self.drawn.iter_mut().filter(|d| d.0 == old).for_each(|d| d.0 = key);
                    self.picture_key = self.picture_key.map(|k| if k == old { key } else { k });
                }
                last => *last = Some((key, Arc::new(frame))),
            }
        }
        let Some((_, frame)) = &self.frame else { return Ok(false) };
        // Building a shader can take the graphics driver seconds. The last frame
        // stays until then, and the window keeps working.
        let context = ui.ctx().clone();
        let ready = gpu.renderer.prepare(frame, move || context.request_repaint());
        let now = ui.input(|i| i.time);
        self.waiting = if ready { None } else { self.waiting.or(Some(now)) };
        if ready && self.drawn.as_ref().is_none_or(|(k, _)| *k != key) {
            self.drawn = Some((key, frame.clone()));
            self.picture_key = None;
        }
        let Some((drawn, frame)) = &self.drawn else { return Ok(false) };
        // An old frame can't be drawn again once its curves have moved.
        let current = frame.generation == source.compiler.geometry().generation();
        let changed = self.picture_key != Some(*drawn);
        if (changed || self.picture.as_ref().is_none_or(|p| *p.view() != view)) && (ready || current) {
            self.shown = None;
            self.picture = Some(match self.picture.take() {
                Some(old) => gpu.renderer.restart(source.compiler, frame, &view, old)?,
                None => gpu.renderer.start(source.compiler, frame, &view)?,
            });
            self.picture_key = Some(*drawn);
        }
        let Some(picture) = &mut self.picture else { return Ok(changed) };
        let target = if player.playing() { PLAYING } else { STILL };
        if picture.samples() < target {
            gpu.renderer.refine(picture, target, TIME)?;
            self.shown = None;
            if picture.samples() < target {
                ui.request_repaint();
            }
        }
        let page = source.resolution.map(|n| n as f32);
        let shown = self.shown.get_or_insert_with(|| gpu.display.show(&gpu.renderer, picture, page));
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(self.rect, Paint(shown.clone())));
        Ok(changed)
    }

    fn navigate(&mut self, ui: &Ui, response: &egui::Response, rect: Rect, size: [u32; 2], page: [u32; 2], drawing: bool) {
        let scale = ui.pixels_per_point();
        use egui::PointerButton::{Middle, Primary};
        let grabbed = response.dragged_by(Middle) || !drawing && response.dragged_by(Primary);
        if grabbed && response.drag_delta() != Vec2::ZERO {
            self.fitted = false;
            self.center -= response.drag_delta() * scale / self.zoom;
        }
        if let Some(pointer) = response.hover_pos() {
            // Pinching, or the wheel with or without Ctrl.
            let (pinch, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y));
            let factor = pinch * (scroll / 200.0).exp();
            if factor != 1.0 {
                self.fitted = false;
                self.zoom_at((pointer - rect.center()) * scale, factor);
            }
        }
        if !drawing && response.hovered() {
            let held = ui.input(|i| i.pointer.any_down());
            ui.set_cursor_icon(if held { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        if !drawing && response.double_clicked() {
            self.fitted = true;
        }
        if self.fitted {
            let page = page.map(|n| n.max(1) as f32);
            self.center = Vec2::from(page) / 2.0;
            let margin = 16.0 * scale;
            let room = size.map(|n| (n as f32 - 2.0 * margin).max(1.0));
            self.zoom = (room[0] / page[0]).min(room[1] / page[1]).clamp(*ZOOM.start(), *ZOOM.end());
        }
    }

    /// Zooms so that the scene stays put under a point, given in pixels from
    /// the middle of the view.
    fn zoom_at(&mut self, point: Vec2, factor: f32) {
        let zoom = (self.zoom * factor).clamp(*ZOOM.start(), *ZOOM.end());
        self.center += point / self.zoom - point / zoom;
        self.zoom = zoom;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_keeps_the_scene_still_under_the_pointer() {
        let mut v = Viewport::new();
        (v.center, v.zoom) = (Vec2::new(960.0, 540.0), 0.5);
        let point = Vec2::new(-200.0, 90.0);
        let under = |v: &Viewport| v.center + point / v.zoom;
        let before = under(&v);
        for factor in [1.5, 0.3, 1000.0, 1e-9] {
            v.zoom_at(point, factor);
            assert!((under(&v) - before).length() < 0.02, "{:?}", under(&v));
            assert!(ZOOM.contains(&v.zoom));
        }
    }

    /// Runs one redraw of a 400 x 300 window that holds only the viewport.
    fn redraw(ctx: &egui::Context, v: &mut Viewport, drawing: bool, events: Vec<egui::Event>) -> Vec<PenEvent> {
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(400.0, 300.0)));
        let mut out = vec![];
        let mut output = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| out = v.input(ui, [400, 300], drawing, 5.0));
        });
        output.textures_delta.clear();
        out
    }

    /// The events that arrive for one pen message on Windows: the touch, and
    /// then the mouse events made from it.
    fn pen(phase: egui::TouchPhase, x: f32, force: Option<f32>) -> Vec<egui::Event> {
        use egui::{Event, PointerButton::Primary, TouchPhase};
        let pos = egui::pos2(x, 150.0);
        let touch = Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(7), phase, pos, force };
        let button = |pressed| Event::PointerButton { pos, button: Primary, pressed, modifiers: Default::default() };
        match phase {
            TouchPhase::Start => vec![touch, Event::PointerMoved(pos), button(true)],
            TouchPhase::Move => vec![touch, Event::PointerMoved(pos)],
            _ => vec![touch, button(false), Event::PointerGone],
        }
    }

    #[test]
    fn every_pen_position_and_pressure_arrives_once() {
        use egui::TouchPhase::{End, Move, Start};
        let (ctx, mut v) = (egui::Context::default(), Viewport::new());
        // The view fits the page with a margin, so its middle stays in the middle.
        for _ in 0..2 {
            // A pen that hovers doesn't draw.
            assert_eq!(redraw(&ctx, &mut v, true, pen(Move, 200.0, None)), []);
        }
        assert_eq!(v.pressure(), None);
        // Several positions between two redraws.
        let events = [pen(Start, 200.0, None), pen(Move, 201.0, Some(0.25)), pen(Move, 202.0, Some(0.5))].concat();
        let first = redraw(&ctx, &mut v, true, events);
        let [PenEvent::Down(start, None), PenEvent::Move(_, Some(0.25)), PenEvent::Move(end, Some(0.5))] = first[..] else {
            panic!("{first:?}")
        };
        assert!((start[0] - 200.0).abs() < 1e-3 && (end[0] - start[0] - 2.0 / v.zoom()).abs() < 1e-3, "{first:?}");
        assert_eq!(v.pressure(), Some(0.5));
        // Outside the view, the stroke goes on.
        assert_eq!(redraw(&ctx, &mut v, true, pen(Move, 900.0, Some(1.0))).len(), 1);
        assert_eq!(redraw(&ctx, &mut v, true, pen(End, 900.0, None)), [PenEvent::Up]);
        assert_eq!(v.pressure(), Some(0.0));
        // A whole stroke between two redraws.
        let all = [pen(Start, 100.0, None), pen(Move, 300.0, Some(0.5)), pen(End, 300.0, None)].concat();
        assert_eq!(redraw(&ctx, &mut v, true, all).len(), 3);
        // A tap that starts and ends between two redraws.
        redraw(&ctx, &mut v, true, pen(Move, 100.0, None));
        let tap = redraw(&ctx, &mut v, true, [pen(Start, 100.0, Some(0.3)), pen(End, 100.0, None)].concat());
        assert!(matches!(tap[..], [PenEvent::Down(_, Some(0.3)), PenEvent::Up]), "{tap:?}");
    }

    #[test]
    fn the_mouse_draws_or_moves_the_view() {
        use egui::{Event, PointerButton::Primary};
        let (ctx, mut v) = (egui::Context::default(), Viewport::new());
        let button = |x, pressed| {
            Event::PointerButton { pos: egui::pos2(x, 150.0), button: Primary, pressed, modifiers: Default::default() }
        };
        let moved = |x| Event::PointerMoved(egui::pos2(x, 150.0));
        for drawing in [true, false] {
            for _ in 0..2 {
                redraw(&ctx, &mut v, drawing, vec![moved(200.0)]);
            }
            let center = v.center;
            let mut all = redraw(&ctx, &mut v, drawing, vec![button(200.0, true)]);
            all.extend(redraw(&ctx, &mut v, drawing, vec![moved(230.0), moved(260.0)]));
            all.extend(redraw(&ctx, &mut v, drawing, vec![button(260.0, false)]));
            assert_eq!(all.len(), if drawing { 4 } else { 0 }, "{all:?}");
            assert_eq!(v.center == center, drawing);
            assert!(v.source.is_none() && v.pressure().is_none());
        }
    }
}
