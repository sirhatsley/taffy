//! The window's own frame. On Windows, the menu bar takes the place of the title
//! bar: it moves the window, and has the buttons at its right end. Other systems
//! keep the frame they draw themselves.

use crate::theme;
use eframe::egui::{self, Color32, CursorIcon, Event, PointerButton, Pos2, Rect, ResizeDirection, Sense, Stroke, StrokeKind, Ui, ViewportCommand, pos2, vec2};

/// Whether the menu bar is also the title bar.
pub const OWN_FRAME: bool = cfg!(windows);
/// The height of the menu bar.
pub const HEIGHT: f32 = 36.0;
const BUTTON: f32 = 46.0;
/// The room that the buttons take at the end of the menu bar.
pub const BUTTONS: f32 = if OWN_FRAME { 3.0 * BUTTON } else { 0.0 };
/// How close to the edge the mouse has to be to resize the window.
const EDGE: f32 = 5.0;

/// Lets the bar move the window. Call this before adding what is in the bar, so
/// that buttons and menus come first.
pub fn title_bar(ui: &mut Ui, bar: Rect) {
    if !OWN_FRAME {
        return;
    }
    let bar = ui.interact(bar, ui.scope_id().with("title bar"), Sense::click_and_drag());
    if bar.double_clicked() {
        toggle(ui);
    } else if bar.drag_started_by(PointerButton::Primary) {
        ui.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

fn toggle(ui: &Ui) {
    ui.send_viewport_cmd(ViewportCommand::Maximized(!maximized(ui.ctx())));
}

/// The buttons to minimize, maximize and close, at the right end of the bar.
pub fn buttons(ui: &mut Ui, bar: Rect) {
    if !OWN_FRAME {
        return;
    }
    let maximized = maximized(ui.ctx());
    let names = ["Minimize", if maximized { "Restore" } else { "Maximize" }, "Close"];
    for (i, name) in names.into_iter().enumerate() {
        let left = bar.right() - BUTTON * (names.len() - i) as f32;
        let rect = Rect::from_min_size(pos2(left, bar.top()), vec2(BUTTON, bar.height()));
        let button = ui.interact(rect, ui.scope_id().with(("window", i)), Sense::click());
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        let close = i == 2;
        let mut color = theme::TEXT;
        if button.hovered() || button.has_focus() {
            ui.painter().rect_filled(rect, 0.0, if close { Color32::from_rgb(214, 48, 56) } else { theme::RAISED });
            color = theme::STRONG;
        }
        let (painter, line) = (ui.painter(), Stroke::new(1.0, color));
        let icon = Rect::from_center_size(rect.center(), vec2(10.0, 10.0));
        match i {
            0 => {
                painter.hline(icon.x_range(), icon.center().y, line);
            }
            1 if maximized => {
                let front = Rect::from_min_max(icon.min + vec2(0.0, 2.0), icon.max - vec2(2.0, 0.0));
                painter.rect_stroke(front, 1.0, line, StrokeKind::Middle);
                painter.line(vec![icon.min + vec2(2.0, 0.0), icon.right_top(), icon.right_bottom() - vec2(0.0, 2.0)], line);
            }
            1 => {
                painter.rect_stroke(icon, 1.0, line, StrokeKind::Middle);
            }
            _ => {
                painter.line_segment([icon.left_top(), icon.right_bottom()], line);
                painter.line_segment([icon.right_top(), icon.left_bottom()], line);
            }
        }
        if button.clicked() {
            match i {
                0 => ui.send_viewport_cmd(ViewportCommand::Minimized(true)),
                1 => toggle(ui),
                _ => ui.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }
}

/// The edge or corner of the window at a position.
fn edge(window: Rect, at: Pos2) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    if !window.contains(at) {
        return None;
    }
    // Corners reach further along the edges, so that they are easier to hit.
    let near = |distance: f32, size: f32| distance < size;
    let (left, right) = (at.x - window.left(), window.right() - at.x);
    let (top, bottom) = (at.y - window.top(), window.bottom() - at.y);
    let on_edge = left.min(right).min(top).min(bottom) < EDGE;
    if !on_edge {
        return None;
    }
    let corner = 2.0 * EDGE;
    Some(match (near(left, corner), near(right, corner), near(top, corner), near(bottom, corner)) {
        (true, _, true, _) => NorthWest,
        (_, true, true, _) => NorthEast,
        (true, _, _, true) => SouthWest,
        (_, true, _, true) => SouthEast,
        (true, ..) => West,
        (_, true, ..) => East,
        (_, _, true, _) => North,
        _ => South,
    })
}

/// Resizes the window when its edge is pressed. This takes the press out of the
/// input, because a brush would draw with it otherwise.
pub fn resize(ctx: &egui::Context, input: &mut egui::RawInput) {
    // Pens and fingers send both kinds of events. They go on drawing up to the edge.
    let touch = input.events.iter().any(|e| matches!(e, Event::Touch { .. }));
    if !OWN_FRAME || touch || maximized(ctx) {
        return;
    }
    let window = ctx.content_rect();
    input.events.retain(|event| {
        if let Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } = event
            && let Some(direction) = edge(window, *pos)
        {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            return false;
        }
        true
    });
}

/// Shows that an edge can be pressed. Call this last, since it replaces the cursor.
pub fn resize_cursor(ctx: &egui::Context) {
    if !OWN_FRAME || maximized(ctx) || ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    use ResizeDirection::*;
    let Some(direction) = ctx.pointer_hover_pos().and_then(|at| edge(ctx.content_rect(), at)) else { return };
    ctx.set_cursor_icon(match direction {
        North => CursorIcon::ResizeNorth,
        South => CursorIcon::ResizeSouth,
        East => CursorIcon::ResizeEast,
        West => CursorIcon::ResizeWest,
        NorthEast => CursorIcon::ResizeNorthEast,
        SouthEast => CursorIcon::ResizeSouthEast,
        NorthWest => CursorIcon::ResizeNorthWest,
        SouthWest => CursorIcon::ResizeSouthWest,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners_resize_and_the_rest_does_not() {
        use ResizeDirection::*;
        let window = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let at = |x, y| edge(window, pos2(x, y));
        assert_eq!(at(400.0, 300.0), None);
        assert_eq!(at(400.0, 8.0), None);
        assert_eq!(at(8.0, 8.0), None);
        assert_eq!(at(400.0, 2.0), Some(North));
        assert_eq!(at(400.0, 598.0), Some(South));
        assert_eq!(at(1.0, 300.0), Some(West));
        assert_eq!(at(799.0, 300.0), Some(East));
        assert_eq!(at(8.0, 1.0), Some(NorthWest));
        assert_eq!(at(799.0, 8.0), Some(NorthEast));
        assert_eq!(at(1.0, 592.0), Some(SouthWest));
        assert_eq!(at(792.0, 599.0), Some(SouthEast));
        assert_eq!(at(-3.0, 300.0), None);
    }
}
