fn over_opacity(color: vec4f) -> vec4f {
    return vec4f(color.rgb * color.a, color.a);
}

// A source has no input_image. A choice arrives as its place in the list, from 0.
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    let away = p - params.middle;
    let angle = atan2(away.y, away.x) - radians(params.turn * ctx.time);
    let wave = sin(angle * round(params.rays));
    var mixed = step(0.0, wave);
    if (params.edge > 0.5) {
        mixed = 0.5 + 0.5 * wave;
    }
    return mix(over_opacity(params.dark), over_opacity(params.light), mixed);
}
