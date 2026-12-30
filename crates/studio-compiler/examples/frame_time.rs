//! Times compiling one heavy frame: 20 drawings of 300 strokes each.
//! `cargo run --release -p studio-compiler --example frame_time`
use std::collections::BTreeMap;
use std::time::Instant;
use studio_compiler::{Compiler, Registry};
use studio_model::{commands as cmd, *};

fn main() {
    let mut e = Editor::new(Scene::new("Heavy", 24));
    for layer in 0..20 {
        let (t, id) = cmd::add_layer(e.scene(), &Id::root(), "layer").unwrap();
        e.apply(t).unwrap();
        e.apply(cmd::add_drawing(e.scene(), &id, 0).unwrap().0).unwrap();
        let cel = e.scene().cel_at(&id, 0).unwrap().clone();
        let mut c = Cel::clone(&e.scene().cels[&cel]);
        let point = |s: i32, i: i32| {
            let at = (s * 37 + layer * 11 + i * 8) as f32;
            let path = PathPoint { position: [at % 1900.0, at * 1.7 % 1000.0], handle_in: [-9.0, 4.0], handle_out: [9.0, -4.0] };
            StrokePoint { path, width: 3.0 }
        };
        let color = Color::Fixed { space: "linear-srgb".into(), rgba: [0.0, 0.0, 0.0, 1.0] };
        c.art.as_mut().unwrap().strokes = (0..300)
            .map(|s| Stroke { id: Id::new("s"), color: color.clone(), points: (0..12).map(|i| point(s, i)).collect(), pencil: None, brush: vec![], extra: vec![] })
            .collect();
        e.apply(Transaction::new("art", vec![Edit::Cel(cel, Some(c.into()))])).unwrap();
    }
    let mut compiler = Compiler::new(Registry::builtin());
    for label in ["first time", "again"] {
        let start = Instant::now();
        let frame = compiler.compile(e.scene(), &BTreeMap::new(), 0);
        println!("{label}: {:.2?} for {} curves in {} shapes", start.elapsed(), compiler.geometry().curves().len(), frame.shapes.len());
    }
}
