//! Effects that come with the program. They only use what every plugin can use:
//! the public parts of [`node`](crate::node), and nothing private to the compiler.

mod blur;
mod boil;
mod color;
mod curve;
mod displace;
mod distort;
mod filter;
mod generate;
mod matte;
mod mesh;
mod simple;
mod transform;
mod warp;

use crate::NodeType;

pub fn all() -> Vec<Box<dyn NodeType>> {
    let mut all: Vec<Box<dyn NodeType>> =
        vec![Box::new(curve::CurveDeform), Box::new(mesh::MeshWarp), Box::new(displace::Displace), Box::new(boil::LineBoil), Box::new(blur::FastBlur)];
    all.extend(transform::all());
    all.extend(distort::all());
    all.extend(filter::all());
    all.extend(color::all());
    all.extend(matte::all());
    all.extend(generate::all());
    all
}

/// Reads a list of numbers that a node saved.
fn numbers(value: Option<&studio_model::json::Value>) -> Vec<f32> {
    value.and_then(|v| v.as_array().ok()).map_or(vec![], |all| all.iter().filter_map(|n| n.as_float().ok()).collect())
}

fn saved(numbers: impl IntoIterator<Item = f32>) -> studio_model::json::Value {
    studio_model::json::Value::Array(numbers.into_iter().map(studio_model::json::Value::float).collect())
}
