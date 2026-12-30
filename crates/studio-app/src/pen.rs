//! The side button of a pen. winit reports every pen that touches the tablet as
//! a finger, and leaves out which button is held. This looks at the messages
//! from Windows before winit does, and turns the side button into the right
//! mouse button, for the whole window. Other systems already send a right click.
//!
//! It also makes every right click count, however long it takes and however far
//! the pen or the mouse slips meanwhile. The menu opens where the button went down.

use eframe::egui::{self, Event, PointerButton, Pos2};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// Shared by the program and what reads the messages, which are on one thread.
pub type Shared = Rc<RefCell<Side>>;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Phase {
    /// Above the tablet.
    Hover,
    Down,
    Touch,
    Up,
    /// Out of reach, or taken by another window.
    Gone,
}

/// What the pen does. The position is in pixels of the window.
#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub phase: Phase,
    pub at: Pos2,
    /// Whether the side button is held.
    pub side: bool,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Press(Pos2),
    Release(Pos2),
}

#[derive(Default)]
pub struct Side {
    /// Whether the button was held in the last report.
    held: bool,
    /// Where it was pressed above the tablet.
    hover: Option<Pos2>,
    /// Where the pen came down on the tablet with the button held.
    touch: Option<Pos2>,
    /// Where the right mouse button was pressed, in points.
    mouse: Option<Pos2>,
    steps: VecDeque<Step>,
    ctx: Option<egui::Context>,
}

impl Side {
    /// The window to wake up when there is something new.
    pub fn wakes(&mut self, ctx: &egui::Context) {
        self.ctx = Some(ctx.clone());
    }

    /// Returns whether the window shouldn't get this, since it would take it for
    /// a left click.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn report(&mut self, r: Report) -> bool {
        let before = self.steps.len();
        let mut ours = false;
        match r.phase {
            Phase::Down => {
                self.hover = None;
                if r.side {
                    self.touch = Some(r.at);
                    ours = true;
                }
            }
            Phase::Touch => ours = self.touch.is_some(),
            Phase::Up => {
                if let Some(at) = self.touch.take() {
                    self.click(at);
                    ours = true;
                }
            }
            // Some pens click like this, and some only when they touch the
            // tablet. It is a click once the button is released, since until
            // then the pen can still come down.
            Phase::Hover if r.side => {
                if !self.held {
                    self.hover = Some(r.at);
                }
            }
            Phase::Hover => {
                if let Some(at) = self.hover.take() {
                    self.click(at);
                }
            }
            Phase::Gone => {
                (self.hover, self.touch) = (None, None);
            }
        }
        // A pen that was lifted with the button held isn't pressing it again.
        self.held = r.side || r.phase == Phase::Up && self.held;
        if self.steps.len() > before
            && let Some(ctx) = &self.ctx
        {
            ctx.request_repaint();
        }
        ours
    }

    /// A press and a release in the same place, so that it is never a drag.
    fn click(&mut self, at: Pos2) {
        self.steps.extend([Step::Press(at), Step::Release(at)]);
    }

    /// Holds back the right mouse button until it is released. With Ctrl it can
    /// still drag, which cuts wires.
    fn hold(&mut self, input: &mut egui::RawInput, scale: f32) {
        let mut clicks = vec![];
        input.events.retain(|e| match e {
            Event::PointerButton { pos, button: PointerButton::Secondary, pressed: true, modifiers } if !modifiers.command => {
                self.mouse = Some(*pos);
                false
            }
            Event::PointerButton { button: PointerButton::Secondary, pressed: false, .. } => match self.mouse.take() {
                Some(at) => {
                    clicks.push(at * scale);
                    false
                }
                None => true,
            },
            Event::WindowFocused(false) => {
                self.mouse = None;
                true
            }
            _ => true,
        });
        clicks.into_iter().for_each(|at| self.click(at));
    }

    /// Adds what happened to the input of the next redraw. A press and its
    /// release go into separate ones, since a menu that opens and sees a press
    /// at the same time would close again.
    pub fn add_to(&mut self, input: &mut egui::RawInput, scale: f32, modifiers: egui::Modifiers) {
        self.hold(input, scale);
        while let Some(step) = self.steps.pop_front() {
            let (at, pressed) = match step {
                Step::Press(at) => (at, true),
                Step::Release(at) => (at, false),
            };
            let pos = at / scale;
            input.events.push(Event::PointerMoved(pos));
            input.events.push(Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers });
            if pressed {
                break;
            }
        }
        if !self.steps.is_empty()
            && let Some(ctx) = &self.ctx
        {
            ctx.request_repaint();
        }
    }
}

/// Reads the messages from Windows.
#[cfg(windows)]
pub fn listen(options: &mut eframe::NativeOptions, side: Shared) {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    options.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_msg_hook(move |message| {
            // SAFETY: winit passes a pointer to a MSG that is valid during this call.
            let report = unsafe { read(&*message.cast()) };
            report.is_some_and(|r| side.borrow_mut().report(r))
        });
    }));
}
#[cfg(not(windows))]
pub fn listen(_: &mut eframe::NativeOptions, _: Shared) {}

/// What a message says about the pen, if it is about one.
#[cfg(windows)]
fn read(message: &windows_sys::Win32::UI::WindowsAndMessaging::MSG) -> Option<Report> {
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::Input::Pointer::{GetPointerPenInfo, GetPointerType, POINTER_FLAG_INCONTACT, POINTER_FLAG_SECONDBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PEN_FLAG_BARREL, PT_PEN, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERLEAVE, WM_POINTERUP, WM_POINTERUPDATE,
    };
    let phase = match message.message {
        WM_POINTERDOWN => Phase::Down,
        WM_POINTERUP => Phase::Up,
        WM_POINTERUPDATE => Phase::Hover,
        WM_POINTERLEAVE | WM_POINTERCAPTURECHANGED => Phase::Gone,
        _ => return None,
    };
    let id = (message.wParam & 0xffff) as u32;
    let mut kind = 0;
    // SAFETY: the pointers are to local variables of the right types.
    if unsafe { GetPointerType(id, &mut kind) } == 0 || kind != PT_PEN {
        return None;
    }
    if phase == Phase::Gone {
        return Some(Report { phase, at: Pos2::ZERO, side: false });
    }
    // SAFETY: all zeros is a valid value, and the pointers are to local variables.
    let (info, at) = unsafe {
        let mut info = std::mem::zeroed();
        if GetPointerPenInfo(id, &mut info) == 0 {
            return None;
        }
        let mut at = info.pointerInfo.ptPixelLocation;
        if ScreenToClient(message.hwnd, &mut at) == 0 {
            return None;
        }
        (info, at)
    };
    let flags = info.pointerInfo.pointerFlags;
    let phase = if phase == Phase::Hover && flags & POINTER_FLAG_INCONTACT != 0 { Phase::Touch } else { phase };
    let side = info.penFlags & PEN_FLAG_BARREL != 0 || flags & POINTER_FLAG_SECONDBUTTON != 0;
    Some(Report { phase, at: egui::pos2(at.x as f32, at.y as f32), side })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use Phase::{Down, Gone, Hover, Touch, Up};

    /// Returns whether each was kept from the window.
    pub fn send(side: &mut Side, reports: &[(Phase, f32, bool)]) -> Vec<bool> {
        reports.iter().map(|(phase, x, held)| side.report(Report { phase: *phase, at: egui::pos2(*x, 300.0), side: *held })).collect()
    }
    /// The presses and releases in each redraw until nothing is left.
    fn redraws(side: &mut Side) -> Vec<Vec<(f32, bool)>> {
        let mut out = vec![];
        while !side.steps.is_empty() {
            let mut input = egui::RawInput::default();
            side.add_to(&mut input, 2.0, egui::Modifiers::NONE);
            let button = |e: &Event| match e {
                Event::PointerButton { pos, button: PointerButton::Secondary, pressed, .. } => Some((pos.x, *pressed)),
                _ => None,
            };
            out.push(input.events.iter().filter_map(button).collect());
        }
        out
    }

    #[test]
    fn the_side_button_is_a_right_click_above_and_on_the_tablet() {
        let click = |x: f32| vec![vec![(x, true)], vec![(x, false)]];
        let mut side = Side::default();
        // Above the tablet, it doesn't change what the window gets.
        assert_eq!(send(&mut side, &[(Hover, 100.0, false), (Hover, 100.0, true), (Hover, 104.0, true), (Hover, 104.0, false)]), [false; 4]);
        assert_eq!(redraws(&mut side), click(50.0));
        // A tap with the button held is one click, not two.
        let tap = [(Hover, 100.0, true), (Down, 100.0, true), (Touch, 100.0, true), (Up, 100.0, false), (Hover, 100.0, true), (Hover, 100.0, false)];
        assert_eq!(send(&mut side, &tap), [false, true, true, true, false, false]);
        assert_eq!(redraws(&mut side), click(50.0));
        // It still is one when the pen slips, and opens the menu where it began.
        send(&mut side, &[(Hover, 100.0, true), (Hover, 300.0, true), (Hover, 300.0, false)]);
        assert_eq!(redraws(&mut side), click(50.0));
        assert_eq!(send(&mut side, &[(Down, 100.0, true), (Touch, 200.0, true), (Up, 220.0, true)]), [true; 3]);
        assert_eq!(redraws(&mut side), click(50.0));
        send(&mut side, &[(Hover, 220.0, false)]);
        assert!(redraws(&mut side).is_empty());
        // Pressing it while drawing isn't.
        let draw = [(Down, 100.0, false), (Touch, 120.0, false), (Touch, 140.0, true), (Up, 140.0, true), (Hover, 140.0, true), (Hover, 140.0, false)];
        assert_eq!(send(&mut side, &draw), [false; 6]);
        send(&mut side, &[(Hover, 100.0, true), (Gone, 0.0, false), (Hover, 100.0, false)]);
        assert!(redraws(&mut side).is_empty());
        // One that is interrupted isn't either.
        send(&mut side, &[(Down, 100.0, true), (Touch, 200.0, true), (Gone, 0.0, false)]);
        assert!(redraws(&mut side).is_empty());
    }

    #[test]
    fn the_right_mouse_button_never_drags_unless_ctrl_is_held() {
        let button = |x: f32, pressed, modifiers| Event::PointerButton { pos: egui::pos2(x, 10.0), button: PointerButton::Secondary, pressed, modifiers };
        let mut side = Side::default();
        let mut redraw = |events: Vec<Event>| {
            let mut input = egui::RawInput { events, ..Default::default() };
            side.add_to(&mut input, 2.0, egui::Modifiers::NONE);
            input.events
        };
        let none = egui::Modifiers::NONE;
        assert_eq!(redraw(vec![button(30.0, true, none)]), []);
        let moved = Event::PointerMoved(egui::pos2(90.0, 10.0));
        assert_eq!(redraw(vec![moved.clone()]), [moved]);
        let back = Event::PointerMoved(egui::pos2(30.0, 10.0));
        assert_eq!(redraw(vec![button(90.0, false, none)]), [back.clone(), button(30.0, true, none)]);
        assert_eq!(redraw(vec![]), [back, button(30.0, false, none)]);
        for pressed in [true, false] {
            let cut = button(30.0, pressed, egui::Modifiers::COMMAND);
            assert_eq!(redraw(vec![cut.clone()]), [cut]);
        }
    }
}
