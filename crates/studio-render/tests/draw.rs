//! These need a graphics driver. A software one such as Mesa's is enough.

use std::collections::BTreeMap;
use studio_compiler::*;
use studio_model::commands as cmd;
use studio_model::json::Value;
use studio_model::*;
use studio_render::{Image, Renderer, View};

fn add(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<(Transaction, Id), cmd::Refused>) -> Id {
    let (t, id) = f(e.scene()).unwrap();
    e.apply(t).unwrap();
    id
}
fn act(e: &mut Editor, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
    let t = f(e.scene()).unwrap();
    e.apply(t).unwrap();
}
fn modifier(e: &mut Editor, input: Option<&Id>, kind: &str, params: &[(&str, i64)]) -> Id {
    let layer = add(e, |s| cmd::add_layer(s, &Id::root(), "modifier"));
    let mut node = Node::new(kind);
    node.params = params.iter().map(|(name, n)| (name.to_string(), Value::int(*n))).collect();
    add(e, |s| cmd::add_node(s, &layer, node, 0, 1));
    if let Some(input) = input {
        let t = cmd::connect(e.scene(), input, &layer, "image");
        e.apply(t).unwrap();
    }
    layer
}
/// Like `modifier`, for numbers, and lists of them.
fn modifier_with(e: &mut Editor, input: Option<&Id>, kind: &str, params: &[(&str, Vec<f32>)]) -> Id {
    let layer = modifier(e, input, kind, &[]);
    let node = e.scene().blocks[&e.scene().layers[&layer].blocks[0]].places.clone();
    for (name, list) in params {
        let value = if let [one] = list[..] { Value::float(one) } else { Value::Array(list.iter().map(|n| Value::float(*n)).collect()) };
        act(e, |s| cmd::set_param(s, &node, name, value));
    }
    layer
}
fn color(rgba: [f32; 4]) -> Color {
    Color::Fixed { space: "linear-srgb".into(), rgba }
}
fn square(e: &mut Editor, [x, y]: [f32; 2], size: f32, rgba: [f32; 4]) -> Id {
    let layer = add(e, |s| cmd::add_layer(s, &Id::root(), "square"));
    add(e, |s| cmd::add_drawing(s, &layer, 0));
    let corners = [[x, y], [x + size, y], [x + size, y + size], [x, y + size]];
    let contour = corners.map(|position| PathPoint { position, ..Default::default() }).to_vec();
    let fill = Fill { id: Id::new("f"), color: color(rgba), contours: vec![contour], extra: vec![] };
    act(e, |s| cmd::add_fill(s, &layer, 0, fill));
    layer
}
fn editor() -> Editor {
    Editor::new(Scene::new("Test", 1))
}
fn compile(e: &Editor, registry: Registry) -> (Compiler, Frame) {
    let mut compiler = Compiler::new(registry);
    let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
    assert_eq!(frame.problems, []);
    (compiler, frame)
}
fn at(image: &Image, x: u32, y: u32) -> [f32; 4] {
    image.pixels[(y * image.size[0] + x) as usize]
}

/// Repeatable random numbers.
struct Random(u64);
impl Random {
    fn next(&mut self, low: f32, high: f32) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        low + (high - low) * ((self.0 >> 40) as f32 / (1u64 << 24) as f32)
    }
    fn point(&mut self, low: f32, high: f32) -> [f32; 2] {
        [self.next(low, high), self.next(low, high)]
    }
    fn path(&mut self) -> PathPoint {
        PathPoint { position: self.point(-30.0, 230.0), handle_in: self.point(-60.0, 60.0), handle_out: self.point(-60.0, 60.0) }
    }
}

#[test]
fn layers_blend_front_to_back_in_linear_light() {
    let mut e = editor();
    square(&mut e, [0.0, 0.0], 40.0, [0.0, 4.0, 0.0, 1.0]);
    square(&mut e, [20.0, 20.0], 40.0, [1.0, 0.0, 0.0, 0.5]);
    let (compiler, frame) = compile(&e, Registry::builtin());
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [70, 60] };
    let mut renderer = Renderer::new().unwrap();
    let image = renderer.render(&compiler, &frame, &view, 5).unwrap();
    assert_eq!(at(&image, 5, 5), [0.0, 4.0, 0.0, 1.0]);
    assert_eq!(at(&image, 30, 30), [0.5, 2.0, 0.0, 1.0]);
    assert_eq!(at(&image, 50, 50), [0.5, 0.0, 0.0, 0.5]);
    assert_eq!(at(&image, 65, 5), [0.0; 4]);
    // The same scene, moved and enlarged.
    let view = View { origin: [15.0, 15.0], pixel_size: 0.5, size: [20, 20] };
    let image = renderer.render(&compiler, &frame, &view, 5).unwrap();
    assert_eq!((at(&image, 9, 9), at(&image, 10, 10)), ([0.0, 4.0, 0.0, 1.0], [0.5, 2.0, 0.0, 1.0]));
}

#[test]
fn an_empty_scene_draws_nothing_and_impossible_sizes_are_refused() {
    let (compiler, frame) = compile(&editor(), Registry::builtin());
    let mut renderer = Renderer::new().unwrap();
    let mut view = View { origin: [0.0; 2], pixel_size: 1.0, size: [9, 9] };
    assert_eq!(renderer.render(&compiler, &frame, &view, 1).unwrap().pixels, [[0.0; 4]; 81]);
    for size in [[0, 9], [u32::MAX, u32::MAX]] {
        view.size = size;
        assert!(renderer.render(&compiler, &frame, &view, 1).is_err());
    }
}

/// Tiles only skip layers that can't be seen, so they must never change a pixel.
#[test]
fn tiles_and_passes_do_not_change_the_image() {
    let mut renderer = Renderer::new().unwrap();
    let mut visible = 0;
    for seed in (0..30).chain([106]) {
        let (mut e, mut r) = (editor(), Random(seed));
        for _ in 0..8 {
            let mut layer = add(&mut e, |s| cmd::add_layer(s, &Id::root(), "layer"));
            add(&mut e, |s| cmd::add_drawing(s, &layer, 0));
            let rgba = [r.next(0.0, 2.0), r.next(0.0, 1.0), r.next(0.0, 1.0), r.next(0.3, 1.3)];
            let points = (0..3).map(|_| StrokePoint { path: r.path(), width: r.next(0.0, 30.0) }).collect();
            let stroke = Stroke { id: Id::new("s"), color: color(rgba), points, pencil: None, brush: vec![], extra: vec![] };
            act(&mut e, |s| cmd::draw_stroke(s, &layer, 0, stroke, false));
            if r.next(0.0, 1.0) < 0.5 {
                let contours = vec![(0..3).map(|_| r.path()).collect()];
                let fill = Fill { id: Id::new("f"), color: color(rgba), contours, extra: vec![] };
                act(&mut e, |s| cmd::add_fill(s, &layer, 0, fill));
            }
            for _ in 0..r.next(0.0, 3.0) as u32 {
                let mut n = |low, high| r.next(low, high) as i64;
                let params = [
                    ("rotation", n(-180.0, 180.0)),
                    ("x", n(-90.0, 90.0)),
                    ("y", n(-90.0, 90.0)),
                    ("pivotX", n(-2000.0, 2000.0)),
                    ("pivotY", n(0.0, 200.0)),
                    ("scaleX", n(-3.0, 4.0)),
                    ("scaleY", n(1.0, 3.0)),
                ];
                layer = modifier(&mut e, Some(&layer), "core.transform", &params);
            }
            let effect = r.next(0.0, 8.0) as usize;
            if let Some(kind) = ["core.opacity", "core.blur", "core.boil", "core.curve", "core.mesh"].get(effect) {
                let mut list = |n: usize, low: f32, high: f32| (0..n).map(|_| r.next(low, high)).collect::<Vec<_>>();
                let mut data = vec![("radius", vec![list(1, 0.0, 40.0)[0]]), ("amount", list(1, 0.0, 40.0))];
                data.push(("curve", list(12, -20.0, 220.0)));
                data.push(("frame", vec![10.0, 20.0, 150.0, 130.0]));
                for name in ["x0", "y1", "hx1", "hy2", "x2", "x1_1", "y1_1", "x3_0", "y0_3"] {
                    data.push((name, list(1, -60.0, 60.0)));
                }
                modifier_with(&mut e, Some(&layer), kind, &data);
            }
        }
        let (compiler, frame) = compile(&e, Registry::builtin());
        let view = View { origin: r.point(-50.0, 50.0), pixel_size: r.next(0.2, 2.0), size: [203, 150] };
        renderer.tile_size = u32::MAX;
        let whole = renderer.render(&compiler, &frame, &view, 6).unwrap();
        visible += u32::from(whole.pixels.iter().any(|p| p[3] > 0.0));
        for tile_size in [1, 13, 32] {
            renderer.tile_size = tile_size;
            let tiled = renderer.render(&compiler, &frame, &view, 6).unwrap();
            assert!(tiled == whole, "seed {seed}, tile size {tile_size}");
        }
        let mut picture = renderer.start(&compiler, &frame, &view).unwrap();
        for samples in [1, 2, 3] {
            renderer.add_samples(&mut picture, samples).unwrap();
        }
        assert_eq!(picture.samples(), 6);
        assert!(renderer.read(&picture).unwrap() == whole, "seed {seed}, several passes");
    }
    assert!(visible >= 25, "only {visible} scenes drew anything");
}

#[test]
fn geometry_is_kept_between_frames_and_images() {
    let mut renderer = Renderer::new().unwrap();
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [60, 60] };
    let mut compiler = Compiler::new(Registry::builtin());
    let mut e = editor();
    let mut picture = None;
    let mut frames = vec![];
    for i in 0..5 {
        square(&mut e, [10.0 * i as f32, 0.0], 10.0, [i as f32, 0.0, 0.0, 1.0]);
        let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
        let next = match picture.take() {
            None => renderer.start(&compiler, &frame, &view),
            Some(old) => renderer.restart(&compiler, &frame, &view, old),
        };
        let mut next = next.unwrap();
        renderer.refine(&mut next, 2, Default::default()).unwrap();
        assert_eq!(next.samples(), 1, "always one, but no more when out of time");
        frames.push((frame, renderer.read(&next).unwrap()));
        picture = Some(next);
    }
    for (i, (frame, image)) in frames.iter().enumerate() {
        for x in 0..6 {
            let expected = if x <= i { [x as f32, 0.0, 0.0, 1.0] } else { [0.0; 4] };
            assert_eq!(at(image, 10 * x as u32 + 5, 5), expected);
        }
        // Earlier frames can still be drawn.
        assert!(renderer.render(&compiler, frame, &view, 1).unwrap() == *image);
    }
    let other = Compiler::new(Registry::builtin());
    assert!(renderer.start(&other, &frames[0].0, &view).is_err());
}

struct Plugin(&'static str);
impl NodeType for Plugin {
    fn id(&self) -> &str {
        "acme.test"
    }
    fn role(&self) -> Role {
        Role::Source
    }
    fn params(&self) -> &[(&str, GpuType)] {
        &[]
    }
    fn evaluate(&self, _: &Eval) -> Vec<GpuValue> {
        vec![]
    }
    fn kernel(&self) -> &str {
        self.0
    }
}
fn with_plugin(kernel: &'static str) -> (Compiler, Frame) {
    let mut registry = Registry::builtin();
    registry.add(Box::new(Plugin(kernel))).unwrap();
    let mut e = editor();
    modifier(&mut e, None, "acme.test", &[]);
    compile(&e, registry)
}

#[test]
fn a_plugin_without_an_area_is_drawn_everywhere() {
    let (compiler, frame) = with_plugin("fn sample(p: vec2f, ctx: Ctx) -> vec4f { return vec4f(0.0, 0.0, 1.0, 1.0); }");
    let view = View { origin: [-1e6; 2], pixel_size: 1.0, size: [70, 70] };
    let image = Renderer::new().unwrap().render(&compiler, &frame, &view, 1).unwrap();
    assert_eq!(image.pixels, [[0.0, 0.0, 1.0, 1.0]; 4900]);
}

#[test]
fn a_broken_plugin_shader_is_an_error_and_the_renderer_still_works() {
    let mut renderer = Renderer::new().unwrap();
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [8, 8] };
    let (compiler, frame) = with_plugin("fn sample(p: vec2f, ctx: Ctx) -> vec4f { return missing(p); }");
    let error = renderer.render(&compiler, &frame, &view, 1).unwrap_err();
    println!("{error}");
    assert!(error.to_string().contains("return missing(p)"), "{error}");
    let (compiler, frame) = compile(&editor(), Registry::builtin());
    renderer.render(&compiler, &frame, &view, 1).unwrap();
}

/// Tools draw on what is seen, so the shader must agree with how points map.
#[test]
fn deformers_draw_what_their_mapping_says() {
    let mut renderer = Renderer::new().unwrap();
    let curve = vec![40.0, 100.0, 20.0, 0.0, 100.0, 100.0, 20.0, 0.0, 160.0, 100.0, 20.0, 0.0];
    // A grid of 137 by 137 points that are 200 / 128 apart, four of them past
    // each edge of the page.
    let warp = (0..137 * 137).flat_map(|i| {
        let [x, y] = [i % 137, i / 137].map(|n| (n as f32 - 4.0) * 200.0 / 128.0);
        [14.0 * (y / 30.0).sin(), 10.0 * (x / 25.0).cos()]
    });
    let deformers = [
        ("core.displace", vec![("width", vec![200.0]), ("height", vec![200.0]), ("amount", vec![80.0]), ("warp", warp.collect())]),
        ("core.curve", vec![("curve", curve), ("x1", vec![10.0]), ("y1", vec![-35.0]), ("x2", vec![-20.0]), ("y2", vec![30.0]), ("hy2", vec![25.0])]),
        ("core.mesh", vec![("frame", vec![30.0, 30.0, 170.0, 170.0]), ("x1_1", vec![25.0]), ("y1_1", vec![-15.0]), ("x3_3", vec![-30.0]), ("y2_0", vec![18.0])]),
    ];
    for (kind, params) in deformers {
        let mut e = editor();
        let drawing = square(&mut e, [60.0, 60.0], 80.0, [1.0; 4]);
        modifier_with(&mut e, Some(&drawing), kind, &params);
        let (compiler, frame) = compile(&e, Registry::builtin());
        let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [200, 200] };
        let image = renderer.render(&compiler, &frame, &view, 4).unwrap();
        let route = compiler.route(e.scene(), &drawing, 0).unwrap();
        let inside = |x: f32, y: f32| {
            let q = compiler.to_drawing(&route, [x, y]).unwrap();
            q.iter().all(|n| (60.0..140.0).contains(n))
        };
        let (mut checked, mut moved) = (0, 0);
        for y in 1..199 {
            for x in 1..199 {
                // Leave out pixels at an edge.
                let near = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)].map(|(a, b)| inside(x as f32 + a, y as f32 + b));
                if near.iter().all(|n| *n == near[0]) {
                    assert_eq!(at(&image, x, y)[3], f32::from(u8::from(near[0])), "{kind} at {x}, {y}");
                    checked += 1;
                    moved += u32::from(near[0] != ((60..140).contains(&x) && (60..140).contains(&y)));
                }
            }
        }
        assert!(checked > 38000 && moved > 500, "{kind}: {checked} {moved}");
    }
}

#[test]
fn a_blur_keeps_the_amount_of_color_and_a_boil_changes_over_time() {
    let mut renderer = Renderer::new().unwrap();
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [120, 120] };
    let total = |image: &Image| image.pixels.iter().map(|p| f64::from(p[3])).sum::<f64>();
    let mut e = editor();
    let drawing = square(&mut e, [40.0, 40.0], 40.0, [1.0; 4]);
    modifier_with(&mut e, Some(&drawing), "core.blur", &[("radius", vec![12.0])]);
    let (compiler, frame) = compile(&e, Registry::builtin());
    let image = renderer.render(&compiler, &frame, &view, 64).unwrap();
    assert!((total(&image) - 1600.0).abs() < 16.0, "{}", total(&image));
    // Half as strong at the edge, and the same on both sides.
    let (inner, edge, outer) = (at(&image, 60, 60)[3], (at(&image, 40, 60)[3] + at(&image, 39, 60)[3]) / 2.0, at(&image, 20, 60)[3]);
    assert!(inner > 0.99 && (edge - 0.5).abs() < 0.05 && outer < 0.01, "{inner} {edge} {outer}");

    let mut e = Editor::new(Scene::new("Test", 12));
    let drawing = square(&mut e, [40.0, 40.0], 40.0, [1.0; 4]);
    let boil = modifier_with(&mut e, Some(&drawing), "core.boil", &[("amount", vec![6.0]), ("size", vec![20.0]), ("hold", vec![2.0])]);
    for layer in [&drawing, &boil] {
        let block = e.scene().layers[layer].blocks[0].clone();
        act(&mut e, |s| cmd::resize_block(s, &block, 12));
    }
    let mut compiler = Compiler::new(Registry::builtin());
    let images: Vec<Image> = (0..10)
        .map(|f| {
            let frame = compiler.compile(e.scene(), &BTreeMap::new(), f);
            renderer.render(&compiler, &frame, &view, 4).unwrap()
        })
        .collect();
    // New every two frames, and the first version comes back after four.
    assert!(images[0] == images[1] && images[1] != images[2] && images[2] != images[4] && images[8] == images[0]);
}

/// A window keeps drawing with the old shader while a new one is built.
#[test]
fn shaders_can_be_built_while_something_else_is_drawn() {
    let mut renderer = Renderer::new().unwrap();
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [64, 64] };
    let mut e = editor();
    let drawing = square(&mut e, [10.0, 10.0], 30.0, [1.0; 4]);
    let (mut compiler, before) = compile(&e, Registry::builtin());
    let image = renderer.render(&compiler, &before, &view, 2).unwrap();
    assert!(renderer.prepare(&before, || panic!("already built")));

    modifier_with(&mut e, Some(&drawing), "core.blur", &[]);
    compiler.prepare(e.scene());
    let after = compiler.compile(e.scene(), &BTreeMap::new(), 0);
    assert_ne!(before.shader, after.shader);
    let (send, done) = std::sync::mpsc::channel();
    assert!(!renderer.prepare(&after, move || send.send(()).unwrap()));
    // The old frame still draws, and asking again doesn't start another one.
    assert!(renderer.render(&compiler, &before, &view, 2).unwrap() == image);
    renderer.prepare(&after, || panic!("built twice"));
    done.recv().unwrap();
    assert!(renderer.prepare(&after, || panic!("built twice")));
    renderer.render(&compiler, &after, &view, 2).unwrap();
    // Going back needs no new shader either.
    assert!(renderer.prepare(&before, || panic!("built twice")));
}

#[test]
fn a_pencil_stroke_has_one_width_and_its_opacity_changes_along_the_way() {
    let mut e = editor();
    let layer = square(&mut e, [200.0, 0.0], 1.0, [0.0, 0.0, 0.0, 1.0]);
    let group = e.scene().placed_on(&layer)[0].clone();
    add(&mut e, |s| cmd::add_part(s, &group, Node { params: vec![(cmd::SKETCH.into(), Value::Bool(true))], ..Node::new(cmd::STROKE) }));
    let cel = e.scene().cel_at(&layer, 0).unwrap().clone();
    // With handles at a third of the way, the opacity changes evenly.
    let point = |x: f32, before: f32, after: f32, opacity| {
        StrokePoint { path: PathPoint { position: [x, 20.0], handle_in: [before / 3.0, 0.0], handle_out: [after / 3.0, 0.0] }, width: opacity }
    };
    // It goes right, and then back over itself.
    let points = vec![point(10.0, 0.0, 100.0, 0.0), point(110.0, -100.0, -50.0, 1.0), point(60.0, 50.0, 0.0, 0.2)];
    let stroke = Stroke { id: Id::new("s"), color: color([1.0, 0.0, 0.0, 1.0]), points, pencil: Some(10.0), brush: vec![], extra: vec![] };
    act(&mut e, |s| cmd::draw(s, &cel, Some("stroke2"), "Draw", Art { strokes: vec![stroke], ..Art::default() }));
    let mut compiler = Compiler::new(Registry::builtin());
    compiler.set_editing(BTreeMap::new());
    let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
    assert_eq!(frame.problems, []);
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [130, 40] };
    let mut renderer = Renderer::new().unwrap();
    let image = renderer.render(&compiler, &frame, &view, 16).unwrap();
    let alpha = |x, y| at(&image, x, y)[3];
    assert!((alpha(29, 20) - 0.2).abs() < 0.01 && (alpha(49, 17) - 0.4).abs() < 0.01, "{} {}", alpha(29, 20), alpha(49, 17));
    // Passing twice isn't darker than the darker pass.
    assert!((alpha(99, 20) - 0.9).abs() < 0.01, "{}", alpha(99, 20));
    // As wide where it is faint, with round ends.
    assert_eq!([13, 14, 16, 23, 26].map(|y| alpha(39, y) > 0.0), [false, false, true, true, false]);
    assert!(alpha(113, 20) > 0.9 && alpha(116, 20) == 0.0);
}

#[test]
fn ghosts_take_the_color_of_the_onion_skin() {
    let mut e = Editor::new(Scene::new("Test", 4));
    let layer = square(&mut e, [0.0, 0.0], 10.0, [0.0, 0.0, 0.0, 1.0]);
    let contour = |x: f32| [[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]].map(|position| PathPoint { position, ..Default::default() }).to_vec();
    let cel = add(&mut e, |s| cmd::cel_for_stroke(s, &layer, 1, true));
    let fill = |x, c| Fill { id: Id::new("f"), color: color(c), contours: vec![contour(x)], extra: vec![] };
    act(&mut e, |s| cmd::edit_art(s, &cel, "", |a| a.fills = vec![fill(20.0, [0.0, 0.0, 0.0, 1.0]), fill(40.0, [1.0; 4])]));
    let mut compiler = Compiler::new(Registry::builtin());
    compiler.set_onion(Some(Onion { ghosts: vec![Ghost { frame: 1, tint: [1.0, 0.0, 0.0, 0.6] }], only: None }));
    let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [60, 10] };
    let image = Renderer::new().unwrap().render(&compiler, &frame, &view, 4).unwrap();
    let near = |x, wanted: [f32; 4]| {
        let found = at(&image, x, 5);
        assert!(found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.01), "{found:?} at {x}, not {wanted:?}");
    };
    near(5, [0.0, 0.0, 0.0, 1.0]);
    // Black turns red. White stays light.
    near(25, [0.6, 0.0, 0.0, 0.6]);
    near(45, [0.6, 0.48, 0.48, 0.6]);
}

/// One pixel in the middle of a square, seen through a node with some settings.
fn through(renderer: &mut Renderer, kind: &str, params: &[(&str, Vec<f32>)], rgba: [f32; 4]) -> [f32; 4] {
    let mut e = editor();
    let drawing = square(&mut e, [0.0, 0.0], 400.0, rgba);
    let page = [("x", vec![200.0]), ("y", vec![200.0])];
    modifier_with(&mut e, Some(&drawing), kind, &[&page, params].concat());
    let (compiler, frame) = compile(&e, Registry::builtin());
    let image = renderer.render(&compiler, &frame, &View { origin: [190.0; 2], pixel_size: 1.0, size: [16, 16] }, 32).unwrap();
    assert!(image.pixels.iter().flatten().all(|n| n.is_finite()), "{kind}");
    at(&image, 10, 10)
}
fn near(a: [f32; 4], b: [f32; 4], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < by)
}

#[test]
fn color_nodes_do_nothing_at_first_and_then_what_they_say() {
    let mut r = Renderer::new().unwrap();
    let see_through = [0.3, 0.1, 0.05, 0.5];
    for kind in ["brightnessContrast", "hueSaturation", "exposure", "levels", "colorBalance", "temperature", "colorScale", "cutter", "blend", "vibrance", "channelMixer", "matteComposite", "setAlpha", "differenceKey"] {
        let got = through(&mut r, &format!("core.{kind}"), &[], [0.6, 0.2, 0.1, 0.5]);
        assert!(near(got, see_through, 0.005), "{kind}: {got:?}");
    }
    let orange = [0.8, 0.3, 0.05, 1.0];
    let mut check = |kind: &str, params: &[(&str, f32)], from: [f32; 4], to: [f32; 4]| {
        let params: Vec<(&str, Vec<f32>)> = params.iter().map(|(n, v)| (*n, vec![*v])).collect();
        let got = through(&mut r, &format!("core.{kind}"), &params, from);
        assert!(near(got, to, 0.02), "{kind}: {got:?} instead of {to:?}");
    };
    check("invert", &[], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 1.0, 1.0]);
    let light = 0.8 * 0.2126 + 0.3 * 0.7152 + 0.05 * 0.0722;
    check("grayscale", &[], orange, [light, light, light, 1.0]);
    check("hueSaturation", &[("hue", 120.0)], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]);
    check("hueSaturation", &[("lightness", 100.0)], orange, [1.0; 4]);
    check("exposure", &[("exposure", 1.0)], [0.2, 0.1, 0.05, 1.0], [0.4, 0.2, 0.1, 1.0]);
    check("brightnessContrast", &[("brightness", 100.0)], orange, [1.0; 4]);
    check("levels", &[("highest", 0.0)], orange, [0.0, 0.0, 0.0, 1.0]);
    check("posterize", &[("steps", 2.0)], [0.6, 0.1, 0.05, 1.0], [1.0, 0.0, 0.0, 1.0]);
    check("threshold", &[("level", 90.0)], orange, [0.0, 0.0, 0.0, 1.0]);
    check("colorOverride", &[], [0.8, 0.3, 0.05, 0.5], [0.0, 0.0, 0.0, 0.5]);
    check("colorScale", &[("red", 50.0), ("alpha", 50.0)], [1.0; 4], [0.25, 0.5, 0.5, 0.5]);
    check("colorKey", &[], [0.02, 0.6, 0.05, 1.0], [0.0; 4]);
    check("colorKey", &[], orange, orange);
    check("channelMixer", &[("redRed", 0.0), ("redGreen", 100.0)], [0.8, 0.2, 0.05, 1.0], [0.2, 0.2, 0.05, 1.0]);
    check("colorRamp", &[("amount", 100.0)], [1.0; 4], [1.0, 0.95, 0.7, 1.0]);
    check("colorRamp", &[("amount", 100.0)], [0.0, 0.0, 0.0, 1.0], [0.01, 0.01, 0.05, 1.0]);
    check("luminanceKey", &[], [0.0, 0.0, 0.0, 1.0], [0.0; 4]);
    check("luminanceKey", &[], orange, orange);
    check("halftone", &[], [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]);
    check("halftone", &[], [1.0; 4], [1.0; 4]);
    check("dither", &[], [1.0, 0.0, 1.0, 1.0], [1.0, 0.0, 1.0, 1.0]);
    check("replaceColor", &[], [0.8, 0.05, 0.05, 1.0], [0.05, 0.2, 0.8, 1.0]);
    // In the middle of something large, looking around changes nothing.
    for kind in ["blur", "directionalBlur", "zoomBlur", "spinBlur", "sharpen", "pixelate", "chromaticAberration", "vignette", "outline", "shadow", "growShrink", "feather"] {
        check(kind, &[], orange, orange);
    }
    check("tone", &[("amount", 100.0)], [1.0; 4], [0.12, 0.08, 0.3, 1.0]);
}

/// Every type of node that draws, so that none has a mistake in its shader.
#[test]
fn every_node_can_be_drawn() {
    let mut r = Renderer::new().unwrap();
    let registry = Registry::builtin();
    let kinds: Vec<String> = registry.types().filter(|t| matches!(t.role(), Role::PerLayer | Role::Retime | Role::Flatten)).map(|t| t.id().to_string()).collect();
    assert!(kinds.len() > 50);
    for kind in kinds {
        let got = through(&mut r, &kind, &[], [0.6, 0.2, 0.1, 1.0]);
        // These show another place, or nothing, unless they are set up.
        assert!(got[3] > 0.5 || matches!(&*kind, "core.crop" | "core.tile" | "core.polar"), "{kind}: {got:?}");
    }
}

/// What a node without an input makes, with some settings.
fn made(r: &mut Renderer, kind: &str, params: &[(&str, Vec<f32>)]) -> Image {
    let mut e = editor();
    modifier_with(&mut e, None, kind, params);
    let (compiler, frame) = compile(&e, Registry::builtin());
    let image = r.render(&compiler, &frame, &View { origin: [0.0; 2], pixel_size: 4.0, size: [100, 100] }, 8).unwrap();
    assert!(image.pixels.iter().flatten().all(|n| n.is_finite()), "{kind}");
    image
}

/// Noise is another one on every frame, which only its shader knows.
#[test]
fn a_shader_that_moves_by_itself_can_be_held() {
    let mut r = Renderer::new().unwrap();
    let mut e = editor();
    modifier_with(&mut e, None, "core.noise", &[]);
    let mut shown = |e: &Editor, frame: i32| {
        let mut compiler = Compiler::new(Registry::builtin());
        let frame = compiler.compile(e.scene(), &BTreeMap::new(), frame);
        r.render(&compiler, &frame, &View { origin: [0.0; 2], pixel_size: 4.0, size: [40, 40] }, 2).unwrap().pixels
    };
    assert!(shown(&e, 0) != shown(&e, 1));
    let hold = cmd::hold_all(e.scene(), &[(0, 2)]).unwrap().0;
    e.apply(hold).unwrap();
    let held = shown(&e, 1);
    assert!(held == shown(&e, 0) && held != shown(&e, 2));
}

#[test]
fn patterns_and_shapes_are_where_their_settings_say() {
    let mut r = Renderer::new().unwrap();
    let registry = Registry::builtin();
    let middle = [("x", vec![200.0]), ("y", vec![200.0])];
    let kinds: Vec<String> = registry.types().filter(|t| t.role() == Role::Source && !t.in_drawing() && !t.imports()).map(|t| t.id().to_string()).collect();
    assert_eq!(kinds.len(), 12);
    for kind in &kinds {
        let image = made(&mut r, kind, &middle);
        let some = image.pixels.iter().any(|p| p.iter().sum::<f32>() > 0.2);
        let varies = image.pixels.iter().any(|p| !near(*p, image.pixels[0], 0.02));
        assert!(some && (varies || kind == "core.solid" || kind == "core.rectangle" || kind == "core.ellipse"), "{kind}");
    }
    // Black at the top and white at the bottom, and as even as it looks.
    let ends = [("x", vec![200.0]), ("y", vec![0.0]), ("endX", vec![200.0]), ("endY", vec![400.0])];
    let image = made(&mut r, "core.gradient", &ends);
    assert!(near(at(&image, 5, 50), [0.214, 0.214, 0.214, 1.0], 0.01), "{:?}", at(&image, 5, 50));
    assert!(at(&image, 50, 1)[0] < 0.01 && at(&image, 50, 98)[0] > 0.9);
    // 200 wide and 80 high, then turned upright.
    let size = [("width", vec![200.0]), ("height", vec![80.0])];
    for (kind, corner) in [("core.rectangle", 1.0), ("core.ellipse", 0.0)] {
        let image = made(&mut r, kind, &[&middle[..], &size].concat());
        assert_eq!([[50, 50], [70, 50], [50, 65], [73, 41]].map(|[x, y]| at(&image, x, y)[3]), [1.0, 1.0, 0.0, corner], "{kind}");
        let image = made(&mut r, kind, &[&middle[..], &size, &[("angle", vec![90.0])]].concat());
        assert_eq!([[50, 50], [70, 50], [50, 65]].map(|[x, y]| at(&image, x, y)[3]), [1.0, 0.0, 1.0], "{kind}");
        let image = made(&mut r, kind, &[&middle[..], &size, &[("border", vec![12.0])]].concat());
        assert_eq!([[50, 50], [50, 41]].map(|[x, y]| at(&image, x, y)[3]), [0.0, 1.0], "{kind}");
    }
}

#[test]
fn mattes_grow_shrink_and_combine() {
    let mut r = Renderer::new().unwrap();
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [100, 100] };
    // How much shows inside a square, just inside its edge, just outside, and
    // further away.
    let mut edges = |kind: &str, params: &[(&str, Vec<f32>)]| {
        let mut e = editor();
        let drawing = square(&mut e, [20.0, 20.0], 40.0, [1.0, 0.0, 0.0, 1.0]);
        modifier_with(&mut e, Some(&drawing), kind, params);
        let (compiler, frame) = compile(&e, Registry::builtin());
        let image = r.render(&compiler, &frame, &view, 32).unwrap();
        [[40, 40], [57, 40], [63, 40], [75, 40]].map(|[x, y]| at(&image, x, y)[3])
    };
    assert_eq!(edges("core.growShrink", &[("amount", vec![6.0])]), [1.0, 1.0, 1.0, 0.0]);
    let small = edges("core.growShrink", &[("amount", vec![-6.0])]);
    assert!(small[0] == 1.0 && small[1] < 0.05 && small[2] == 0.0, "{small:?}");
    let soft = edges("core.feather", &[("radius", vec![15.0])]);
    assert!(soft[0] > 0.95 && soft[1] > 0.0 && soft[1] < 0.6 && soft[2] == 0.0, "{soft:?}");

    // Two squares that overlap: only this one, both, and only the other.
    let mut keep = |kind: &str, param: &str, value: Value| {
        let mut e = editor();
        let other = square(&mut e, [40.0, 20.0], 40.0, [0.0, 0.0, 1.0, 1.0]);
        let own = square(&mut e, [20.0, 20.0], 40.0, [1.0, 0.0, 0.0, 1.0]);
        let mix = modifier(&mut e, Some(&own), kind, &[]);
        act(&mut e, |s| cmd::connect_value(s, &other, IMAGE, &mix, MATTE));
        let node = e.scene().placed_on(&mix)[0].clone();
        act(&mut e, |s| cmd::set_param(s, &node, param, value));
        let (compiler, frame) = compile(&e, Registry::builtin());
        let image = r.render(&compiler, &frame, &view, 1).unwrap();
        [30, 50, 70].map(|x| match at(&image, x, 40) {
            [0.0, 0.0, 0.0, 0.0] => '-',
            [1.0, ..] => 'r',
            [_, _, 1.0, _] => 'b',
            _ => '?',
        }).iter().collect::<String>()
    };
    let modes = ["Only inside the other", "Only outside the other", "Both, cut to the other", "Where just one is", "Both, this in front", "Both, this behind"];
    assert_eq!(modes.map(|m| keep("core.matteComposite", "mode", Value::text(m))), ["-r-", "r--", "-rb", "r-b", "rrb", "rbb"]);
    assert_eq!(keep("core.setAlpha", "goesBy", Value::text("Opacity")), "-r-");
    assert_eq!(keep("core.differenceKey", "tolerance", Value::float(10.0)), "rr-");
}

#[test]
fn a_cutter_uses_another_picture_as_its_matte() {
    let mut r = Renderer::new().unwrap();
    let view = View { origin: [0.0; 2], pixel_size: 1.0, size: [100, 100] };
    let mut e = editor();
    let shape = square(&mut e, [50.0, 0.0], 60.0, [0.0, 0.0, 1.0, 1.0]);
    let drawing = square(&mut e, [10.0, 10.0], 80.0, [1.0, 0.0, 0.0, 1.0]);
    let cutter = modifier(&mut e, Some(&drawing), "core.cutter", &[]);
    act(&mut e, |s| cmd::connect_value(s, &shape, IMAGE, &cutter, MATTE));
    let node = e.scene().blocks[&e.scene().layers[&cutter].blocks[0]].places.clone();
    let mut draw = |e: &Editor| {
        let (compiler, frame) = compile(e, Registry::builtin());
        // Drawing on the matte still works, although it only shows as a hole.
        let route = compiler.route(e.scene(), &shape, 0).unwrap();
        assert_eq!(compiler.to_drawing(&route, [55.0, 20.0]).unwrap(), [55.0, 20.0]);
        let image = r.render(&compiler, &frame, &view, 1).unwrap();
        [[20, 20], [70, 20], [70, 80], [95, 5]].map(|[x, y]| at(&image, x, y))
    };
    let (red, none) = ([1.0, 0.0, 0.0, 1.0], [0.0; 4]);
    // The matte itself is no longer in the picture.
    assert_eq!(draw(&e), [red, none, red, none]);
    act(&mut e, |s| cmd::set_param(s, &node, "keep", Value::text("Inside")));
    assert_eq!(draw(&e), [none, red, none, none]);
    // It is back when the wire is gone.
    let wire = e.scene().wires.iter().find(|w| w.1.socket == MATTE).unwrap().0.clone();
    act(&mut e, |s| cmd::disconnect(s, &wire));
    assert_eq!(draw(&e)[3], [0.0, 0.0, 1.0, 1.0]);
}

/// Hands out pictures by name. The missing one isn't there.
struct Files(BTreeMap<String, std::sync::Arc<studio_compiler::Image>>);
impl Media for Files {
    fn picture(&self, want: &Want) -> Found {
        let name = match want {
            Want::File(file) => file.to_string(),
            Want::Series { files, index, .. } => files[*index].to_string(),
            Want::Video { index, .. } => format!("video {index}"),
        };
        self.0.get(&name).map_or(Found::Missing(format!("{name} is missing")), |i| Found::Ready(i.clone()))
    }
}
/// A picture where every pixel is different.
fn spotted(size: [usize; 2]) -> std::sync::Arc<studio_compiler::Image> {
    let pixels = (0..size[0] * size[1]).map(|i| [(i * 7 % 256) as u8, (i / size[0] * 5 % 256) as u8, (i / 256 % 256) as u8, if i % 3 == 0 { 128 } else { 255 }]);
    std::sync::Arc::new(studio_compiler::Image { name: "spotted".into(), size, pixels: pixels.collect() })
}

#[test]
fn pictures_show_every_pixel_where_it_belongs() {
    let size = [700, 300];
    let picture = spotted(size);
    let files: BTreeMap<_, _> = [("a.png".to_string(), picture.clone()), ("b.png".to_string(), spotted([3, 2]))].into();
    let mut e = editor();
    let layer = add(&mut e, |s| cmd::add_preset(s, &Id::root(), &Preset::bitmap_id(), "tree", 0));
    act(&mut e, |s| cmd::place_pictures(s, &layer, 0, &["a.png".into()]));
    let node = e.scene().nodes.iter().find(|(_, n)| n.kind == cmd::BITMAP).unwrap().0.clone();
    act(&mut e, |s| cmd::set_param(s, &node, "soft", Value::Bool(false)));
    let mut compiler = Compiler::new(Registry::builtin());
    compiler.set_media(std::sync::Arc::new(Files(files)));
    compiler.set_page([700, 300], [24, 1]);
    let mut renderer = Renderer::new().unwrap();
    let view = View::whole([700, 300], [700, 300]);
    let mut draw = |e: &Editor, samples| {
        let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
        (renderer.render(&compiler, &frame, &view, samples).unwrap(), frame.problems)
    };
    let (image, problems) = draw(&e, 2);
    assert_eq!(problems, []);
    let wrong = image.pixels.iter().zip(&picture.pixels).filter(|(got, from)| {
        let alpha = f32::from(from[3]) / 255.0;
        let wanted = [0, 1, 2].map(|k| studio_compiler::color::to_linear(f32::from(from[k]) / 255.0) * alpha);
        (0..3).any(|k| (got[k] - wanted[k]).abs() > 0.002) || (got[3] - alpha).abs() > 0.002
    });
    // A sample can be so close to the edge that it is rounded to the next pixel.
    let wrong = wrong.count();
    assert!(wrong < 30, "{wrong} pixels are wrong");
    // At its own size, a small one is in the middle.
    act(&mut e, |s| cmd::place_pictures(s, &layer, 0, &["b.png".into()]));
    act(&mut e, |s| cmd::set_param(s, &node, "fit", Value::text("Actual size")));
    act(&mut e, |s| cmd::set_param(s, &node, "x", Value::float(0.5)));
    let (image, _) = draw(&e, 4);
    let covered: Vec<_> = (0..image.pixels.len()).filter(|i| image.pixels[*i][3] > 0.0).map(|i| [i % 700, i / 700]).collect();
    assert_eq!(covered, [[349, 149], [350, 149], [351, 149], [349, 150], [350, 150], [351, 150]]);
    // One that isn't there is reported, and has a picture that says so.
    act(&mut e, |s| cmd::place_pictures(s, &layer, 0, &["c.png".into()]));
    act(&mut e, |s| cmd::set_param(s, &node, "fit", Value::text("Fill the page")));
    let (image, problems) = draw(&e, 1);
    assert_eq!((problems.len(), problems[0].message.as_str()), (1, "c.png is missing"));
    // It was moved by half a pixel.
    assert!(image.pixels.iter().enumerate().all(|(i, p)| i % 700 == 0 || p[3] > 0.99));
}

#[test]
fn a_video_goes_on_with_other_pictures_beside_it() {
    // Many frames, so that old ones have to make room.
    let mut files: BTreeMap<_, _> = (0..40).map(|i| (format!("video {i}"), std::sync::Arc::new(studio_compiler::Image { name: String::new(), size: [600, 600], pixels: vec![[i as u8 * 6, 0, 0, 255]; 360_000] }))).collect();
    files.insert("a.png".into(), std::sync::Arc::new(studio_compiler::Image { name: String::new(), size: [300, 300], pixels: vec![[0, 255, 0, 255]; 90_000] }));
    let mut e = Editor::new(Scene::new("Test", 40));
    let clip = Clip { frames: 40, rate: [12, 1], size: [600, 600] };
    let layer = add(&mut e, |s| cmd::add_layer(s, &Id::root(), "video"));
    let mut node = Node::new("core.video");
    node.params.push((cmd::FILES.into(), MediaIs::Video { file: "video".into(), clip }.write()));
    let block = add(&mut e, |s| cmd::add_node(s, &layer, node, 4, 36));
    act(&mut e, |s| cmd::set_from(s, &block, 2));
    let still = add(&mut e, |s| cmd::add_preset(s, &Id::root(), &Preset::bitmap_id(), "tree", 0));
    act(&mut e, |s| cmd::place_pictures(s, &still, 0, &["a.png".into()]));
    let held = e.scene().layers[&still].blocks[0].clone();
    act(&mut e, |s| cmd::resize_block(s, &held, 40));
    let node = e.scene().nodes.iter().find(|(_, n)| n.kind == cmd::BITMAP).unwrap().0.clone();
    act(&mut e, |s| cmd::set_param(s, &node, "scale", Value::float(10.0)));
    let mut compiler = Compiler::new(Registry::builtin());
    compiler.set_media(std::sync::Arc::new(Files(files)));
    compiler.set_page([100, 100], [24, 1]);
    let mut renderer = Renderer::new().unwrap();
    let view = View::whole([100, 100], [100, 100]);
    for n in 0..40 {
        let frame = compiler.compile(e.scene(), &BTreeMap::new(), n);
        let image = renderer.render(&compiler, &frame, &view, 1).unwrap();
        assert_eq!(at(&image, 50, 50), [0.0, 1.0, 0.0, 1.0]);
        // At half the rate, two frames in.
        let wanted = if n < 4 { [0.0; 4] } else { [studio_compiler::color::to_linear(((n - 4 + 2) / 2 * 6) as f32 / 255.0), 0.0, 0.0, 1.0] };
        let got = at(&image, 10, 10);
        assert!((0..4).all(|k| (got[k] - wanted[k]).abs() < 0.001), "{n}: {got:?} {wanted:?}");
    }
}
