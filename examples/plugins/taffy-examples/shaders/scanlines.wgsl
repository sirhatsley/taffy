// Colors are linear light, multiplied by their opacity. Making one darker is
// therefore a multiplication of the first three numbers.
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    let color = input_image(p, ctx);
    let y = p.y + params.roll * ctx.time;
    let wave = 0.5 + 0.5 * cos(y / params.height * 6.2831853);
    return vec4f(color.rgb * (1.0 - params.strength * wave), color.a);
}
