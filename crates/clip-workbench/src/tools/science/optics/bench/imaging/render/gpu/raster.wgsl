// Destination coordinates are pixel boundaries. Each source pixel deposits
// the exact clipped area of its mapped footprint, preserving signed light.
struct Cell {
    bounds: vec4<u32>,
    // Object grid origin and scale. geometry = layer start, depth count, slide count, inverse span bits.
    grid: vec4<f32>,
    geometry: vec4<u32>,
}

struct Layer {
    positions: array<vec4<f32>, 4>, // x, y, validity, padding
    weights: array<vec4<f32>, 4>,
}

struct Params {
    size: vec2<u32>,
    tiles: u32,
    columns: u32,
    replica: u32,
    mode: u32,
    padding2: vec2<u32>,
}

@group(0) @binding(0) var<storage, read> cells: array<Cell>;
@group(0) @binding(1) var<storage, read> tiles: array<vec2<u32>>;
@group(0) @binding(2) var<storage, read> source: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> plate: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read_write> statistics: array<atomic<u32>>;
@group(0) @binding(5) var<uniform> params: Params;
@group(0) @binding(6) var<storage, read> layers: array<Layer>;
@group(0) @binding(7) var<storage, read> auxiliary: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read> directions: array<vec4<u32>>;

const STATS_WORDS = 257u;
const UNION = 1u;
const REDUCE = 2u;
const ANGULAR = 4u;

var<workgroup> covered: array<f32, 64>;

fn cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

fn interpolate(values: array<vec4<f32>, 4>, t: vec2<f32>) -> vec4<f32> {
    let top = values[0] + (values[1] - values[0]) * t.x;
    let bottom = values[3] + (values[2] - values[3]) * t.x;
    return top + (bottom - top) * t.y;
}

// WGSL storage atomics operate on integers. Add floating-point intensity
// through compare/exchange so negative Stokes contributions are preserved.
fn add_light(p: vec2<u32>, energy: f32) {
    if energy == 0.0 {
        return;
    }
    let k = (params.replica * params.size.y + p.y) * params.size.x + p.x;
    var bits = atomicLoad(&plate[k]);
    loop {
        let updated = bitcast<u32>(bitcast<f32>(bits) + energy);
        let result = atomicCompareExchangeWeak(&plate[k], bits, updated);
        if result.exchanged {
            break;
        }
        bits = result.old_value;
    }
}

struct Polygon {
    vertices: array<vec2<f32>, 8>,
    count: u32,
}

fn clip(poly: Polygon, axis: u32, boundary: f32, upper: bool) -> Polygon {
    var out: Polygon;
    if poly.count == 0u {
        return out;
    }
    var prev = poly.vertices[poly.count - 1u];
    var prev_in = (prev[axis] >= boundary) == upper;
    for (var j = 0u; j < poly.count; j++) {
        let p = poly.vertices[j];
        let inside = (p[axis] >= boundary) == upper;
        if prev_in != inside && out.count < 8u {
            let t = clamp((boundary - prev[axis]) / (p[axis] - prev[axis]), 0.0, 1.0);
            out.vertices[out.count] = mix(prev, p, t);
            out.vertices[out.count][axis] = boundary;
            out.count++;
        }
        if inside && out.count < 8u {
            out.vertices[out.count] = p;
            out.count++;
        }
        prev = p;
        prev_in = inside;
    }
    return out;
}

fn area(poly: Polygon) -> f32 {
    var sum = 0.0;
    for (var j = 2u; j < poly.count; j++) {
        sum += cross2(poly.vertices[j - 1u] - poly.vertices[0], poly.vertices[j] - poly.vertices[0]);
    }
    return abs(sum) * 0.5;
}

fn strip(poly: Polygon, axis: u32, pixel: f32) -> Polygon {
    return clip(clip(poly, axis, pixel, true), axis, pixel + 1.0, false);
}

fn point_sample(center: vec2<f32>, flux: f32) {
    if any(center <= vec2(-1.0)) || any(center >= vec2<f32>(params.size)) {
        return;
    }
    let base = vec2<i32>(floor(center));
    let t = fract(center);
    for (var y = 0; y < 2; y++) {
        for (var x = 0; x < 2; x++) {
            let p = base + vec2(x, y);
            if all(p >= vec2(0)) && all(p < vec2<i32>(params.size)) {
                let w = select(1.0 - t, t, vec2(x, y) == vec2(1));
                add_light(vec2<u32>(p), flux * w.x * w.y);
            }
        }
    }
}

fn deposit(q: array<vec2<f32>, 4>, center: vec2<f32>, flux: f32) {
    if flux == 0.0 {
        return;
    }
    let lo = min(min(q[0], q[1]), min(q[2], q[3]));
    let hi = max(max(q[0], q[1]), max(q[2], q[3]));
    let size = vec2<f32>(params.size);
    let start = vec2<u32>(clamp(floor(lo), vec2(0.0), size));
    let end = vec2<u32>(clamp(ceil(hi), vec2(0.0), size));
    var a: Polygon;
    var b: Polygon;
    a.count = 4u;
    var positive = false;
    var negative = false;
    for (var j = 0u; j < 4u; j++) {
        a.vertices[j] = q[j];
        let c = cross2(q[(j + 1u) % 4u] - q[j], q[(j + 2u) % 4u] - q[(j + 1u) % 4u]);
        positive = positive || c > 1e-12;
        negative = negative || c < -1e-12;
    }
    if positive == negative {
        a.vertices[0] = q[0];
        a.vertices[1] = q[1];
        a.vertices[2] = q[2];
        a.count = 3u;
        b.vertices[0] = q[0];
        b.vertices[1] = q[2];
        b.vertices[2] = q[3];
        b.count = 3u;
    }

    let full_area = area(a) + area(b);
    if full_area < 1e-4 {
        point_sample(center, flux);
        return;
    }
    if any(start >= end) {
        return;
    }
    // Extremely magnified footprints use the CPU implementation. Limit one
    // invocation's work even if a singular ray map reaches the plate edge.
    if (end.x - start.x) * (end.y - start.y) > 1024u {
        atomicStore(&statistics[0], 1u);
        return;
    }

    let scale = flux / full_area;
    let box_area = (hi.x - lo.x) * (hi.y - lo.y);
    let rectangle = b.count == 0u && abs(box_area - full_area) <= 1e-5 * full_area;
    for (var y = start.y; y < end.y; y++) {
        var row_a: Polygon;
        var row_b: Polygon;
        if !rectangle {
            row_a = strip(a, 1u, f32(y));
            row_b = strip(b, 1u, f32(y));
        }
        for (var x = start.x; x < end.x; x++) {
            var overlap = 0.0;
            if rectangle {
                let pixel = vec2<f32>(vec2(x, y));
                let d = max(vec2(0.0), min(hi, pixel + 1.0) - max(lo, pixel));
                overlap = d.x * d.y;
            } else {
                overlap = area(strip(row_a, 0u, f32(x))) + area(strip(row_b, 0u, f32(x)));
            }
            add_light(vec2(x, y), scale * overlap);
        }
    }
}

fn on_plate(p: vec2<f32>) -> bool {
    return all(p >= vec2(-0.5)) && all(p < vec2<f32>(params.size) - 0.5);
}

fn at_depth(a: vec4<f32>, b: vec4<f32>, t: f32) -> vec4<f32> {
    return a + (b - a) * t;
}

fn landing_patch(base: u32, span: vec2<u32>, t: f32) -> array<vec4<f32>, 4> {
    var corners = layers[base + span.x].positions;
    if span.x != span.y {
        let far = layers[base + span.y].positions;
        for (var k = 0u; k < 4u; k++) {
            corners[k] = at_depth(corners[k], far[k], t);
        }
    }
    return corners;
}

fn incident(pixel: vec2<u32>, index: u32) -> vec4<f32> {
    if (params.mode & ANGULAR) == 0u {
        return source[index];
    }
    let horizontal = directions[pixel.x];
    let vertical = directions[params.size.x + pixel.y];
    let area = params.size.x * params.size.y;
    var sum = vec4(0.0);
    for (var x = 0u; x < 2u; x++) {
        for (var y = 0u; y < 2u; y++) {
            let view = horizontal[x] + vertical[y];
            let weight = bitcast<f32>(horizontal[x + 2u]) * bitcast<f32>(vertical[y + 2u]);
            sum += source[view * area + index] * weight;
        }
    }
    return sum;
}

fn slide_value(landing: vec4<f32>) -> f32 {
    if !on_plate(landing.xy) {
        return 0.0;
    }
    let p = max(landing.xy, vec2(0.0));
    let a = vec2<u32>(p);
    let b = min(a + 1u, params.size - 1u);
    let t = fract(p);
    let c = select(1u, 2u, landing.w > 0.5);
    let top = auxiliary[a.y * params.size.x + a.x][c] * (1.0 - t.x)
        + auxiliary[a.y * params.size.x + b.x][c] * t.x;
    let bottom = auxiliary[b.y * params.size.x + a.x][c] * (1.0 - t.x)
        + auxiliary[b.y * params.size.x + b.x][c] * t.x;
    return top * (1.0 - t.y) + bottom * t.y;
}

fn sample_pixel(cell: Cell, index: u32) -> f32 {
    let extent = cell.bounds.zw;
    if index >= extent.x * extent.y {
        return 0.0;
    }
    let pixel = cell.bounds.xy + vec2(index % extent.x, index / extent.x);
    let xy = vec2<f32>(pixel);
    let i = pixel.y * params.size.x + pixel.x;
    let base = cell.geometry.x;
    let depth_count = cell.geometry.y;
    let inv_span = bitcast<f32>(cell.geometry.w);
    let uv0 = clamp((xy * cell.grid.zw - cell.grid.xy) * inv_span, vec2(0.0), vec2(1.0));
    let uv1 = clamp(((xy + 1.0) * cell.grid.zw - cell.grid.xy) * inv_span, vec2(0.0), vec2(1.0));
    let mid = clamp(((xy + 0.5) * cell.grid.zw - cell.grid.xy) * inv_span, vec2(0.0), vec2(1.0));

    var span = vec2(0u);
    var t = 0.0;
    if depth_count > 1u {
        let z = auxiliary[i].x * f32(depth_count - 1u);
        span.x = min(u32(z), depth_count - 1u);
        span.y = min(span.x + 1u, depth_count - 1u);
        t = fract(z);
    }
    let patch_positions = landing_patch(base, span, t);
    let landing = interpolate(patch_positions, mid);
    if landing.z > 1e-5 {
        var light = incident(pixel, i);
        for (var slide = 0u; slide < cell.geometry.z; slide++) {
            let slide_base = base + (slide + 1u) * depth_count;
            light *= slide_value(interpolate(landing_patch(slide_base, span, t), mid));
        }
        var weights = interpolate(layers[base + span.x].weights, mid);
        if span.x != span.y {
            weights = at_depth(weights, interpolate(layers[base + span.y].weights, mid), t);
        }
        let q = array(
            interpolate(patch_positions, uv0).xy + 0.5,
            interpolate(patch_positions, vec2(uv1.x, uv0.y)).xy + 0.5,
            interpolate(patch_positions, uv1).xy + 0.5,
            interpolate(patch_positions, vec2(uv0.x, uv1.y)).xy + 0.5,
        );
        deposit(q, landing.xy, dot(weights, light));
    }
    let validity = select(0.0, landing.z, on_plate(landing.xy));
    if (params.mode & UNION) != 0u {
        // Positive floats sort in bit order. The CPU also uses maximum validity
        // across routes, including fractional validity at an adaptive boundary.
        atomicMax(&statistics[STATS_WORDS + i], bitcast<u32>(max(0.0, validity)));
        return 0.0;
    }
    return validity;
}

fn collect_coverage(index: u32) -> f32 {
    if index >= params.size.x * params.size.y {
        return 0.0;
    }
    return bitcast<f32>(atomicExchange(&statistics[STATS_WORDS + index], 0u));
}

@compute @workgroup_size(64)
fn raster(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let id = group.y * params.columns + group.x;
    if id >= params.tiles {
        return;
    }
    if params.mode == REDUCE {
        covered[lane] = collect_coverage(id * 64u + lane);
    } else {
        let tile = tiles[id];
        covered[lane] = sample_pixel(cells[tile.x], tile.y + lane);
    }
    if (params.mode & UNION) != 0u {
        return;
    }
    workgroupBarrier();
    for (var stride = 32u; stride > 0u; stride /= 2u) {
        if lane < stride {
            covered[lane] += covered[lane + stride];
        }
        workgroupBarrier();
    }
    if lane == 0u && covered[0] != 0.0 {
        let index = 1u + id % 256u;
        var bits = atomicLoad(&statistics[index]);
        loop {
            let sum = bitcast<u32>(bitcast<f32>(bits) + covered[0]);
            let result = atomicCompareExchangeWeak(&statistics[index], bits, sum);
            if result.exchanged {
                break;
            }
            bits = result.old_value;
        }
    }
}
