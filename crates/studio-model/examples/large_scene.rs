//! Times common operations on a large scene:
//! `cargo run --release -p studio-model --example large_scene`
use std::time::Instant;
use studio_model::{commands as cmd, *};

fn main() {
    let mut e = Editor::new(Scene::new("Large", 1000));
    let mut blocks = vec![];
    let points = vec![StrokePoint { width: 1.234, path: PathPoint { position: [123.456, 789.012], ..Default::default() } }; 12];
    let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0, 0.0, 0.0, 1.0] };
    let start = Instant::now();
    let mut layer = Id::root();
    for _ in 0..20 {
        let (t, id) = cmd::add_layer(e.scene(), &Id::root(), "layer").unwrap();
        e.apply(t).unwrap();
        layer = id;
        for frame in 0..50 {
            let (t, block) = cmd::add_drawing(e.scene(), &layer, frame * 2).unwrap();
            e.apply(t).unwrap();
            let cel = e.scene().cel_at(&layer, frame * 2).unwrap().clone();
            let stroke = |_| Stroke { id: Id::new("s"), color: color.clone(), points: points.clone(), pencil: None, brush: vec![], extra: vec![] };
            let mut c = Cel::clone(&e.scene().cels[&cel]);
            c.art.as_mut().unwrap().strokes = (0..300).map(stroke).collect();
            e.apply(Transaction::new("art", vec![Edit::Cel(cel, Some(c.into()))])).unwrap();
            blocks.push(block);
        }
    }
    println!("build 1000 drawings, 300 strokes each: {:?}", start.elapsed());

    let time = |label: &str, n: u32, f: &mut dyn FnMut(u32)| {
        let start = Instant::now();
        (0..n).for_each(&mut *f);
        println!("{label}: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / n as f64);
    };
    let last = blocks.last().unwrap().clone();
    let drag = Id::new("drag");
    time("drag a block edge, per step", 100, &mut |i| {
        let t = cmd::resize_block(e.scene(), &last, 2 + i as i32).unwrap().merged(&drag);
        e.apply(t).unwrap();
    });
    time("draw a stroke", 100, &mut |_| {
        let s = Stroke { id: Id::new("s"), color: color.clone(), points: points.clone(), pencil: None, brush: vec![], extra: vec![] };
        let t = cmd::draw_stroke(e.scene(), &layer, 98, s, false).unwrap();
        e.apply(t).unwrap();
    });
    let dir = std::env::temp_dir().join(Id::new("studio-large").as_str());
    time("first save", 1, &mut |_| store::save_scene(&dir, e.scene(), None).unwrap());
    let saved = e.scene().clone();
    e.undo();
    time("save after one edit", 1, &mut |_| store::save_scene(&dir, e.scene(), Some(&saved)).unwrap());
    time("open", 1, &mut |_| drop(store::load_scene(&dir, &saved.info.id).unwrap()));
    std::fs::remove_dir_all(&dir).unwrap();
}
