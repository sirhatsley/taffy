//! From an empty scene to a colored drawing. On the way, the user sets up what the
//! drawings of the project are made of.

use super::{Done, Lesson, Spot, Step, has};
use crate::workspace::Panel;
use studio_compiler::pickers::NAMED;
use studio_model::{Color, Node, Preset, Record, json::Value};

pub const LESSON: Lesson = Lesson { name: "Your first drawing", steps: STEPS };

/// How many colors to make: one each for the sketch, the lines and the fill.
const COLORS: usize = 3;

const STEPS: &[Step] = &[
    Step {
        title: "Welcome to Taffy!",
        text: "You will set up a drawing the way you like to work, and then draw something with it.\n\nEverything you do here is real, so you can go on with this project afterwards. If something goes wrong, `Ctrl+Z` takes it back.",
        at: Spot::Nowhere,
        panels: &[],
        done: Done::Read,
    },
    Step {
        title: "Start a drawing",
        text: "Press `N` with the pointer over the picture.\n\nThis makes a layer with a drawing on it. The block on the timeline below shows on which frames you see it.",
        at: Spot::Panel(Panel::Picture),
        panels: &[Panel::Timeline],
        done: Done::When(|now| !now.nodes().is_empty()),
    },
    Step {
        title: "Look inside",
        text: "A drawing is a small group of nodes. Click the triangle beside the layer's name on the timeline to open it.\n\nThere is a `Brush` for lines and a `Fill` for colors. That's all, because every project needs something else. Let's add what is missing.",
        at: Spot::Panel(Panel::Timeline),
        panels: &[Panel::Timeline],
        done: Done::When(|now| now.layer().is_some_and(|l| now.open.timeline.is_open(l))),
    },
    Step {
        title: "Name your colors",
        text: "First, some colors. In the Color panel, choose `Named colors` and then `New color`. Type a name, press Enter, and pick the color on the wheel.\n\nMake three, with `+ Color` for the next ones: `Rough` for sketching, `Line` for outlines, and `Fill`.\n\nA Brush starts with the one called Line by itself.",
        at: Spot::Panel(Panel::Color),
        panels: &[Panel::Color],
        done: Done::When(|now| now.scene.colors.values().map(|m| m.colors.len()).sum::<usize>() >= COLORS),
    },
    Step {
        title: "Add a second Brush",
        text: "A rough sketch helps to find the lines. It needs a Brush of its own, so that both stay apart.\n\nRight-click the picture, and choose `Add to this drawing` and then `Brush`.",
        at: Spot::Panel(Panel::Picture),
        panels: &[Panel::Timeline],
        done: Done::When(|now| now.brushes(true).len() + now.brushes(false).len() > 1),
    },
    Step {
        title: "Make it a sketch",
        text: "The new Brush is selected, and Properties has its settings. Tick `Sketch`. It goes behind the lines.\n\nSketches only show while you work. Finished pictures and videos never have them.",
        at: Spot::Panel(Panel::Properties),
        panels: &[Panel::Properties, Panel::Timeline],
        done: Done::When(|now| !now.brushes(true).is_empty()),
    },
    Step {
        title: "Give it a color and a brush",
        text: "Click `Default color` and choose Rough from your named colors. Then click `Default brush` and pick one, such as `Sketch pencil` under Pencil.\n\nThe sketch starts with these from now on. You can still draw with anything else.",
        at: Spot::Panel(Panel::Properties),
        panels: &[Panel::Properties],
        done: Done::When(|now| now.brushes(true).iter().any(|n| has(n, "color").is_some_and(is_named) && has(n, "brush").is_some())),
    },
    Step {
        title: "Keep it for this project",
        text: "Right-click the picture and choose `Use for new drawings`.\n\nEvery new drawing in this project now starts like this one. Another project can have drawings of its own, with two sketches, pegs or an effect. Take a moment for this whenever you start one.",
        at: Spot::Panel(Panel::Picture),
        panels: &[],
        done: Done::When(|now| now.scene.presets.get(&Preset::drawing_id()).is_some_and(|p| p.nodes.values().any(Node::is_sketch))),
    },
    Step {
        title: "Sketch something",
        text: "Press `S` for the sketch, and draw something simple. How about a ball with a face?\n\nIt can be messy. `E` is the eraser, and pressing it again goes back to the brush.",
        at: Spot::Panel(Panel::Picture),
        panels: &[],
        done: Done::When(|now| now.art(&now.brushes(true)).iter().map(|a| a.strokes.len()).sum::<usize>() >= 2),
    },
    Step {
        title: "Draw the lines",
        text: "Press `B` for the Brush. Click the color in the bar at the top, and choose Line if it isn't there yet.\n\nNow draw clean lines over the sketch. Close the outline, so that it can be filled. Small gaps are fine.",
        at: Spot::Named("tool color"),
        panels: &[],
        done: Done::When(|now| now.art(&now.brushes(false)).iter().flat_map(|a| &a.strokes).any(|s| is_named(&s.color.write()))),
    },
    Step {
        title: "Fill it",
        text: "Press `G` for the fill tool. Choose the color Fill in the bar at the top, and click inside your outline.\n\nIf it says that the area is open, turn up `Gap`, or close it by hand with the Line tool, `L`.",
        at: Spot::Named("tool color"),
        panels: &[],
        done: Done::When(|now| now.art(&now.nodes()).iter().flat_map(|a| &a.fills).any(|f| is_named(&f.color.write()))),
    },
    Step {
        title: "Change your mind",
        text: "This is what the names are for. Click `Fill` in the Color panel, then the pencil above the list, and move the wheel.\n\nEverything that uses the color changes with it, on every drawing and in every scene.",
        at: Spot::Panel(Panel::Color),
        panels: &[Panel::Color],
        done: Done::When(|now| {
            let old = |id| now.before.colors.values().find_map(|m| m.colors.get(id));
            now.scene.colors.values().flat_map(|m| &m.colors).any(|(id, c)| old(id).is_some_and(|o| o.rgba != c.rgba))
        }),
    },
    Step {
        title: "One more layer",
        text: "Press `Ctrl+Shift+N` for a new layer, and then `N`. The new drawing has your sketch already, with its color and its brush.\n\nTry `S` and `B` on it, if you like.",
        at: Spot::Panel(Panel::Timeline),
        panels: &[Panel::Timeline],
        done: Done::When(|now| now.scene.layers.len() > now.before.layers.len() && !now.brushes(true).is_empty()),
    },
    Step {
        title: "That's it!",
        text: "`View > Sketches` hides every sketch, to see the picture as it will be.\n\nTo animate, go to another frame and press `N` for the next drawing. `O` shows the ones before and after it, and `Space` plays.\n\n`Ctrl+S` saves. Have fun!",
        at: Spot::Nowhere,
        panels: &[],
        done: Done::Read,
    },
];

/// Whether a color is one of the named ones.
fn is_named(color: &Value) -> bool {
    match Color::read(color.clone()) {
        Ok(Color::Named { .. }) => true,
        Ok(Color::Picked { picker, .. }) => picker == NAMED,
        _ => false,
    }
}

/// Goes through the lesson like a user would. If something that it relies on changes,
/// this says which step doesn't work any more.
#[cfg(test)]
pub(super) mod tests {
    use super::super::{LESSONS, Tutorial};
    use super::*;
    use crate::app::{NewRow, Open};
    use studio_compiler::pickers::named;
    use studio_model::commands as cmd;
    use studio_model::{Art, Fill, Id, NamedColor, Stroke, StrokePoint};

    fn param(open: &mut Open, name: &str, value: Value) {
        let node = open.target().unwrap().id;
        let change = cmd::set_param(open.editor.scene(), &node, name, value);
        assert!(open.apply(change));
    }

    #[test]
    fn every_step_is_done_by_what_it_asks_for_and_by_nothing_before() {
        let dir = std::env::temp_dir().join(format!("studio-lesson-{}", Id::new("t")));
        std::fs::create_dir(&dir).unwrap();
        let mut open = Open::fresh(&dir);
        let mut tutorial = Tutorial::new(&LESSONS[0]);
        let group = Id::parse("cm-ball").unwrap();
        let color = |name: &str| named(&group, &Id::parse(&format!("k-{}", name.to_lowercase())).unwrap());
        let draw = |open: &mut Open, change: &dyn Fn(&mut Art)| {
            let (layer, frame) = (open.selected.clone().unwrap(), open.frame());
            let node = open.target().unwrap().id;
            let scene = open.editor.scene();
            let own = scene.nodes[&node].own.clone();
            let cel = scene.cel_at(&layer, frame).unwrap().clone();
            let mut art = scene.cels[&cel].art.as_ref().unwrap().own(own.as_deref()).clone();
            change(&mut art);
            let change = cmd::draw(scene, &cel, own.as_deref(), "Draw", art);
            assert!(open.apply(change));
        };
        let line = |color: &Color| Stroke { id: Id::new("s"), color: color.clone(), points: vec![StrokePoint::default()], pencil: None, brush: vec![], extra: vec![] };
        for step in STEPS {
            assert_eq!(tutorial.title(), step.title);
            tutorial.update(&open);
            if let Done::When(_) = step.done {
                assert!(!tutorial.is_done(), "\"{}\" is done before anything was", step.title);
            }
            match step.title {
                "Start a drawing" => open.new_drawing(),
                "Look inside" => open.timeline.open_layer(&open.selected.clone().unwrap()),
                "Name your colors" => {
                    for name in ["Rough", "Line", "Fill"] {
                        let id = Id::parse(&format!("k-{}", name.to_lowercase())).unwrap();
                        let change = cmd::add_color(&open.editor.scene().colors, &group, &id, Some(name), [0.2, 0.4, 0.6, 1.0]);
                        assert!(open.apply(change));
                    }
                }
                "Add a second Brush" => assert!(open.add_part(&open.selected.clone().unwrap(), cmd::STROKE)),
                "Make it a sketch" => param(&mut open, cmd::SKETCH, Value::Bool(true)),
                "Give it a color and a brush" => {
                    param(&mut open, "color", color("Rough").write());
                    tutorial.update(&open);
                    assert!(!tutorial.is_done(), "it needs a brush, too");
                    param(&mut open, "brush", Value::Object(vec![("name".into(), Value::text("Sketch pencil"))]));
                }
                "Keep it for this project" => open.use_for_new(&open.selected.clone().unwrap()),
                "Sketch something" => {
                    assert!(open.tool_key('S'));
                    draw(&mut open, &|a| a.strokes.extend([line(&color("Rough")), line(&color("Rough"))]));
                }
                "Draw the lines" => {
                    assert!(open.tool_key('B'));
                    draw(&mut open, &|a| a.strokes.push(line(&color("Line"))));
                }
                "Fill it" => {
                    assert!(open.tool_key('G'));
                    draw(&mut open, &|a| a.fills.push(Fill { id: Id::new("f"), color: color("Fill"), contours: vec![], extra: vec![] }));
                }
                "Change your mind" => {
                    let id = Id::parse("k-fill").unwrap();
                    let new = NamedColor::new("Fill", [0.9, 0.1, 0.1, 1.0]);
                    let change = cmd::set_color(&open.editor.scene().colors, &id, new.rgba);
                    assert!(open.apply(change));
                }
                "One more layer" => {
                    open.new_row(NewRow::Layer, None);
                    tutorial.update(&open);
                    assert!(!tutorial.is_done());
                    open.new_drawing();
                }
                _ => assert!(matches!(step.done, Done::Read), "the test doesn't know \"{}\"", step.title),
            }
            tutorial.update(&open);
            assert!(tutorial.is_done(), "\"{}\" isn't done by what it asks for", step.title);
            tutorial.next();
        }
        assert!(open.editor.problems().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
