// Everything a frame needs apart from the node code. Names starting with
// `studio_` are private to the compiler.

struct Ctx {
    // Frames since the start of the scene.
    time: f32,
    // The size of a pixel in scene units.
    footprint: f32,
    // For `random`.
    pixel: u32,
    sample: u32,
    // How far the texture of brushes is moved, in bumps of their grain. A node can
    // add to this before it passes it to its input, as Line boil does.
    grain: vec2f,
}

// A list of numbers that a node worked out for this frame.
struct Numbers { first: u32, count: u32 }

// Lists of shapes to pass to `shapes_color`. For each one, front to back,
// `studio_params` has where its grid and its first shape are.
struct Shapes { first: u32, count: u32 }

// A picture from a file, to pass to `picture_at`. `studio_params` has where each
// piece of it is, from `first`. Without a picture, its size is 0.
struct Picture { first: u32, width: u32, height: u32 }

struct studio_Frame {
    origin: vec2f,
    pixel_size: f32,
    time: f32,
    size: vec2u,
    // The width and height of a tile in pixels.
    tile_size: u32,
    // Samples already in the output, and how many to add.
    first_sample: u32,
    samples: u32,
    // The first pixel to draw. Large images are drawn in parts.
    start: vec2u,
}
// A layer from another frame has a color and an opacity in `tint`, and else 0.
struct studio_Layer { program: u32, slot: u32, tint: u32 }
struct studio_Shape {
    color: vec4f,
    kind: u32,
    first: u32,
    // Half the width of a pencil stroke.
    radius: f32,
    // How many curves it has.
    count: u32,
}

@group(0) @binding(0) var<uniform> studio_frame: studio_Frame;
@group(0) @binding(1) var<storage, read> studio_layers: array<studio_Layer>;
@group(0) @binding(2) var<storage, read> studio_slots: array<u32>;
@group(0) @binding(3) var<storage, read> studio_params: array<u32>;
@group(0) @binding(4) var<storage, read> studio_shapes: array<studio_Shape>;
@group(0) @binding(5) var<storage, read> studio_curves: array<vec4f>;
// Which layers touch each tile. See `Frame::tiles`.
@group(0) @binding(6) var<storage, read> studio_tiles: array<u32>;
// Which curves are where. See `grid.rs`.
@group(0) @binding(7) var<storage, read> studio_grids: array<u32>;
// The sum of all samples so far, as premultiplied linear color.
@group(0) @binding(8) var<storage, read_write> studio_output: array<vec4f>;

// Pieces of pictures, with colors that aren't multiplied by alpha.
@group(0) @binding(9) var studio_pictures: texture_2d_array<f32>;

const studio_opaque = 0.9999;

fn studio_over(front: vec4f, back: vec4f) -> vec4f {
    return front + (1.0 - front.a) * back;
}

// Counts how often a shape's curves cross a ray from `p` towards +x. `start`
// is the count for the whole cell, and the curves near `p` are listed from `at`.
fn studio_in_fill(first: u32, at: u32, count: u32, start: i32, p: vec2f) -> bool {
    var winding = start;
    for (var n = at; n < at + count; n++) {
        let near = studio_grids[n];
        let i = first + (near >> 2u);
        let c = studio_curves[2u * i] - p.xyxy;
        let d = studio_curves[2u * i + 1u].xy - p;
        // Each curve only rises or only falls, so it crosses at most once.
        let above = c.y > 0.0;
        let end_above = d.y > 0.0;
        // Where an unlisted curve further right takes over from this one.
        if ((near & 1u) != 0u && above) { winding -= 1; }
        if ((near & 2u) != 0u && end_above) { winding += 1; }
        if (above == end_above) { continue; }
        let b = c.y - c.w;
        let root = sqrt(max(b * b - (c.y - 2.0 * c.w + d.y) * c.y, 0.0));
        let divisor = b + select(-root, root, above);
        var t = 0.0;
        if (divisor != 0.0) { t = clamp(c.y / divisor, 0.0, 1.0); }
        let x = mix(mix(c.x, c.z, t), mix(c.z, d.x, t), t);
        if (x > 0.0) { winding += select(-1, 1, above); }
    }
    return winding != 0;
}

// A stroke is the area covered by a round brush whose size changes evenly along
// each curve.
fn studio_in_stroke(first: u32, at: u32, count: u32, p: vec2f) -> bool {
    for (var n = at; n < at + count; n++) {
        let i = first + (studio_grids[n] >> 2u);
        let c = studio_curves[2u * i];
        let e = studio_curves[2u * i + 1u];
        let radius = max(e.z, e.w);
        let low = min(min(c.xy, c.zw), e.xy) - radius;
        let high = max(max(c.xy, c.zw), e.xy) + radius;
        if (any(p < low) || any(p > high)) { continue; }

        // The curve relative to p is a + 2bt + ct^2.
        let a = c.xy - p;
        let b = c.zw - c.xy;
        let k = e.xy - 2.0 * c.zw + c.xy;
        let grow = e.w - e.z;
        // Look for the brush position that reaches furthest past p. Start from
        // the best of a few, then refine with Newton's method.
        var t = 0.0;
        var best = length(a) - e.z;
        for (var s = 1u; s <= 4u; s++) {
            let u = f32(s) * 0.25;
            let gap = length(a + u * (2.0 * b + u * k)) - (e.z + u * grow);
            if (gap < best) { best = gap; t = u; }
        }
        if (best <= 0.0) { return true; }
        for (var s = 0u; s < 5u; s++) {
            let q = a + t * (2.0 * b + t * k);
            let v = 2.0 * (b + t * k);
            let speed = dot(v, v);
            // Shorter steps where Newton's method could overshoot.
            let divisor = max(speed + 2.0 * dot(q, k) - grow * grow, 0.25 * speed);
            if (divisor > 0.0) { t = clamp(t - (dot(q, v) - grow * length(q)) / divisor, 0.0, 1.0); }
        }
        let q = a + t * (2.0 * b + t * k);
        if (length(q) <= e.z + t * grow) { return true; }
    }
    return false;
}

// The opacity of a pencil stroke at a point. Its curves have an opacity at each
// end, and where the stroke covers a point more than once the strongest counts.
fn studio_in_pencil(first: u32, at: u32, count: u32, radius: f32, p: vec2f) -> f32 {
    var strongest = 0.0;
    for (var n = at; n < at + count; n++) {
        let i = first + (studio_grids[n] >> 2u);
        let c = studio_curves[2u * i];
        let e = studio_curves[2u * i + 1u];
        let low = min(min(c.xy, c.zw), e.xy) - radius;
        let high = max(max(c.xy, c.zw), e.xy) + radius;
        if (max(e.z, e.w) <= strongest || any(p < low) || any(p > high)) { continue; }
        // The nearest place, found as in `studio_in_stroke`.
        let a = c.xy - p;
        let b = c.zw - c.xy;
        let k = e.xy - 2.0 * c.zw + c.xy;
        var t = 0.0;
        var best = dot(a, a);
        for (var s = 1u; s <= 4u; s++) {
            let u = f32(s) * 0.25;
            let q = a + u * (2.0 * b + u * k);
            if (dot(q, q) < best) { best = dot(q, q); t = u; }
        }
        for (var s = 0u; s < 5u; s++) {
            let q = a + t * (2.0 * b + t * k);
            let v = 2.0 * (b + t * k);
            let speed = dot(v, v);
            let divisor = max(speed + 2.0 * dot(q, k), 0.25 * speed);
            if (divisor > 0.0) { t = clamp(t - dot(q, v) / divisor, 0.0, 1.0); }
        }
        let q = a + t * (2.0 * b + t * k);
        if (length(q) <= radius) { strongest = max(strongest, mix(e.z, e.w, t)); }
    }
    return min(strongest, 1.0);
}

// How high a surface is at a place, from 0 to 1. The kinds are in `ink.rs`, which
// has the same calculations as everything from here to `studio_brush_color`.
fn studio_bumps(p: vec2f, seed: u32) -> f32 {
    return clamp((noise_at(p, seed) - 0.5) * 1.7 + 0.5, 0.0, 1.0);
}
fn studio_surface(kind: u32, q: vec2f) -> f32 {
    // Most are two layers of noise. They are only worked out in one place, since
    // drivers copy this function to wherever it is used.
    const turn = 6.2831853;
    let turned = vec2f(q.x + q.y, q.y - q.x) * 0.7071068;
    var coarse = vec2f(1.0);
    var fine = vec2f(1.0);
    var share = 0.5;
    var warp = 0.0;
    switch kind {
        case 1u: { fine = vec2f(2.3); share = 0.35; }
        case 2u: { fine = vec2f(0.8); share = 0.4; }
        case 3u: { coarse = vec2f(0.4); fine = vec2f(2.2); share = 0.55; }
        case 4u: {
            let r = random_at(q, 16u);
            return min(length(fract(q) - 0.25 - 0.5 * r) * (1.3 + 3.0 * fract(16.0 * (r.x + r.y))), 1.0);
        }
        case 5u: { coarse = vec2f(0.16, 1.6); fine = vec2f(0.4, 4.0); share = 0.2; }
        case 6u: { return 0.5 + 0.25 * (cos(turn * turned.x) + cos(turn * turned.y)); }
        case 7u: { return 0.5 + 0.5 * cos(turn * turned.x); }
        case 8u: { return 0.5 + 0.5 * max(cos(turn * turned.x), cos(turn * turned.y)); }
        case 9u: { coarse = vec2f(0.12, 1.0); fine = vec2f(0.3, 2.7); share = 0.4; }
        default: { fine = vec2f(0.5); share = 1.0; warp = 1.0; }
    }
    var a = studio_bumps(q * coarse, 11u);
    let b = studio_bumps(q * fine + vec2f(warp * a, 0.0), 12u);
    if (kind == 2u) {
        // Threads that go over and under each other.
        let cell = floor(q);
        a = sin(3.14159265 * fract(select(q.x, q.y, fract((cell.x + cell.y) * 0.5) > 0.25)));
    }
    let height = mix(a, b, share);
    return select(height, 1.0 - abs(2.0 * height - 1.0), kind == 10u);
}
// How much paint stays on a surface.
fn studio_grain(height: f32, depth: f32, contrast: f32, press: f32) -> f32 {
    let soft = 0.02 + 0.4 * (1.0 - contrast);
    let lost = depth * (1.0 - 0.45 * press) * (1.0 + soft) - soft;
    return smoothstep(lost - soft, lost + soft, height);
}
// Whether there is a hair of the brush `across` the line, from 0 to 1.
fn studio_bristle(brush: vec4f, across: f32, along: f32, press: f32) -> f32 {
    let hair = clamp(floor(across * brush.x), 0.0, brush.x - 1.0);
    // With small gaps, most hairs stick together.
    let r = random_at(vec2f(hair, brush.w), 23u).x;
    var wide = 1.0 - brush.y * (r * r * (1.0 - brush.y * brush.y) + brush.y * brush.y);
    if (brush.z > 0.0) {
        let paint = 0.6 * studio_bumps(vec2f(along * 0.35, hair * 7.31 + brush.w), 24u) + 0.4 * studio_bumps(vec2f(along * 1.3, hair * 3.17 + brush.w), 25u);
        let least = brush.z * (0.85 - 0.35 * press);
        wide *= smoothstep(least - 0.04, least + 0.12, paint);
    }
    return f32(abs(fract(across * brush.x) - 0.5) <= 0.5 * wide);
}
// Turns the hue by a part of a turn, and makes a color lighter or darker.
fn studio_varied(color: vec4f, hue: f32, light: f32) -> vec4f {
    var c = color.rgb;
    if (hue != 0.0) {
        let s = 0.57735027 * sin(hue * 6.2831853);
        let k = cos(hue * 6.2831853);
        c = max(c * k + (c.zxy - c.yzx) * s + (c.x + c.y + c.z) / 3.0 * (1.0 - k), vec3f(0.0));
    }
    return vec4f(select(c * (1.0 + light), c + (color.a - c) * light * light, light > 0.0), color.a);
}
// Whether a point is inside of a stamp, whose curves start at `first`.
fn studio_in_tip(first: u32, count: u32, p: vec2f) -> bool {
    var winding = 0;
    for (var i = first; i < first + count; i++) {
        let c = studio_curves[2u * i] - p.xyxy;
        let d = studio_curves[2u * i + 1u].xy - p;
        let above = c.y > 0.0;
        if (above == (d.y > 0.0)) { continue; }
        let b = c.y - c.w;
        let root = sqrt(max(b * b - (c.y - 2.0 * c.w + d.y) * c.y, 0.0));
        let divisor = b + select(-root, root, above);
        var t = 0.0;
        if (divisor != 0.0) { t = clamp(c.y / divisor, 0.0, 1.0); }
        if (mix(mix(c.x, c.z, t), mix(c.z, d.x, t), t) > 0.0) { winding += select(-1, 1, above); }
    }
    return winding != 0;
}

// The color of a stroke that has a brush. `ink.rs` tells what is in its rows.
fn studio_brush_color(shape: studio_Shape, at: u32, count: u32, p: vec2f, moved: vec2f) -> vec4f {
    let more = shape.first + shape.count;
    let head = 2u * (more + shape.count);
    let nib = studio_curves[head];
    let edge = studio_curves[head + 1u];
    let grain = studio_curves[head + 2u];
    let hairs = studio_curves[head + 3u];
    let mixed = studio_curves[head + 4u];
    let last = studio_curves[head + 5u];
    let soft = edge.x;
    let rough = edge.y;
    let wet = edge.w;
    let own = last.w;
    let kind = u32(grain.x);
    var high = 1.0;
    if (kind > 0u && kind != 9u || kind == 9u && nib.w > 0.0) { high = studio_surface(kind, p * grain.y + hairs.xy + moved); }
    let bump = p * edge.z + vec2f(own, -own) + moved;
    var ragged = 0.5;
    if (rough > 0.0) { ragged = noise_at(bump, 26u); }

    if (nib.w == 0.0) {
        let start = studio_curves[head + 6u];
        let end = studio_curves[head + 7u];
        let flat_ends = studio_curves[head + 8u];
        ragged = 1.0 - 0.7 * rough * clamp((ragged - 0.5) * 1.7 + 0.5, 0.0, 1.0);
        let turned = mat2x2f(nib.x, nib.y, nib.y, nib.z);
        let directed = hairs.z > 0.0 || kind == 9u;
        var strongest = 0.0;
        var inside = 1.0;
        // How far along and across the line it is there, and the pressure.
        var nearest = vec4f(0.0, 0.0, 1.0, 2.0);
        var thick = 1.0;
        for (var n = at; n < at + count; n++) {
            let i = studio_grids[n] >> 2u;
            let c = studio_curves[2u * (shape.first + i)];
            let e = studio_curves[2u * (shape.first + i) + 1u];
            let most = max(e.z, e.w);
            let low = min(min(c.xy, c.zw), e.xy) - most;
            let top = max(max(c.xy, c.zw), e.xy) + most;
            if (any(p < low) || any(p > top)) { continue; }
            // As in `studio_in_stroke`, but where a flat nib is round.
            let a = turned * (c.xy - p);
            let b = turned * (c.zw - c.xy);
            let k = turned * (e.xy - 2.0 * c.zw + c.xy);
            let grow = e.w - e.z;
            var t = 0.0;
            var best = length(a) - e.z;
            for (var s = 1u; s <= 4u; s++) {
                let u = f32(s) * 0.25;
                let gap = length(a + u * (2.0 * b + u * k)) - (e.z + u * grow);
                if (gap < best) { best = gap; t = u; }
            }
            for (var s = 0u; s < 5u; s++) {
                let q = a + t * (2.0 * b + t * k);
                let v = 2.0 * (b + t * k);
                let speed = dot(v, v);
                let divisor = max(speed + 2.0 * dot(q, k) - grow * grow, 0.25 * speed);
                if (divisor > 0.0) { t = clamp(t - (dot(q, v) - grow * length(q)) / divisor, 0.0, 1.0); }
            }
            let q = a + t * (2.0 * b + t * k);
            let radius = e.z + t * grow;
            if (radius <= 0.0 || length(q) > radius * ragged) { continue; }
            let m = studio_curves[2u * (more + i)];
            let o = studio_curves[2u * (more + i) + 1u];
            let along = mix(m.x, m.y, t);
            if (along < flat_ends.x && dot(p - start.xy, start.zw) < 0.0) { continue; }
            if (along > flat_ends.y && dot(p - end.xy, end.zw) > 0.0) { continue; }
            let away = length(q) / (radius * ragged);
            let press = mix(o.x, o.y, t);
            inside = min(inside, away);
            var strong = mix(m.z, m.w, t);
            if (soft > 0.0) { strong *= 1.0 - smoothstep(1.0 - soft, 1.0, away); }
            let v = b + t * k;
            let fast = max(length(v), 1e-9);
            // Hairs and streaks go on straight at the ends.
            let across = (v.x * q.y - v.y * q.x) / fast;
            let place = along - dot(v, q) / fast / last.z;
            // Those have to follow the nearest part of the line, or the ends of its
            // curves would show. Everything else is as strong as it gets.
            if (directed) {
                if (away < nearest.w) {
                    nearest = vec4f(place, across, press, away);
                    thick = radius;
                    strongest = strong;
                }
                continue;
            }
            if (kind > 0u) { strong *= studio_grain(high, grain.z, grain.w, press); }
            strongest = max(strongest, strong);
        }
        if (strongest <= 0.0) { return vec4f(0.0); }
        if (directed) {
            if (hairs.z > 0.0) { strongest *= studio_bristle(vec4f(hairs.zw, mixed.x, own), 0.5 + 0.5 * nearest.y / thick, nearest.x + moved.x, nearest.z); }
            if (kind == 9u) { high = studio_surface(kind, vec2f(nearest.x * last.z * grain.y, nearest.y * grain.y + own) + moved); }
            if (kind > 0u) { strongest *= studio_grain(high, grain.z, grain.w, nearest.z); }
        }
        if (wet > 0.0) { strongest *= 1.0 - 0.75 * wet * (1.0 - smoothstep(0.55, 1.0, inside)); }
        return min(strongest, 1.0) * mixed.w * studio_varied(shape.color, mixed.y, mixed.z);
    }

    var push = vec2f(0.0);
    if (rough > 0.0) { push = 1.6 * rough * (vec2f(ragged, noise_at(bump + vec2f(31.7, 0.0), 27u)) - 0.5); }
    let tip = more + shape.count + 5u;
    let tip_count = u32(last.y);
    var sum = vec4f(0.0);
    var unit = vec4f(0.0);
    var most = 0.0;
    for (var n = at; n < at + count; n++) {
        let i = studio_grids[n] >> 2u;
        let c = studio_curves[2u * (shape.first + i)].xy;
        let reach = studio_curves[2u * (shape.first + i) + 1u].z;
        let d = p - c;
        if (any(abs(d) > vec2f(reach))) { continue; }
        let m = studio_curves[2u * (more + i)];
        let o = studio_curves[2u * (more + i) + 1u];
        let l = vec2f(dot(m.xy, d), dot(m.zw, d)) * (1.0 + 0.5 * rough) + push;
        var strong = o.x;
        if (tip_count == 0u) {
            let away = length(l);
            if (away > 1.0) { continue; }
            if (soft > 0.0) { strong *= 1.0 - smoothstep(1.0 - soft, 1.0, away); }
            if (wet > 0.0) { strong *= 1.0 - 0.75 * wet * (1.0 - smoothstep(0.55, 1.0, away)); }
        } else if (!studio_in_tip(tip, tip_count, l)) { continue; }
        if (kind > 0u) { strong *= studio_grain(high, grain.z, grain.w, o.y); }
        let color = studio_varied(shape.color, o.z, o.w);
        if (last.x > 0.0) {
            sum = studio_over(strong * color, sum);
        } else {
            // The later one covers the earlier, but it doesn't get any stronger.
            unit = select(color, mix(unit, color, strong), most > 0.0);
            most = max(most, strong);
        }
    }
    return mixed.w * select(most * unit, sum, last.x > 0.0);
}

// Where the list of what is near a point starts and ends, in one drawing's grid.
fn studio_look_up(grid: u32, p: vec2f) -> vec2u {
    let corner = vec2f(bitcast<f32>(studio_grids[grid]), bitcast<f32>(studio_grids[grid + 1u]));
    let place = floor((p - corner) * bitcast<f32>(studio_grids[grid + 2u]));
    let size = vec2u(studio_grids[grid + 3u], studio_grids[grid + 4u]);
    if (!(all(place >= vec2f(0.0)) && all(place < vec2f(size)))) { return vec2u(0u); }
    let cell = vec2u(place);
    let list = grid + 5u + cell.y * size.x + cell.x;
    return grid + vec2u(studio_grids[list], studio_grids[list + 1u]);
}

// `shapes_color` draws everything. Drivers copy it into every program, so nodes
// that only have one kind of shape use one of the others, which are much smaller.
// The color of some lists of shapes of any kind at a point.
fn shapes_color(shapes: Shapes, p: vec2f) -> vec4f {
    var color = vec4f(0.0);
    for (var i = 0u; i < shapes.count; i++) {
        let grid = studio_params[shapes.first + 2u * i];
        let first = studio_params[shapes.first + 2u * i + 1u];
        let list = studio_look_up(grid, p);
        var at = list.x;
        while (at < list.y) {
            let shape = studio_shapes[first + studio_grids[at]];
            let count = studio_grids[at + 1u];
            switch shape.kind {
                case 0u: { color = studio_over(color, f32(studio_in_fill(shape.first, at + 3u, count, bitcast<i32>(studio_grids[at + 2u]), p)) * shape.color); }
                case 1u: { color = studio_over(color, f32(studio_in_stroke(shape.first, at + 3u, count, p)) * shape.color); }
                case 2u: { color = studio_over(color, studio_in_pencil(shape.first, at + 3u, count, shape.radius, p) * shape.color); }
                default: { color = studio_over(color, studio_brush_color(shape, at + 3u, count, p, vec2f(0.0))); }
            }
            at += 3u + count;
            if (color.a >= studio_opaque) { return color; }
        }
    }
    return color;
}

// The color of some lists of strokes, with and without brushes, at a point.
fn strokes_color(shapes: Shapes, p: vec2f, ctx: Ctx) -> vec4f {
    var color = vec4f(0.0);
    for (var i = 0u; i < shapes.count; i++) {
        let grid = studio_params[shapes.first + 2u * i];
        let first = studio_params[shapes.first + 2u * i + 1u];
        let list = studio_look_up(grid, p);
        var at = list.x;
        while (at < list.y) {
            let shape = studio_shapes[first + studio_grids[at]];
            let count = studio_grids[at + 1u];
            if (shape.kind == 3u) {
                color = studio_over(color, studio_brush_color(shape, at + 3u, count, p, ctx.grain));
            } else {
                color = studio_over(color, f32(studio_in_stroke(shape.first, at + 3u, count, p)) * shape.color);
            }
            at += 3u + count;
            if (color.a >= studio_opaque) { return color; }
        }
    }
    return color;
}

// The color of some lists of fills at a point.
fn fills_color(shapes: Shapes, p: vec2f) -> vec4f {
    var color = vec4f(0.0);
    for (var i = 0u; i < shapes.count; i++) {
        let grid = studio_params[shapes.first + 2u * i];
        let first = studio_params[shapes.first + 2u * i + 1u];
        let list = studio_look_up(grid, p);
        var at = list.x;
        while (at < list.y) {
            let shape = studio_shapes[first + studio_grids[at]];
            let count = studio_grids[at + 1u];
            color = studio_over(color, f32(studio_in_fill(shape.first, at + 3u, count, bitcast<i32>(studio_grids[at + 2u]), p)) * shape.color);
            at += 3u + count;
            if (color.a >= studio_opaque) { return color; }
        }
    }
    return color;
}

// The color of some lists of pencil strokes at a point.
fn pencils_color(shapes: Shapes, p: vec2f) -> vec4f {
    var color = vec4f(0.0);
    for (var i = 0u; i < shapes.count; i++) {
        let grid = studio_params[shapes.first + 2u * i];
        let first = studio_params[shapes.first + 2u * i + 1u];
        let list = studio_look_up(grid, p);
        var at = list.x;
        while (at < list.y) {
            let shape = studio_shapes[first + studio_grids[at]];
            let count = studio_grids[at + 1u];
            color = studio_over(color, studio_in_pencil(shape.first, at + 3u, count, shape.radius, p) * shape.color);
            at += 3u + count;
            if (color.a >= studio_opaque) { return color; }
        }
    }
    return color;
}

// The number at a place in a list, counted from 0.
fn number_at(list: Numbers, i: u32) -> f32 {
    return bitcast<f32>(studio_params[list.first + i]);
}
// The same for a list of points, where each takes two numbers.
fn point_at(list: Numbers, i: u32) -> vec2f {
    return vec2f(number_at(list, 2u * i), number_at(list, 2u * i + 1u));
}

// The color of a picture at a place in it, in pixels from its top left corner.
// Outside, there is nothing. With `blend`, colors go over into each other between
// the middles of pixels.
fn picture_at(picture: Picture, at: vec2f, blend: bool) -> vec4f {
    if (!(all(at >= vec2f(0.0)) && all(at < vec2f(f32(picture.width), f32(picture.height))))) { return vec4f(0.0); }
    if (!blend) { return studio_pixel(picture, vec2i(at)); }
    let corner = floor(at - 0.5);
    let t = at - 0.5 - corner;
    let p = vec2i(corner);
    let top = mix(studio_pixel(picture, p), studio_pixel(picture, p + vec2i(1, 0)), t.x);
    let bottom = mix(studio_pixel(picture, p + vec2i(0, 1)), studio_pixel(picture, p + vec2i(1, 1)), t.x);
    return mix(top, bottom, t.y);
}
fn studio_pixel(picture: Picture, at: vec2i) -> vec4f {
    let p = vec2u(clamp(at, vec2i(0), vec2i(i32(picture.width), i32(picture.height)) - 1));
    // Pictures are cut into squares of 256 pixels. For each, there is its layer,
    // and its row and column there.
    let piece = p / 256u;
    let place = studio_params[picture.first + piece.y * ((picture.width + 255u) / 256u) + piece.x];
    let corner = vec2u(place & 0xffu, (place >> 8u) & 0xffu) * 256u;
    let color = textureLoad(studio_pictures, vec2i(corner + p % 256u), i32(place >> 16u), 0);
    return vec4f(color.rgb * color.a, color.a);
}

// Two numbers from 0 to 1. They differ for each pixel, sample and `n`, and are
// the same every time a frame is drawn. The samples of a pixel are spread
// evenly, so an average over them settles quickly.
fn random(ctx: Ctx, n: u32) -> vec2f {
    let shift = studio_hash(vec2u(ctx.pixel, n + 7u));
    return fract(shift + f32(ctx.sample) * vec2f(0.8191725134, 0.6710436067));
}

// A color as the numbers that a screen gets, and back. Changes such as contrast
// look even to the eye on those.
fn to_display(color: vec3f) -> vec3f {
    let c = max(color, vec3f(0.0));
    return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3f(0.0031308));
}
fn from_display(color: vec3f) -> vec3f {
    let c = max(color, vec3f(0.0));
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}
fn luminance(color: vec3f) -> f32 {
    return dot(color, vec3f(0.2126, 0.7152, 0.0722));
}

// Smooth noise from 0 to 1, with about one bump in each square of size 1.
fn noise_at(p: vec2f, seed: u32) -> f32 {
    let corner = floor(p);
    let t = p - corner;
    let s = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let at = vec2i(corner);
    let a = studio_lattice(at, seed, t);
    let b = studio_lattice(at + vec2i(1, 0), seed, t - vec2f(1.0, 0.0));
    let c = studio_lattice(at + vec2i(0, 1), seed, t - vec2f(0.0, 1.0));
    let d = studio_lattice(at + vec2i(1, 1), seed, t - vec2f(1.0, 1.0));
    return clamp(0.5 + 0.7071 * mix(mix(a, b, s.x), mix(c, d, s.x), s.y), 0.0, 1.0);
}
// Two numbers from 0 to 1 that belong to a cell of a pattern, given by whole
// numbers. The same cell and seed always give the same ones.
fn random_at(cell: vec2f, seed: u32) -> vec2f {
    let at = vec2i(floor(cell));
    return studio_hash(vec2u(bitcast<u32>(at.x) + seed * 7919u, bitcast<u32>(at.y) + seed * 104729u));
}
fn studio_lattice(at: vec2i, seed: u32, away: vec2f) -> f32 {
    let angle = 6.2831853 * studio_hash(vec2u(bitcast<u32>(at.x) + seed * 7919u, bitcast<u32>(at.y))).x;
    return dot(vec2f(cos(angle), sin(angle)), away);
}

fn studio_hash(value: vec2u) -> vec2f {
    var h = value * 1664525u + 1013904223u;
    h.x += h.y * 1664525u;
    h.y += h.x * 1664525u;
    h ^= h >> vec2u(16u);
    h.x += h.y * 1664525u;
    h.y += h.x * 1664525u;
    h ^= h >> vec2u(16u);
    return vec2f(h >> vec2u(8u)) / 16777216.0;
}

// The color of a layer from another frame. Dark parts get the color of the
// tint, and light parts stay lighter, so that the drawing can still be read.
fn studio_tinted(color: vec4f, tint: u32) -> vec4f {
    let to = unpack4x8unorm(tint);
    let light = 0.8 * clamp(dot(color.rgb, vec3f(0.2126, 0.7152, 0.0722)), 0.0, color.a);
    return to.a * vec4f(to.rgb * color.a + (1.0 - to.rgb) * light, color.a);
}

@compute @workgroup_size(8, 8)
fn studio_main(@builtin(global_invocation_id) invocation: vec3u) {
    let id = invocation.xy + studio_frame.start;
    if (any(id >= studio_frame.size)) { return; }
    let tile = id / studio_frame.tile_size;
    let tile_index = tile.y * ((studio_frame.size.x - 1u) / studio_frame.tile_size + 1u) + tile.x;
    let first = studio_tiles[tile_index];
    let end = studio_tiles[tile_index + 1u];
    let shift = studio_hash(id);
    let at = id.y * studio_frame.size.x + id.x;
    // Samples are added one by one, so the result doesn't depend on how they
    // are divided into passes.
    var sum = vec4f(0.0);
    if (studio_frame.first_sample > 0u) { sum = studio_output[at]; }
    for (var s = 0u; s < studio_frame.samples; s++) {
        // An evenly spread sequence, shifted differently for each pixel.
        let n = f32(studio_frame.first_sample + s);
        let ctx = Ctx(studio_frame.time, studio_frame.pixel_size, at, studio_frame.first_sample + s, vec2f(0.0));
        let jitter = fract(shift + n * vec2f(0.7548776662, 0.5698402910));
        let p = studio_frame.origin + (vec2f(id) + jitter) * studio_frame.pixel_size;
        var color = vec4f(0.0);
        for (var i = first; i < end && color.a < studio_opaque; i++) {
            let layer = studio_layers[studio_tiles[i]];
            var next = studio_program(layer.program, layer.slot, p, ctx);
            if (layer.tint != 0u) { next = studio_tinted(next, layer.tint); }
            color = studio_over(color, next);
        }
        sum += color;
    }
    studio_output[at] = sum;
}
