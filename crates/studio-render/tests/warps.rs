//! Nodes that move things around, and Draw On. These need a graphics driver, as
//! the ones in `draw.rs`.

use std::collections::BTreeMap;
use studio_compiler::*;
use studio_model::commands as cmd;
use studio_model::json::Value;
use studio_model::*;
use studio_render::{Image, Renderer, View};

const SIZE: u32 = 200;
type Params<'a> = Vec<(&'a str, Value)>;

struct Test {
    e: Editor,
    drawing: Id,
}

impl Test {
    /// A square from 60 to 140, on a page of 200 by 200.
    fn new() -> Test {
        let mut t = Test { e: Editor::new(Scene::new("Test", 24)), drawing: Id::root() };
        t.drawing = t.square([60.0, 60.0], 80.0, [1.0; 4]);
        t
    }
    fn add<T>(&mut self, f: impl FnOnce(&Scene) -> Result<(Transaction, T), cmd::Refused>) -> T {
        let (t, out) = f(self.e.scene()).unwrap();
        self.e.apply(t).unwrap();
        out
    }
    fn act(&mut self, f: impl FnOnce(&Scene) -> Result<Transaction, cmd::Refused>) {
        let t = f(self.e.scene()).unwrap();
        self.e.apply(t).unwrap();
    }
    fn square(&mut self, [x, y]: [f32; 2], size: f32, rgba: [f32; 4]) -> Id {
        let layer = self.add(|s| cmd::add_drawing_layer(s, &Id::root(), "square", 0));
        let contour = [[x, y], [x + size, y], [x + size, y + size], [x, y + size]].map(|position| PathPoint { position, ..Default::default() }).to_vec();
        let color = Color::Fixed { space: "linear-srgb".into(), rgba };
        self.act(|s| cmd::add_fill(s, &layer, 0, Fill { id: Id::new("f"), color, contours: vec![contour], extra: vec![] }));
        let block = self.e.scene().layers[&layer].blocks[0].clone();
        self.act(|s| cmd::resize_block(s, &block, 24));
        layer
    }
    /// Adds an effect after a layer.
    fn effect(&mut self, kind: &str, params: Params) -> Id {
        let mut node = Node::new(kind);
        node.params = params.into_iter().map(|(name, v)| (name.to_string(), v)).collect();
        let (node, from) = (self.add(|s| cmd::add_graph_node(s, &Id::root(), node, [0.0; 2])), self.drawing.clone());
        self.act(|s| Ok(cmd::connect(s, &from, &node, IMAGE)));
        node
    }
    fn draw(&self, r: &mut Renderer, frame: i32) -> (Image, Compiler) {
        let mut c = Compiler::new(Registry::builtin());
        let f = c.compile(self.e.scene(), &BTreeMap::new(), frame);
        assert_eq!(f.problems, []);
        (r.render(&c, &f, &View { origin: [0.0; 2], pixel_size: 1.0, size: [SIZE; 2] }, 4).unwrap(), c)
    }
}
fn n(v: f32) -> Value {
    Value::float(v)
}
fn at(image: &Image, x: u32, y: u32) -> [f32; 4] {
    image.pixels[(y * SIZE + x) as usize]
}

#[test]
fn what_shows_is_where_tools_think_it_is() {
    let mut r = Renderer::new().unwrap();
    let middle = |x: f32, y: f32| vec![("x", n(x)), ("y", n(y)), ("width", n(200.0)), ("height", n(200.0))];
    let frame = |l: f32, t: f32, r: f32, b: f32| vec![("left", n(l)), ("top", n(t)), ("right", n(r)), ("bottom", n(b))];
    let and = |a: Params<'static>, b: Params<'static>| [a, b].concat();
    let on = || Value::Bool(true);
    let all: Vec<(&str, Params)> = vec![
        ("flip", and(middle(90.0, 110.0), vec![("down", on())])),
        ("crop", frame(150.0, 30.0, 80.0, 120.0)),
        ("crop", and(frame(80.0, 80.0, 110.0, 150.0), vec![("outside", on())])),
        ("cornerPin", vec![("width", n(200.0)), ("height", n(200.0)), ("x0", n(30.0)), ("y0", n(20.0)), ("x1", n(150.0)), ("y1", n(50.0)), ("x2", n(190.0)), ("y2", n(170.0)), ("y3", n(150.0))]),
        // Tilted so far that the horizon is close to the page.
        ("cornerPin", vec![("width", n(200.0)), ("height", n(200.0)), ("x0", n(85.0)), ("y0", n(60.0)), ("x1", n(115.0)), ("y1", n(60.0))]),
        ("tile", frame(40.0, 50.0, 110.0, 120.0)),
        ("tile", and(frame(40.0, 50.0, 110.0, 120.0), vec![("mirror", on())])),
        ("kaleidoscope", and(middle(100.0, 100.0), vec![("pieces", n(5.0)), ("angle", n(20.0))])),
        ("kaleidoscope", and(middle(80.0, 100.0), vec![("pieces", n(7.0)), ("mirror", Value::Bool(false))])),
        ("shake", and(middle(100.0, 100.0), vec![("turn", n(20.0)), ("zoom", n(30.0)), ("seed", n(3.0))])),
        ("twirl", and(middle(100.0, 90.0), vec![("angle", n(200.0)), ("radius", n(80.0))])),
        ("wave", vec![("amount", n(12.0)), ("length", n(50.0)), ("angle", n(30.0)), ("speed", n(3.0))]),
        ("ripple", and(middle(90.0, 100.0), vec![("amount", n(4.0)), ("length", n(40.0)), ("phase", n(70.0))])),
        ("turbulence", vec![("amount", n(12.0)), ("size", n(60.0)), ("detail", n(3.0)), ("speed", n(4.0)), ("seed", n(9.0))]),
        ("lens", and(middle(110.0, 100.0), vec![("amount", n(100.0)), ("zoom", n(120.0))])),
        ("lens", and(middle(100.0, 100.0), vec![("amount", n(-100.0))])),
    ];
    for (kind, params) in all {
        let mut t = Test::new();
        t.effect(&format!("core.{kind}"), params.clone());
        let (image, c) = t.draw(&mut r, 5);
        let route = c.route(t.e.scene(), &t.drawing, 5).unwrap();
        let from = |x: f32, y: f32| c.to_drawing(&route, [x, y]);
        let inside = |x: f32, y: f32| match from(x, y) {
            Ok(q) => Some(q.iter().all(|n| (60.0..140.0).contains(n))),
            Err((MapResult::Outside, _)) => Some(false),
            // Tools don't work here, so there is nothing to compare.
            Err(_) => None,
        };
        let (mut checked, mut moved, mut back) = (0, 0, 0);
        for y in 0..SIZE {
            for x in 0..SIZE {
                // Leave out pixels with an edge in them, however thin the part is.
                let near: [_; 49] = std::array::from_fn(|i| inside(x as f32 + (i % 7) as f32 / 6.0, y as f32 + (i / 7) as f32 / 6.0));
                if near[0].is_none() || near.iter().any(|n| *n != near[0]) {
                    continue;
                }
                let shows = near[0] == Some(true);
                assert_eq!(at(&image, x, y)[3], f32::from(u8::from(shows)), "{kind} at {x}, {y}");
                checked += 1;
                moved += u32::from(shows != ((60..140).contains(&x) && (60..140).contains(&y)));
                // The way back leads to the same place, or to another one that shows
                // the same.
                if let Ok(q) = from(x as f32, y as f32)
                    && let Ok(p) = c.to_picture(&route, q)
                {
                    let again = from(p[0], p[1]).unwrap();
                    assert!((again[0] - q[0]).hypot(again[1] - q[1]) < 0.6, "{kind}: {x}, {y} comes from {q:?}, which shows at {p:?}");
                    back += 1;
                }
            }
        }
        assert!(checked > 3000 && back > 2000, "{kind}: {checked} {back}");
        assert!(moved > 300 || matches!(kind, "tile" | "kaleidoscope"), "{kind}: {moved}");
    }
}

#[test]
fn pictures_repeat_and_roll_up() {
    let mut r = Renderer::new().unwrap();
    let mut t = Test::new();
    // The right half of the tile is full, and so is that of every other one.
    let tile = t.effect("core.tile", vec![("left", n(40.0)), ("top", n(70.0)), ("right", n(80.0)), ("bottom", n(110.0))]);
    let row = |t: &Test, r: &mut Renderer| [30, 50, 70, 90, 110, 130, 150].map(|x| at(&t.draw(r, 0).0, x, 5)[3]);
    assert_eq!(row(&t, &mut r), [1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);
    t.act(|s| cmd::set_param(s, &tile, "mirror", Value::Bool(true)));
    assert_eq!(row(&t, &mut r), [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0]);

    // From 60 to 140 across is from 108 to 252 degrees, counted from the top, and
    // from 60 to 140 down is as far from the middle.
    let mut t = Test::new();
    let page = vec![("x", n(100.0)), ("y", n(100.0)), ("width", n(200.0)), ("height", n(200.0)), ("radius", n(100.0))];
    let first = t.effect("core.polar", page.clone());
    let (image, _) = t.draw(&mut r, 0);
    assert_eq!([(100, 150), (100, 180), (100, 110), (100, 50), (50, 100)].map(|(x, y)| at(&image, x, y)[3]), [1.0, 0.0, 0.0, 0.0, 0.0]);
    // Unrolling it again gives the square back.
    let from = std::mem::replace(&mut t.drawing, first);
    t.effect("core.polar", [page, vec![("does", Value::text("Unroll"))]].concat());
    let (image, _) = t.draw(&mut r, 0);
    assert_eq!([(100, 100), (64, 64), (136, 136), (56, 100), (100, 146)].map(|(x, y)| at(&image, x, y)[3]), [1.0, 1.0, 1.0, 0.0, 0.0]);
    drop(from);
}

#[test]
fn a_picture_can_push_another_one() {
    let mut r = Renderer::new().unwrap();
    let mut t = Test::new();
    // Red, and no green: to the right and up.
    let map = t.square([-10.0, -10.0], 400.0, [1.0, 0.0, 0.0, 1.0]);
    let node = t.effect("core.displaceBy", vec![("amount", n(20.0))]);
    let edges = |t: &Test, r: &mut Renderer| {
        let image = t.draw(r, 0).0;
        [(70, 100), (150, 100), (100, 50), (100, 130)].map(|(x, y)| at(&image, x, y)[0])
    };
    t.act(|s| cmd::connect_value(s, &map, IMAGE, &node, MATTE));
    assert_eq!(edges(&t, &mut r), [0.0, 1.0, 1.0, 0.0]);
    // White moves everything down.
    t.act(|s| cmd::set_param(s, &node, "by", Value::text("Brightness")));
    t.act(|s| cmd::set_param(s, &node, "angle", n(90.0)));
    let wire = t.e.scene().wires.iter().find(|w| w.1.socket == MATTE).unwrap().0.clone();
    t.act(|s| cmd::disconnect(s, &wire));
    t.act(|s| cmd::remove_items(s, std::slice::from_ref(&map), false));
    let white = t.square([-10.0, -10.0], 400.0, [1.0; 4]);
    t.act(|s| cmd::connect_value(s, &white, IMAGE, &node, MATTE));
    let image = t.draw(&mut r, 0).0;
    assert_eq!([(100, 70), (100, 90), (100, 150)].map(|(x, y)| at(&image, x, y)[3]), [0.0, 1.0, 1.0]);
}

#[test]
fn draw_on_takes_the_strokes_over_from_the_stroke_node() {
    let mut r = Renderer::new().unwrap();
    let mut t = Test::new();
    let layer = t.drawing.clone();
    let point = |x: f32| StrokePoint { path: PathPoint { position: [x, 30.0], ..Default::default() }, width: 10.0 };
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [1.0, 0.0, 0.0, 1.0] };
    let stroke = Stroke { id: Id::new("s"), color, points: vec![point(20.0), point(180.0)], pencil: None, brush: vec![], extra: vec![] };
    t.act(|s| cmd::draw_stroke(s, &layer, 0, stroke, false));
    let row = |t: &Test, r: &mut Renderer, frame: i32| {
        let image = t.draw(r, frame).0;
        // The fill stays as it is.
        assert_eq!(at(&image, 100, 100)[3], 1.0);
        [30, 80, 120, 170].map(|x| at(&image, x, 30)[3])
    };
    assert_eq!(row(&t, &mut r, 0), [1.0; 4]);
    let group = t.e.scene().blocks[&t.e.scene().layers[&layer].blocks[0]].places.clone();
    let node = t.add(|s| cmd::add_part(s, &group, Node::new("core.drawOn"), true));
    assert_eq!(row(&t, &mut r, 0), [1.0; 4]);
    for (frame, end) in [(0, 0.0), (20, 100.0)] {
        t.act(|s| cmd::add_keys(s, &node, &[("end", end)], frame));
        t.act(|s| cmd::set_ease(s, &[(node.clone(), frame)], None, Ease::Sharp));
    }
    assert_eq!([0, 5, 10, 20].map(|f| row(&t, &mut r, f)), [[0.0; 4], [1.0, 0.0, 0.0, 0.0], [1.0, 1.0, 0.0, 0.0], [1.0; 4]]);
    // Without it, the Stroke node shows everything again.
    t.act(|s| cmd::remove_items(s, &[node], false));
    assert_eq!(row(&t, &mut r, 0), [1.0; 4]);
}
