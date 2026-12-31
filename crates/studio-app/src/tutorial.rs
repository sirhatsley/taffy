//! Lessons that show how to use the program, step by step, while the user works on a
//! project of their own. A card says what to do, a line goes around the place to look
//! at, and the program notices when it is done.
//!
//! What a lesson says is in a file of its own, such as `tutorial/first_drawing.rs`.
//! `TUTORIAL.md` says how to change one or add another.

mod first_drawing;

use crate::app::Open;
use crate::theme;
use crate::workspace::Panel;
use eframe::egui::{self, Color32, FontId, LayerId, Order, Rect, Stroke, StrokeKind, Ui, text::LayoutJob, vec2};
use std::collections::HashMap;
use std::sync::Arc;
use studio_model::{Id, Node, Scene, commands as cmd};

pub struct Lesson {
    /// What the Help menu calls it.
    pub name: &'static str,
    pub steps: &'static [Step],
}

/// Every lesson, in the order of the Help menu. The start screen offers the first.
pub const LESSONS: &[Lesson] = &[first_drawing::LESSON];

pub struct Step {
    pub title: &'static str,
    /// What to do. `Backticks` go around keys and the names of buttons, and an empty
    /// line starts a paragraph.
    pub text: &'static str,
    /// Where to look.
    pub at: Spot,
    /// The panels that it needs, which open by themselves.
    pub panels: &'static [Panel],
    pub done: Done,
}

#[derive(Clone, Copy)]
pub enum Spot {
    Nowhere,
    Panel(Panel),
    /// Something that calls [`mark`] with this name.
    Named(&'static str),
}

#[derive(Clone, Copy)]
pub enum Done {
    /// There is only something to read.
    Read,
    /// Something has to be there, or has to have changed since the step began.
    When(fn(&Now) -> bool),
}

/// What a step can look at to find out whether it is done.
pub struct Now<'a> {
    pub open: &'a Open,
    pub scene: &'a Scene,
    /// The scene as it was when the step began.
    pub before: &'a Scene,
}

impl<'a> Now<'a> {
    /// The selected layer.
    pub fn layer(&self) -> Option<&'a Id> {
        self.open.selected.as_ref().filter(|id| self.scene.layers.contains_key(*id))
    }
    /// The nodes of its drawing on this frame, front to back.
    pub fn nodes(&self) -> Vec<&'a Arc<Node>> {
        let shown = self.layer().and_then(|l| crate::graph::shown(self.scene, l, self.open.frame()));
        shown.into_iter().flat_map(|p| self.scene.nodes_in(p)).filter_map(|n| self.scene.nodes.get(n)).filter(|n| n.drawing.is_some()).collect()
    }
    /// Its Brush nodes that are a sketch, or the ones that aren't.
    pub fn brushes(&self, sketch: bool) -> Vec<&'a Arc<Node>> {
        self.nodes().into_iter().filter(|n| n.kind == cmd::STROKE && n.is_sketch() == sketch).collect()
    }
    /// Everything that is drawn on it with some of its nodes.
    pub fn art(&self, nodes: &[&'a Arc<Node>]) -> Vec<&'a studio_model::Art> {
        let cel = self.layer().and_then(|l| self.scene.cel_at(l, self.open.frame())).and_then(|c| self.scene.cels.get(c));
        let art = cel.and_then(|c| c.art.as_ref());
        art.into_iter().flat_map(|a| nodes.iter().map(|n| a.own(n.own.as_deref()))).collect()
    }
}

/// A setting of a node, if it was set.
pub fn has<'a>(node: &'a Node, setting: &str) -> Option<&'a studio_model::json::Value> {
    node.params.iter().find(|(key, _)| key == setting).map(|(_, v)| v)
}

fn marks() -> egui::Id {
    egui::Id::unique("tutorial marks")
}
/// Says where something is, so that a step can point at it.
pub fn mark(ui: &Ui, name: &'static str, rect: Rect) {
    let now = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<HashMap<&'static str, (Rect, u64)>>(marks()).insert(name, (rect, now)));
}
/// Where it is, if it still shows.
fn find(ctx: &egui::Context, name: &str) -> Option<Rect> {
    let now = ctx.cumulative_pass_nr();
    let (rect, seen) = ctx.data(|d| d.get_temp::<HashMap<&'static str, (Rect, u64)>>(marks()))?.get(name).copied()?;
    (now - seen <= 1).then_some(rect)
}

/// A lesson that is going on.
pub struct Tutorial {
    lesson: &'static Lesson,
    step: usize,
    /// The step that `before` is for.
    began: Option<usize>,
    before: Option<Scene>,
    /// Once a step is done, it stays so.
    done: bool,
}

/// What came of a redraw.
#[derive(Default)]
pub struct Outcome {
    /// Panels to open.
    pub panels: &'static [Panel],
    /// It is over. `finished` says whether that was at the end.
    pub closed: bool,
    pub finished: bool,
}

const WIDTH: f32 = 300.0;
const GOOD: Color32 = Color32::from_rgb(140, 214, 150);

impl Tutorial {
    pub fn new(lesson: &'static Lesson) -> Tutorial {
        Tutorial { lesson, step: 0, began: None, before: None, done: false }
    }

    #[cfg(test)]
    pub fn title(&self) -> &'static str {
        self.lesson.steps[self.step].title
    }
    #[cfg(test)]
    pub fn is_done(&self) -> bool {
        self.done
    }
    pub fn go(&mut self, step: usize) {
        self.step = step.min(self.lesson.steps.len() - 1);
        self.began = None;
    }
    pub fn next(&mut self) {
        self.go(self.step + 1);
    }

    /// Looks at what the user did. Returns whether the step has just begun.
    pub fn update(&mut self, open: &Open) -> bool {
        let scene = open.editor.scene();
        let begins = self.began != Some(self.step);
        if begins {
            (self.began, self.before, self.done) = (Some(self.step), Some(scene.clone()), false);
        }
        let before = self.before.as_ref().unwrap_or(scene);
        self.done |= match self.lesson.steps[self.step].done {
            Done::Read => true,
            Done::When(done) => done(&Now { open, scene, before }),
        };
        begins
    }

    /// Shows the card, and what it is about.
    pub fn show(&mut self, ui: &Ui, open: &Open) -> Outcome {
        let mut out = Outcome::default();
        let step = &self.lesson.steps[self.step];
        if self.update(open) {
            out.panels = step.panels;
        }
        let place = match step.at {
            Spot::Nowhere => None,
            Spot::Panel(panel) => find(ui.ctx(), panel.name()),
            Spot::Named(name) => find(ui.ctx(), name),
        };
        if let Some(place) = place.filter(|_| !self.done || matches!(step.done, Done::Read)) {
            // It moves for a while, to be noticed, and then stays still.
            let time = ui.input(|i| i.time);
            let glow = 0.75 + 0.25 * (time * 3.0).cos() as f32;
            let painter = ui.ctx().layer_painter(LayerId::new(Order::Middle, egui::Id::unique("tutorial place")));
            painter.rect_stroke(place.shrink(1.0), 5.0, Stroke::new(2.5, theme::ACCENT.gamma_multiply(glow)), StrokeKind::Inside);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }

        let (last, count) = (self.step + 1 == self.lesson.steps.len(), self.lesson.steps.len());
        let frame = egui::Frame::window(ui.style()).inner_margin(14);
        // Each step has another height, so the place is that of a lower corner. In the one of
        // the window, over the end of the timeline, it leaves the picture free.
        let corner = ui.ctx().content_rect().right_bottom() - vec2(14.0, 40.0);
        let window = egui::Window::new("Tutorial").id(egui::Id::unique("tutorial")).title_bar(false).resizable(false).frame(frame);
        let window = window.pivot(egui::Align2::RIGHT_BOTTOM).default_pos(corner).constrain_to(ui.ctx().content_rect().shrink(4.0));
        window.show(ui.ctx(), |ui| {
            ui.set_width(WIDTH);
            ui.horizontal(|ui| {
                ui.menu_button(egui::RichText::new(format!("{} of {count}", self.step + 1)).small(), |ui| {
                    for (i, step) in self.lesson.steps.iter().enumerate() {
                        if ui.add(egui::Button::selectable(i == self.step, step.title)).clicked() {
                            self.go(i);
                        }
                    }
                })
                .response
                .on_hover_text("Go to another step");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").on_hover_text("Help > Tutorial opens it again").clicked() {
                        out.closed = true;
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(egui::RichText::new(step.title).font(theme::bold(16.0)).color(theme::STRONG));
            ui.add_space(4.0);
            for (i, paragraph) in step.text.split("\n\n").enumerate() {
                if i > 0 {
                    ui.add_space(4.0);
                }
                ui.add(egui::Label::new(marked(paragraph)).wrap());
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(self.step > 0, egui::Button::new("Back")).clicked() {
                    self.go(self.step - 1);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let go = match (last, self.done) {
                        (true, _) => theme::main_button(ui, "Finish"),
                        (_, true) => theme::main_button(ui, "Next"),
                        _ => ui.button("Skip"),
                    };
                    if go.clicked() {
                        if last {
                            (out.closed, out.finished) = (true, true);
                        } else {
                            self.next();
                        }
                    }
                    if self.done && matches!(step.done, Done::When(_)) {
                        ui.label(egui::RichText::new("Done!").font(theme::bold(12.5)).color(GOOD));
                    }
                });
            });
        });
        out
    }
}

/// Text where what is in backticks stands out.
fn marked(text: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (i, part) in text.split('`').enumerate().filter(|p| !p.1.is_empty()) {
        let plain = egui::TextFormat { font_id: FontId::proportional(13.0), color: theme::TEXT, line_height: Some(19.0), ..Default::default() };
        let format = if i % 2 == 0 { plain } else { egui::TextFormat { font_id: theme::bold(12.5), color: theme::ACCENT, ..plain } };
        job.append(part, 0.0, format);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_says_something_and_marks_come_in_pairs() {
        for step in LESSONS.iter().flat_map(|l| l.steps) {
            assert!(!step.title.is_empty() && step.text.len() > 20, "{}", step.title);
            assert_eq!(step.text.matches('`').count() % 2, 0, "{}", step.title);
            // Long ones aren't read, and may not fit on a small screen.
            assert!(step.text.len() < 520, "{}: {}", step.title, step.text.len());
        }
    }

    #[test]
    fn it_shows_and_can_be_closed_or_gone_through() {
        let dir = std::env::temp_dir().join(format!("studio-tutorial-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        let open = Open::empty(&dir);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut tutorial = Tutorial::new(&LESSONS[0]);
        let mut opened: Vec<Panel> = vec![];
        for step in 0..LESSONS[0].steps.len() {
            tutorial.go(step);
            for _ in 0..3 {
                let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0)));
                let mut output = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| {
                    mark(ui, Panel::Picture.name(), Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0)));
                    let out = tutorial.show(ui, &open);
                    assert!(!out.closed);
                    opened.extend(out.panels);
                });
                output.textures_delta.clear();
            }
            let card = ctx.memory(|m| m.area_rect(egui::Id::unique("tutorial"))).unwrap();
            assert!(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0)).contains_rect(card), "{card:?}");
        }
        // Each step asks for its panels once, so the user can close them again.
        assert_eq!(opened.len(), LESSONS[0].steps.iter().map(|s| s.panels.len()).sum::<usize>());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
