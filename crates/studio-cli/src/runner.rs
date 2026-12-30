//! The sample project: a girl with a long scarf, running past some hills.
//!
//! Her arms and legs are new drawings on every second frame. Everything else is
//! one drawing each, moved by transforms and bent by curves, so the project shows
//! both ways of animating.

use crate::Result;
use crate::demo::{act, add as put_in, new_folder, save};
use crate::ink::{Ink, Outline, P, add, along, band, c, oval, put, s, scale, shape, sub, turn};
use std::f32::consts::TAU;
use std::path::Path;
use studio_model::commands as cmd;
use studio_model::json::Value;
use studio_model::{Color, ColorModel, Ease, Editor, Id, Key, NamedColor, Node, Project, Scene};

const LENGTH: i32 = 48;
/// Two steps. The scene is on twos, so that is eight pictures.
const CYCLE: i32 = 16;
const LINE: f32 = 6.5;
/// How far the ground moves during the scene.
const RUN: f32 = 1440.0;

/// How much lower she is than on average on each of the eight pictures: lowest
/// when a leg takes her weight, highest in the air.
const BOUNCE: [f32; 8] = [0.0, 20.0, 0.0, -26.0, 0.0, 20.0, 0.0, -26.0];
/// The ankle on each picture, and how far the foot is turned. This starts where
/// the heel touches the ground, and the third picture pushes off.
const STEPS: [(P, f32); 8] = [
    ([1062.0, 862.0], -24.0),
    ([985.0, 876.0], 0.0),
    ([798.0, 850.0], 44.0),
    ([782.0, 782.0], 78.0),
    ([776.0, 722.0], 104.0),
    ([850.0, 728.0], 92.0),
    ([982.0, 782.0], 42.0),
    ([1072.0, 812.0], -8.0),
];

struct Palette {
    line: Color,
    skin: Color,
    skin_shade: Color,
    blush: Color,
    hair: Color,
    hair_shade: Color,
    hair_shine: Color,
    white: Color,
    iris: Color,
    mouth: Color,
    tongue: Color,
    hoodie: Color,
    hoodie_shade: Color,
    shorts: Color,
    shorts_shade: Color,
    scarf: Color,
    scarf_shade: Color,
    cream: Color,
    shoe: Color,
    shoe_shade: Color,
    sky: Color,
    sun: Color,
    cloud: Color,
    far_hills: Color,
    hills: Color,
    trees: Color,
    grass: Color,
    grass_shade: Color,
    path: Color,
    path_shade: Color,
}

fn palette(project: &mut Project) -> Palette {
    let model = Id::new("cm");
    let mut colors = ColorModel { name: "Runner".into(), colors: Default::default(), extra: vec![] };
    let mut color = |name: &str, hex: u32| {
        let part = |shift: u32| {
            let n = (hex >> shift & 255) as f32 / 255.0;
            if n <= 0.04045 { n / 12.92 } else { ((n + 0.055) / 1.055).powf(2.4) }
        };
        let id = Id::new("k");
        let named = NamedColor { name: name.into(), space: "linear-srgb".into(), rgba: [part(16), part(8), part(0), 1.0], extra: vec![] };
        colors.colors.insert(id.clone(), named);
        Color::Named { model: model.clone(), color: id }
    };
    let palette = Palette {
        line: color("Line", 0x2b1a2e),
        skin: color("Skin", 0xe9a878),
        skin_shade: color("Skin shade", 0xcf8260),
        blush: color("Blush", 0xee8472),
        hair: color("Hair", 0x6b3a78),
        hair_shade: color("Hair shade", 0x4d2860),
        hair_shine: color("Hair shine", 0x9a62a8),
        white: color("White", 0xffffff),
        iris: color("Eyes", 0x2f8f86),
        mouth: color("Mouth", 0x7a2338),
        tongue: color("Tongue", 0xf07c86),
        hoodie: color("Hoodie", 0xffc24a),
        hoodie_shade: color("Hoodie shade", 0xe89a35),
        shorts: color("Shorts", 0x3f5fa8),
        shorts_shade: color("Shorts shade", 0x2e4585),
        scarf: color("Scarf", 0xff7397),
        scarf_shade: color("Scarf shade", 0xd94f78),
        cream: color("Cream", 0xfff1f4),
        shoe: color("Shoes", 0xe8505b),
        shoe_shade: color("Shoes shade", 0xb93a50),
        sky: color("Sky", 0xc9ecec),
        sun: color("Sun", 0xfff3c4),
        cloud: color("Clouds", 0xf4fcfb),
        far_hills: color("Far hills", 0xa9dbd3),
        hills: color("Hills", 0x86c9b5),
        trees: color("Trees", 0x5fae9d),
        grass: color("Grass", 0x9ed27c),
        grass_shade: color("Grass shade", 0x74b267),
        path: color("Path", 0xf6dcae),
        path_shade: color("Path shade", 0xe3bd88),
    };
    project.color_models.insert(model, colors);
    palette
}

pub fn write(dir: &Path) -> Result<()> {
    new_folder(dir)?;
    let mut project = Project::new("Demo");
    let k = &palette(&mut project);
    let mut e = Editor::new(Scene::new("Run cycle", LENGTH));
    let e = &mut e;
    act(e, |s| cmd::set_rate(s, 0, 2))?;

    // New rows go in front, so everything is added from back to front.
    let place = put_in(e, |s| cmd::add_group(s, &Id::root(), "Background"))?;
    held(e, &place, "sky", k, |ink| sky(ink, k))?;
    let hills_row = held(e, &place, "hills", k, |ink| hills(ink, k))?;
    slide(e, &place, "hills move", &hills_row, RUN / 4.0)?;
    let ground_row = held(e, &place, "ground", k, |ink| ground(ink, k))?;
    slide(e, &place, "ground move", &ground_row, RUN)?;
    cycle(e, &Id::root(), "shadow", k, |ink, i| {
        let width = 175.0 - BOUNCE[i].min(0.0).abs() * 1.6;
        ink.paint(oval([935.0, 934.0], [width, 15.0], 0.0), &k.path_shade);
    })?;

    let runner = put_in(e, |s| cmd::add_group(s, &Id::root(), "Runner"))?;
    let parts = &runner;
    cycle(e, parts, "far arm", k, |ink, i| arm(ink, k, i, true))?;
    let tail = held(e, parts, "scarf tail", k, |ink| scarf_tail(ink, k))?;
    wave(e, parts, "scarf wave", &tail, &TAIL, 58.0, 0.0)?;
    cycle(e, parts, "far leg", k, |ink, i| leg(ink, k, (i + 4) % 8, true))?;
    cycle(e, parts, "near leg", k, |ink, i| leg(ink, k, i, false))?;
    held(e, parts, "torso", k, |ink| torso(ink, k))?;

    let head = put_in(e, |s| cmd::add_group(s, parts, "Head"))?;
    let pony = held(e, &head, "ponytail", k, |ink| ponytail(ink, k))?;
    wave(e, &head, "ponytail wave", &pony, &PONY, 40.0, 0.12)?;
    held(e, &head, "face", k, |ink| face(ink, k))?;
    eyes_layer(e, &head, k)?;
    held(e, &head, "hair", k, |ink| hair(ink, k))?;
    let tilt = transform(e, parts, "head tilt", &head, &[("pivotX", 985.0), ("pivotY", 500.0)])?;
    // The head follows the body a little later.
    loop_keys(e, &tilt, "rotation", &[(0, 1.5), (4, -2.5), (8, 1.5), (12, -2.5)])?;

    held(e, parts, "scarf", k, |ink| scarf(ink, k))?;
    cycle(e, parts, "near arm", k, |ink, i| arm(ink, k, i, false))?;
    let bounce = transform(e, &Id::root(), "bounce", &runner, &[])?;
    let keys: Vec<(i32, f32)> = BOUNCE.iter().enumerate().map(|(i, y)| (i as i32 * 2, *y)).collect();
    loop_keys(e, &bounce, "y", &keys)?;
    cycle(e, &Id::root(), "dust", k, |ink, i| dust(ink, k, i % 4))?;

    project.scenes.push(e.scene().info.id.clone());
    save(dir, &project, e)
}

// Layers

/// Puts a picture on the drawing that a layer shows on a frame.
fn art(e: &mut Editor, layer: &Id, frame: i32, k: &Palette, draw: impl FnOnce(&mut Ink)) -> Result<()> {
    let mut ink = Ink::default();
    draw(&mut ink);
    let (fills, strokes) = ink.finish(&k.line);
    let (_, block) = e.scene().active_block(layer, frame).map(|a| (a.block_id.clone(), a.block.clone())).ok_or("no block")?;
    let cel = block.cel_at(frame - block.start).ok_or("no drawing")?.1.clone();
    act(e, |s| {
        cmd::edit_art(s, &cel, "Draw", |art| {
            art.fills = fills;
            art.strokes = strokes;
        })
    })
}

/// A layer with one drawing for the whole scene.
fn held(e: &mut Editor, group: &Id, name: &str, k: &Palette, draw: impl FnOnce(&mut Ink)) -> Result<Id> {
    let layer = put_in(e, |s| cmd::add_layer(s, group, name))?;
    let block = put_in(e, |s| cmd::add_drawing(s, &layer, 0))?;
    act(e, |s| cmd::resize_block(s, &block, LENGTH))?;
    art(e, &layer, 0, k, draw)?;
    Ok(layer)
}

/// A layer with eight drawings that repeat.
fn cycle(e: &mut Editor, group: &Id, name: &str, k: &Palette, draw: impl Fn(&mut Ink, usize)) -> Result<Id> {
    let layer = put_in(e, |s| cmd::add_layer(s, group, name))?;
    let block = put_in(e, |s| cmd::add_drawing(s, &layer, 0))?;
    act(e, |s| cmd::resize_block(s, &block, CYCLE))?;
    for i in 0..8 {
        let frame = i as i32 * 2;
        if i > 0 {
            put_in(e, |s| cmd::new_cel(s, &layer, frame))?;
        }
        art(e, &layer, frame, k, |ink| draw(ink, i))?;
    }
    repeat(e, &block)?;
    Ok(layer)
}

fn repeat(e: &mut Editor, block: &Id) -> Result<()> {
    act(e, |s| cmd::set_looping(s, block, true))?;
    act(e, |s| cmd::resize_block(s, block, LENGTH))
}

/// Eyes that blink once.
fn eyes_layer(e: &mut Editor, group: &Id, k: &Palette) -> Result<()> {
    let layer = held(e, group, "eyes", k, |ink| eyes(ink, k))?;
    for (frame, open) in [(36, false), (40, true)] {
        put_in(e, |s| cmd::new_cel(s, &layer, frame))?;
        art(e, &layer, frame, k, |ink| if open { eyes(ink, k) } else { eyes_shut(ink, k) })?;
    }
    Ok(())
}

/// A layer with an effect on what another row shows. Returns the node.
fn effect(e: &mut Editor, group: &Id, name: &str, of: &Id, mut node: Node, length: i32) -> Result<Id> {
    node.name = Some(name.into());
    let layer = put_in(e, |s| cmd::add_layer(s, group, name))?;
    let block = put_in(e, |s| cmd::add_node(s, &layer, node, 0, length))?;
    e.apply(cmd::connect(e.scene(), of, &layer, "image"))?;
    if length < LENGTH {
        repeat(e, &block)?;
    }
    Ok(e.scene().blocks[&block].places.clone())
}

fn transform(e: &mut Editor, group: &Id, name: &str, of: &Id, settings: &[(&str, f32)]) -> Result<Id> {
    let mut node = Node::new("core.transform");
    node.params = settings.iter().map(|(name, n)| (name.to_string(), Value::float(*n))).collect();
    effect(e, group, name, of, node, CYCLE)
}

fn loop_keys(e: &mut Editor, node: &Id, setting: &str, keys: &[(i32, f32)]) -> Result<()> {
    let keys: Vec<_> = keys.iter().map(|(frame, n)| (node.clone(), setting.to_string(), Key::number(*frame, *n, Ease::Smooth))).collect();
    act(e, |s| cmd::paste_keys(s, &keys))
}

/// Moves something to the left at one speed during the whole scene.
fn slide(e: &mut Editor, group: &Id, name: &str, of: &Id, distance: f32) -> Result<()> {
    let node = effect(e, group, name, of, Node::new("core.transform"), LENGTH)?;
    let last = LENGTH - 1;
    let end = -distance * last as f32 / LENGTH as f32;
    let keys = [(0, 0.0), (last, end)].map(|(frame, x)| (node.clone(), "x".to_string(), Key::number(frame, x, Ease::Sharp)));
    act(e, |s| cmd::paste_keys(s, &keys))
}

/// Bends something along a line, in waves that go from the first point to the
/// last. The first point stays.
fn wave(e: &mut Editor, group: &Id, name: &str, of: &Id, line: &[P], size: f32, delay: f32) -> Result<()> {
    // Points with the way to their handles, as the node saves them.
    let knots = |line: &[P]| -> Vec<[f32; 4]> {
        let last = line.len() - 1;
        let knot = |i: usize| {
            let share = if i == 0 || i == last { 3.0 } else { 6.0 };
            let way = scale(sub(line[(i + 1).min(last)], line[i.saturating_sub(1)]), 1.0 / share);
            [line[i][0], line[i][1], way[0], way[1]]
        };
        (0..=last).map(knot).collect()
    };
    let rest = knots(line);
    let mut node = Node::new("core.curve");
    node.params.push(("curve".into(), Value::Array(rest.iter().flatten().map(|n| Value::float(*n)).collect())));
    let node = effect(e, group, name, of, node, CYCLE)?;
    let mut keys = vec![];
    for frame in (0..CYCLE).step_by(4) {
        let bend = |(i, p): (usize, &P)| {
            let far = i as f32 / (line.len() - 1) as f32;
            let turn = (frame as f32 / CYCLE as f32 - far * 0.85 - delay) * TAU;
            add(*p, [far * size * 0.35 * (1.0 + (2.0 * turn).cos()), size * far.powf(0.7) * turn.sin()])
        };
        let bent: Vec<P> = line.iter().enumerate().map(bend).collect();
        for (i, (to, from)) in knots(&bent).iter().zip(&rest).enumerate() {
            for (n, setting) in ["x", "y", "hx", "hy"].iter().enumerate() {
                keys.push((node.clone(), format!("{setting}{i}"), Key::number(frame, to[n] - from[n], Ease::Smooth)));
            }
        }
    }
    act(e, |s| cmd::paste_keys(s, &keys))
}

// The runner

/// The middle joint of a limb with two parts, bent toward `side`.
fn joint(from: P, to: P, [a, b]: [f32; 2], side: f32) -> P {
    let way = sub(to, from);
    let far = way[0].hypot(way[1]).clamp((a - b).abs() + 1.0, a + b - 1.0);
    let angle = ((a * a + far * far - b * b) / (2.0 * a * far)).clamp(-1.0, 1.0).acos();
    add(from, scale(turn(scale(way, 1.0 / way[0].hypot(way[1])), angle.to_degrees() * side), a))
}

/// A line through a limb that is round at the joint.
fn limb(from: P, joint: P, to: P) -> [P; 5] {
    let middle = |a: P, b: P| scale(add(a, b), 0.5);
    let (a, b) = (middle(from, joint), middle(joint, to));
    [from, a, add(scale(joint, 0.86), scale(middle(a, b), 0.14)), b, to]
}

fn leg(ink: &mut Ink, k: &Palette, i: usize, far: bool) {
    let (ankle, angle) = STEPS[i];
    // The whole runner bounces, so a foot on the ground has to go the other way.
    let ankle = sub(ankle, [0.0, BOUNCE[i]]);
    let hip = if far { [952.0, 708.0] } else { [932.0, 712.0] };
    let line = limb(hip, joint(hip, ankle, [112.0, 112.0], -1.0), ankle);
    let bare = |t: f32| 62.0 - 24.0 * t;
    let (skin, shorts) = if far { (&k.skin_shade, &k.shorts_shade) } else { (&k.skin, &k.shorts) };

    ink.draw(band(&line, &bare, [0.3, 1.0], [-1.0, 1.0]), skin, LINE);
    if !far {
        ink.paint(band(&line, &bare, [0.3, 1.0], [0.25, 0.93]), &k.skin_shade);
    }
    let sock = |t: f32| 48.0 - 4.0 * t;
    ink.draw(band(&line, &sock, [0.8, 1.02], [-1.0, 1.0]), &k.cream, LINE);
    ink.paint(band(&line, &sock, [0.84, 0.89], [-0.9, 0.9]), &k.scarf);
    shoe(ink, k, ankle, angle, far);
    let wide = |t: f32| 92.0 - 8.0 * t;
    ink.draw(band(&line, &wide, [-0.02, 0.46], [-1.0, 1.0]), shorts, LINE);
    if !far {
        ink.paint(band(&line, &wide, [0.0, 0.445], [0.3, 0.93]), &k.shorts_shade);
    }
    ink.paint(band(&line, &wide, [0.38, 0.41], [-0.92, 0.92]), &k.cream);
}

fn shoe(ink: &mut Ink, k: &Palette, ankle: P, angle: f32, far: bool) {
    let set = |dots: &[crate::ink::Dot]| put(&shape(dots), 1.18, angle, ankle);
    let color = if far { &k.shoe_shade } else { &k.shoe };
    ink.draw(set(&[c(-27.0, -14.0), s(-37.0, 12.0), c(-35.0, 36.0), c(76.0, 36.0), s(76.0, 14.0), s(54.0, 0.0), s(32.0, -8.0), c(20.0, -20.0)]), color, LINE);
    if !far {
        ink.paint(set(&[s(-33.0, 14.0), c(-32.0, 33.0), c(30.0, 33.0), s(0.0, 26.0), s(-20.0, 10.0), c(-26.0, -6.0)]), &k.shoe_shade);
    }
    // The toe cap, the sole and a stripe.
    ink.paint(set(&[c(50.0, 33.0), s(52.0, 16.0), c(62.0, 7.0), s(73.0, 16.0), c(73.0, 33.0)]), &k.cream);
    ink.paint(set(&[c(-8.0, 30.0), c(8.0, -4.0), c(18.0, -2.0), c(4.0, 30.0)]), &k.cream);
    ink.draw(set(&[s(-40.0, 38.0), c(-36.0, 27.0), s(20.0, 30.0), c(78.0, 26.0), s(82.0, 36.0), s(72.0, 46.0), s(18.0, 47.0), s(-34.0, 47.0)]), &k.cream, LINE);
    for x in [24.0, 34.0, 44.0] {
        let lace = [[x, -8.0 + (x - 24.0) * 0.35], [x + 4.0, 2.0 + (x - 24.0) * 0.3], [x + 3.0, 10.0 + (x - 24.0) * 0.2]];
        ink.mark(&lace.map(|p| add(ankle, turn(scale(p, 1.18), angle))), 5.0, if far { &k.line } else { &k.cream });
    }
}

fn arm(ink: &mut Ink, k: &Palette, i: usize, far: bool) {
    // Arms go against the leg on the same side. The hand is a little behind.
    let phase = i as f32 / 8.0 * TAU + if far { std::f32::consts::PI } else { 0.0 };
    let upper = -8.0 - 54.0 * phase.cos();
    let bend = 96.0 - 16.0 * (phase - 0.6).cos();
    let way = |angle: f32| [angle.to_radians().sin(), angle.to_radians().cos()];
    let shoulder = if far { [996.0, 568.0] } else { [938.0, 574.0] };
    let elbow = add(shoulder, scale(way(upper), 92.0));
    let wrist = add(elbow, scale(way(upper + bend), 80.0));
    let line = limb(shoulder, elbow, wrist);
    let sleeve = if far { &k.hoodie_shade } else { &k.hoodie };

    // A fist, with the thumb across it.
    let hand = |dots: &[crate::ink::Dot]| put(&shape(dots), 1.12, 90.0 - upper - bend, wrist);
    let skin = if far { &k.skin_shade } else { &k.skin };
    ink.draw(hand(&[c(0.0, -18.0), s(20.0, -27.0), s(44.0, -20.0), s(54.0, 0.0), s(46.0, 22.0), s(22.0, 27.0), c(0.0, 18.0)]), skin, LINE);
    if !far {
        ink.paint(hand(&[c(2.0, 15.0), s(22.0, 12.0), c(49.0, 11.0), s(43.0, 20.0), s(22.0, 24.0)]), &k.skin_shade);
    }
    let thumb = [[8.0, -8.0], [22.0, -4.0], [35.0, -7.0], [38.0, -15.0], [32.0, -21.0]];
    ink.mark(&thumb.map(|p| add(wrist, turn(scale(p, 1.12), 90.0 - upper - bend))), 6.0, &k.line);
    for y in [3.0, 13.0] {
        let finger = [[33.0, y + 1.0], [42.0, y + 2.0], [51.0, y - 1.0]];
        ink.mark(&finger.map(|p| add(wrist, turn(scale(p, 1.12), 90.0 - upper - bend))), 4.5, &k.line);
    }
    let cuff = |_: f32| 58.0;
    ink.draw(band(&line, &cuff, [0.88, 1.04], [-1.0, 1.0]), &k.hoodie_shade, LINE);
    // The shoulder is round, and the torso shows no line there.
    let wide = |t: f32| (74.0 - 6.0 * t) * (1.0 - (0.12 - t).max(0.0) * 3.0);
    ink.draw(band(&line, &wide, [0.0, 0.91], [-1.0, 1.0]), sleeve, LINE);
    if !far {
        ink.paint(band(&line, &wide, [0.08, 0.895], [0.3, 0.92]), &k.hoodie_shade);
        let (at, along) = along(&line, 0.5);
        let side = [along[1], -along[0]];
        for n in [-9.0, 7.0] {
            let from = add(at, add(scale(along, n), scale(side, 30.0)));
            ink.mark(&[from, add(from, add(scale(side, -14.0), scale(along, n * 0.3))), add(from, add(scale(side, -26.0), scale(along, n * 0.9)))], 5.0, &k.line);
        }
    }
}

fn torso(ink: &mut Ink, k: &Palette) {
    // The hood hangs on her back.
    ink.draw(shape(&[c(950.0, 505.0), s(898.0, 520.0), s(868.0, 556.0), s(880.0, 592.0), s(930.0, 596.0), c(972.0, 566.0)]), &k.hoodie_shade, LINE);
    ink.draw(
        shape(&[c(938.0, 512.0), s(896.0, 566.0), s(872.0, 640.0), c(862.0, 712.0), s(930.0, 734.0), c(1006.0, 722.0), s(1034.0, 656.0), s(1030.0, 580.0), c(1000.0, 512.0)]),
        &k.hoodie,
        LINE,
    );
    ink.paint(shape(&[c(934.0, 524.0), s(900.0, 566.0), s(876.0, 640.0), c(866.0, 710.0), s(894.0, 722.0), c(926.0, 728.0), s(914.0, 660.0), s(922.0, 590.0), c(950.0, 530.0)]), &k.hoodie_shade);
    // The band at the bottom.
    ink.draw(shape(&[c(859.0, 706.0), s(930.0, 728.0), c(1010.0, 715.0), s(1009.0, 732.0), c(1000.0, 750.0), s(930.0, 760.0), c(860.0, 740.0), s(856.0, 722.0)]), &k.hoodie_shade, LINE);
    for (x, y) in [(884.0, 719.0), (906.0, 725.0), (930.0, 728.0), (954.0, 728.0), (978.0, 724.0)] {
        ink.mark(&[[x, y + 5.0], [x - 1.0, y + 14.0], [x - 2.0, y + 23.0]], 4.0, &k.line);
    }
    // The pocket, and strings at the neck.
    ink.mark(&[[946.0, 704.0], [958.0, 668.0], [984.0, 646.0], [1026.0, 644.0]], 6.0, &k.line);
    for (x, long) in [(990.0, 58.0), (1012.0, 46.0)] {
        ink.mark(&[[x, 548.0], [x + 6.0, 548.0 + long * 0.5], [x + 1.0, 548.0 + long]], 7.0, &k.cream);
        ink.paint(oval([x + 1.0, 550.0 + long], [5.0, 8.0], 0.0), &k.cream);
    }
}

fn face(ink: &mut Ink, k: &Palette) {
    ink.draw(shape(&[c(940.0, 470.0), s(945.0, 505.0), c(938.0, 535.0), c(1010.0, 535.0), c(1010.0, 480.0)]), &k.skin_shade, LINE);
    ink.draw(
        shape(&[s(1010.0, 238.0), s(1110.0, 280.0), s(1146.0, 360.0), s(1141.0, 432.0), s(1108.0, 486.0), s(1062.0, 508.0), s(990.0, 498.0), s(916.0, 444.0), s(884.0, 360.0), s(918.0, 276.0)]),
        &k.skin,
        LINE,
    );
    // Shade under the hair and along the jaw.
    ink.paint(shape(&[c(906.0, 420.0), s(948.0, 472.0), s(996.0, 495.0), c(1060.0, 504.0), s(1000.0, 480.0), s(958.0, 446.0), c(940.0, 400.0)]), &k.skin_shade);
    ink.paint(shape(&[c(920.0, 330.0), s(1020.0, 300.0), c(1138.0, 336.0), c(1142.0, 356.0), s(1080.0, 372.0), s(1000.0, 384.0), c(930.0, 400.0)]), &k.skin_shade);
    ink.paint(oval([1014.0, 452.0], [27.0, 14.0], -4.0), &k.blush);
    ink.paint(oval([1127.0, 442.0], [12.0, 12.0], 0.0), &k.blush);
    for at in [[1004.0, 446.0], [1016.0, 453.0], [1026.0, 445.0]] {
        ink.paint(oval(at, [2.6, 2.6], 0.0), &k.skin_shade);
    }
    // An ear, with a line inside.
    ink.draw(oval([928.0, 416.0], [24.0, 31.0], -14.0), &k.skin, LINE);
    ink.mark(&[[938.0, 402.0], [924.0, 402.0], [920.0, 416.0], [930.0, 428.0]], 4.5, &k.line);
    ink.mark(&[[1090.0, 424.0], [1101.0, 432.0], [1092.0, 439.0]], 5.5, &k.line);
    // A big open smile, with teeth and a tongue.
    let mouth = [c(1040.0, 452.0), s(1078.0, 460.0), c(1118.0, 446.0), s(1112.0, 474.0), s(1086.0, 492.0), s(1056.0, 481.0)];
    ink.draw(shape(&mouth), &k.mouth, LINE * 0.8);
    ink.paint(shape(&[c(1045.0, 455.0), s(1078.0, 462.0), c(1114.0, 450.0), c(1111.0, 461.0), s(1080.0, 471.0), c(1050.0, 466.0)]), &k.white);
    ink.paint(shape(&[c(1061.0, 481.0), s(1080.0, 475.0), c(1101.0, 481.0), s(1085.0, 489.0)]), &k.tongue);
    ink.mark(&[[1034.0, 448.0], [1039.0, 454.0], [1040.0, 460.0]], 5.0, &k.line);
}

/// The middle and the size of both eyes.
const EYES: [(P, P); 2] = [([1040.0, 398.0], [24.0, 35.0]), ([1111.0, 394.0], [17.0, 32.0])];

fn eyes(ink: &mut Ink, k: &Palette) {
    for ([x, y], [w, h]) in EYES {
        ink.paint(oval([x, y], [w, h], 0.0), &k.white);
        let look = x + w * 0.2;
        ink.paint(oval([look, y + 3.0], [w * 0.72, h * 0.78], 0.0), &k.iris);
        ink.paint(oval([look + 1.0, y + 1.0], [w * 0.46, h * 0.54], 0.0), &k.line);
        ink.paint(oval([look - w * 0.26, y - h * 0.3], [w * 0.27, h * 0.22], 0.0), &k.white);
        ink.paint(oval([look + w * 0.3, y + h * 0.4], [w * 0.13, h * 0.1], 0.0), &k.white);
        // Heavy lashes above, and a light line below.
        ink.mark(&[[x - w - 6.0, y - h * 0.35], [x - w * 0.7, y - h * 0.86], [x, y - h - 2.0], [x + w * 0.75, y - h * 0.8], [x + w + 2.0, y - h * 0.3]], 12.0, &k.line);
        ink.mark(&[[x - w * 0.6, y + h * 0.88], [x, y + h + 1.0], [x + w * 0.6, y + h * 0.88]], 5.0, &k.line);
    }
    ink.mark(&[[1018.0, 371.0], [1010.0, 366.0], [1004.0, 358.0]], 6.0, &k.line);
}

fn eyes_shut(ink: &mut Ink, k: &Palette) {
    for ([x, y], [w, h]) in EYES {
        ink.mark(&[[x - w - 4.0, y + 2.0], [x - w * 0.5, y + h * 0.45], [x + w * 0.4, y + h * 0.45], [x + w + 2.0, y]], 11.0, &k.line);
    }
}

fn hair(ink: &mut Ink, k: &Palette) {
    ink.draw(
        shape(&[
            c(934.0, 478.0), s(892.0, 420.0), s(868.0, 340.0), s(888.0, 254.0), s(956.0, 200.0), s(1046.0, 190.0), s(1126.0, 226.0), c(1170.0, 300.0),
            s(1160.0, 330.0), c(1150.0, 372.0), s(1138.0, 336.0), c(1112.0, 308.0), s(1100.0, 340.0), c(1072.0, 372.0), s(1068.0, 338.0), c(1050.0, 312.0),
            s(1030.0, 350.0), c(990.0, 384.0), s(988.0, 356.0), c(976.0, 334.0), s(958.0, 370.0), s(946.0, 410.0),
        ]),
        &k.hair,
        LINE,
    );
    ink.paint(shape(&[c(931.0, 468.0), s(897.0, 418.0), s(873.0, 342.0), c(890.0, 262.0), s(896.0, 330.0), s(922.0, 366.0), c(962.0, 346.0), s(948.0, 384.0), s(940.0, 420.0)]), &k.hair_shade);
    // Shine, broken up by the strands.
    ink.paint(shape(&[c(934.0, 262.0), s(976.0, 228.0), c(1022.0, 218.0), c(1018.0, 238.0), s(980.0, 248.0), c(944.0, 276.0)]), &k.hair_shine);
    ink.paint(shape(&[c(1034.0, 217.0), s(1066.0, 220.0), c(1094.0, 232.0), c(1088.0, 248.0), s(1060.0, 238.0), c(1032.0, 236.0)]), &k.hair_shine);
    ink.mark(&[[1040.0, 196.0], [1012.0, 236.0], [992.0, 290.0], [978.0, 332.0]], 6.0, &k.line);
    ink.mark(&[[1056.0, 200.0], [1062.0, 240.0], [1056.0, 280.0], [1050.0, 310.0]], 6.0, &k.line);
    ink.mark(&[[1078.0, 204.0], [1102.0, 240.0], [1112.0, 280.0], [1113.0, 306.0]], 6.0, &k.line);
    ink.mark(&[[906.0, 300.0], [912.0, 346.0], [928.0, 380.0]], 5.0, &k.line);
    // Brows show through the hair, as they often do in cartoons.
    ink.mark(&[[1008.0, 344.0], [1032.0, 330.0], [1060.0, 338.0]], 9.0, &k.line);
    ink.mark(&[[1096.0, 336.0], [1114.0, 327.0], [1132.0, 336.0]], 8.0, &k.line);
    // A loose lock on top.
    ink.draw(shape(&[c(1008.0, 200.0), s(980.0, 172.0), s(940.0, 164.0), c(908.0, 180.0), s(944.0, 184.0), s(966.0, 198.0), c(980.0, 214.0)]), &k.hair, LINE);
    // A hair clip: a piece of taffy in its wrapper.
    let clip = |dots: &[crate::ink::Dot]| put(&shape(dots), 1.0, -38.0, [946.0, 308.0]);
    ink.draw(clip(&[c(-16.0, 0.0), c(-40.0, -15.0), s(-35.0, 0.0), c(-40.0, 15.0)]), &k.cream, LINE * 0.8);
    ink.draw(clip(&[c(16.0, 0.0), c(40.0, 15.0), s(35.0, 0.0), c(40.0, -15.0)]), &k.cream, LINE * 0.8);
    ink.draw(put(&oval([0.0; 2], [22.0, 15.0], 0.0), 1.0, -38.0, [946.0, 308.0]), &k.scarf, LINE * 0.8);
    ink.paint(clip(&[c(-7.0, 11.0), c(1.0, -12.0), c(8.0, -11.0), c(0.0, 12.0)]), &k.cream);
}

const PONY: [P; 4] = [[884.0, 304.0], [790.0, 306.0], [690.0, 322.0], [592.0, 356.0]];

fn ponytail(ink: &mut Ink, k: &Palette) {
    ink.draw(
        shape(&[
            c(896.0, 280.0), s(830.0, 248.0), s(744.0, 252.0), s(666.0, 290.0), c(588.0, 356.0), s(640.0, 352.0), c(672.0, 346.0), s(652.0, 372.0), c(622.0, 398.0),
            s(690.0, 392.0), s(770.0, 378.0), s(840.0, 352.0), c(896.0, 326.0),
        ]),
        &k.hair,
        LINE,
    );
    ink.paint(shape(&[c(886.0, 318.0), s(800.0, 330.0), s(730.0, 340.0), c(674.0, 350.0), s(660.0, 370.0), c(640.0, 391.0), s(700.0, 385.0), s(774.0, 371.0), c(884.0, 328.0)]), &k.hair_shade);
    ink.paint(shape(&[c(850.0, 268.0), s(790.0, 264.0), c(730.0, 280.0), s(784.0, 282.0), c(846.0, 284.0)]), &k.hair_shine);
    ink.mark(&[[880.0, 300.0], [800.0, 300.0], [730.0, 314.0], [676.0, 344.0]], 6.0, &k.line);
    ink.mark(&[[870.0, 316.0], [810.0, 326.0], [760.0, 342.0]], 5.0, &k.line);
    ink.draw(shape(&[c(838.0, 258.0), s(852.0, 252.0), c(866.0, 254.0), s(872.0, 300.0), c(868.0, 350.0), s(854.0, 354.0), c(840.0, 348.0), s(834.0, 302.0)]), &k.scarf, LINE);
}

/// Around the neck, in front of the head.
fn scarf(ink: &mut Ink, k: &Palette) {
    let line = [[902.0, 512.0], [936.0, 536.0], [986.0, 545.0], [1032.0, 526.0]];
    let wide = |t: f32| 48.0 + 14.0 * (t * std::f32::consts::PI).sin();
    ink.draw(band(&line, &wide, [0.0, 1.0], [-1.0, 1.0]), &k.scarf, LINE);
    for t in [0.14, 0.44, 0.74] {
        ink.paint(band(&line, &wide, [t, t + 0.13], [-0.9, 0.9]), &k.cream);
    }
    ink.paint(band(&line, &wide, [0.03, 0.97], [0.55, 0.9]), &k.scarf_shade);
    // The knot.
    ink.draw(shape(&[s(884.0, 496.0), s(908.0, 488.0), s(926.0, 506.0), s(922.0, 534.0), s(900.0, 546.0), s(878.0, 526.0)]), &k.scarf, LINE);
    ink.mark(&[[890.0, 508.0], [902.0, 516.0], [906.0, 530.0]], 5.0, &k.line);
}

const TAIL: [P; 5] = [[904.0, 520.0], [800.0, 520.0], [696.0, 520.0], [592.0, 520.0], [488.0, 520.0]];

/// Drawn straight. A curve makes it fly.
fn scarf_tail(ink: &mut Ink, k: &Palette) {
    let wide = |t: f32| 46.0 + 26.0 * t;
    let edge = |t: f32, side: f32| [904.0 - 416.0 * t, 520.0 + side * wide(t) / 2.0];
    for (i, side) in [-0.72, -0.24, 0.24, 0.72].into_iter().enumerate() {
        let [x, y] = edge(1.0, side);
        ink.draw(shape(&[c(x + 6.0, y - 7.0), s(x - 14.0, y - 8.0), s(x - 26.0 - 5.0 * (i % 2) as f32, y), s(x - 14.0, y + 8.0), c(x + 6.0, y + 7.0)]), &k.cream, LINE * 0.8);
    }
    let point = |t: f32, side: f32| edge(t, side);
    let strip = |[from, to]: [f32; 2], [top, bottom]: [f32; 2]| -> Outline {
        // Many points, so that it bends well.
        let t = |i: usize| from + (to - from) * i as f32 / 6.0;
        let dot = |i: usize, side: f32| crate::ink::Dot(point(t(i), side), i == 0 || i == 6);
        shape(&(0..=6).map(|i| dot(i, top)).chain((0..=6).rev().map(|i| dot(i, bottom))).collect::<Vec<_>>())
    };
    ink.draw(strip([0.0, 1.0], [-1.0, 1.0]), &k.scarf, LINE);
    ink.paint(strip([0.0, 0.99], [0.4, 0.93]), &k.scarf_shade);
    for t in [0.14, 0.34, 0.54, 0.74, 0.9] {
        ink.paint(strip([t, t + if t > 0.8 { 0.05 } else { 0.08 }], [-0.92, 0.92]), &k.cream);
    }
}

// Around her

/// Puffs from the foot that pushed off, which stay behind on the ground.
fn dust(ink: &mut Ink, k: &Palette, i: usize) {
    // The push is on picture 2 of each step, so 0 and 1 are the end of the last.
    let age = [2.0, 3.0, 0.0, 1.0][i];
    let x = 770.0 - age * RUN / LENGTH as f32 * 2.0 * 0.9;
    let size = [16.0, 23.0, 19.0, 9.0][age as usize];
    for (dx, dy, n) in [(0.0, 0.0, 1.0), (-30.0, -8.0, 0.75), (-54.0, 2.0, 0.5)] {
        ink.paint(oval([x + dx * (1.0 + age * 0.3), 926.0 + dy * (1.0 + age) - size * n * 0.6], [size * n * 1.2, size * n], 0.0), &k.cream);
    }
}

fn sky(ink: &mut Ink, k: &Palette) {
    ink.paint(shape(&[c(-20.0, -20.0), c(1940.0, -20.0), c(1940.0, 1100.0), c(-20.0, 1100.0)]), &k.sky);
    ink.paint(oval([1540.0, 250.0], [118.0, 118.0], 0.0), &k.sun);
    for (x, y, size) in [(330.0, 210.0, 1.15), (1330.0, 150.0, 0.7), (1650.0, 330.0, 1.0)] {
        let cloud = [c(-150.0, 30.0), s(-140.0, -6.0), s(-96.0, -14.0), c(-74.0, -10.0), s(-52.0, -56.0), s(0.0, -64.0), c(36.0, -34.0), s(76.0, -44.0), c(104.0, -8.0), s(146.0, -4.0), c(154.0, 30.0)];
        ink.paint(put(&shape(&cloud), size, 0.0, [x, y]), &k.cloud);
    }
}

/// These repeat after a quarter of the run, so the scene can loop.
fn hills(ink: &mut Ink, k: &Palette) {
    let step = RUN / 4.0;
    let copies = |offset: f32| (0..8).map(move |i| i as f32 * step - offset);
    let row = |top: f32, height: f32, shift: f32| {
        let mut dots = vec![c(-300.0, 900.0)];
        for x in copies(300.0) {
            dots.extend([s(x + shift, top), s(x + shift + step / 2.0, top + height)]);
        }
        dots.push(c(2600.0, 900.0));
        shape(&dots)
    };
    ink.paint(row(560.0, 110.0, 150.0), &k.far_hills);
    ink.paint(row(690.0, 80.0, 0.0), &k.hills);
    for x in copies(200.0) {
        for (dx, y, size) in [(0.0, 748.0, 1.0), (52.0, 760.0, 0.72), (214.0, 776.0, 0.85)] {
            let tree = [c(-5.0, 40.0), c(-5.0, 4.0), s(-34.0, -8.0), s(-30.0, -50.0), s(0.0, -84.0), s(30.0, -50.0), s(34.0, -8.0), c(5.0, 4.0), c(5.0, 40.0)];
            ink.paint(put(&shape(&tree), size, 0.0, [x + dx, y]), &k.trees);
        }
    }
}

/// This repeats once over the whole run.
fn ground(ink: &mut Ink, k: &Palette) {
    let strip = |top: f32, bottom: f32| shape(&[c(-40.0, top), c(3500.0, top), c(3500.0, bottom), c(-40.0, bottom)]);
    ink.paint(strip(800.0, 1100.0), &k.grass);
    ink.paint(strip(886.0, 996.0), &k.path_shade);
    ink.paint(strip(886.0, 984.0), &k.path);
    for start in [0.0, RUN, 2.0 * RUN] {
        for (x, y, size) in [(60.0, 838.0, 0.9), (330.0, 862.0, 1.1), (560.0, 832.0, 0.8), (900.0, 858.0, 1.0), (1210.0, 840.0, 0.9), (200.0, 1040.0, 1.7), (720.0, 1056.0, 1.9), (1130.0, 1034.0, 1.6)] {
            let tuft = [c(-24.0, 10.0), c(-22.0, -12.0), c(-9.0, 0.0), c(-2.0, -24.0), c(8.0, 0.0), c(22.0, -14.0), c(24.0, 10.0)];
            ink.paint(put(&shape(&tuft), size, 0.0, [start + x, y]), &k.grass_shade);
        }
        for (x, y) in [(150.0, 848.0), (450.0, 1030.0), (690.0, 850.0), (980.0, 1050.0), (1330.0, 1046.0), (1080.0, 846.0)] {
            let size = if y > 1000.0 { 1.7 } else { 1.0 };
            for i in 0..5 {
                let petal = turn([0.0, -8.0 * size], i as f32 * 72.0);
                ink.paint(oval(add([start + x, y], petal), [5.5 * size, 5.5 * size], 0.0), &k.cream);
            }
            ink.paint(oval([start + x, y], [4.5 * size, 4.5 * size], 0.0), &k.hoodie);
        }
        for (x, y, w) in [(120.0, 908.0, 26.0), (420.0, 962.0, 40.0), (610.0, 914.0, 18.0), (840.0, 968.0, 30.0), (1090.0, 906.0, 24.0), (1290.0, 958.0, 36.0)] {
            ink.paint(oval([start + x, y], [w, 5.0], 0.0), &k.path_shade);
        }
    }
}
