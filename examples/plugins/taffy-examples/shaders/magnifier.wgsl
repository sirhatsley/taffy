// To show something elsewhere, ask the input for another point than p.
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    let away = p - params.middle;
    if (length(away) > params.radius) {
        return input_image(p, ctx);
    }
    return input_image(params.middle + away / params.zoom, ctx);
}
