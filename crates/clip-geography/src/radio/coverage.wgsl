// One invocation per receiver. The row is the radial from the transmitter.
// Inputs are metres, including wavelength. See Parameters::path for the CPU reference.
struct Params {
    tx: f32,
    rx: f32,
    step_m: f32,
    wavelength: f32,
    steps: u32,
}
@group(0) @binding(0) var<storage, read> terrain: array<f32>;
@group(0) @binding(1) var<storage, read_write> loss: array<f32>;
@group(0) @binding(2) var<storage, read> p: Params;

@compute @workgroup_size(64)
fn coverage(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= p.steps { return; }
    let base = id.y * p.steps;
    let index = base + id.x;
    let ground = terrain[index];
    if ground == -32768.0 {
        loss[index] = ground;
        return;
    }
    let d = f32(id.x + 1u) * p.step_m;
    let rx = ground + p.rx;
    let direct = (rx - p.tx) / d;
    var st = -1e20;
    var sr = -1e20;
    var v = -1e20;
    for (var i = 0u; i < id.x; i++) {
        let x = f32(i + 1u) * p.step_m;
        let area = x * (d - x);
        let z = terrain[base + i] + area / (2.0 * 6371000.0 * (4.0/3.0));
        st = max(st, (z - p.tx) / x);
        sr = max(sr, (z - rx) / (d - x));
        v = max(v, (z - p.tx - direct*x) * sqrt(2.0*d / (p.wavelength * area)));
    }
    if st > direct {
        let x = clamp((rx - p.tx + sr*d)/(st + sr), 0.001, d - 0.001);
        v = (st-direct)*x * sqrt(2.0*d / (p.wavelength*x*(d-x)));
    }
    var db = 6.020599913 * log2(12.566370614 * length(vec2f(d,rx-p.tx))/p.wavelength);
    if v > -0.78 {
        let u = v - 0.1;
        let knife = 6.9 + 6.020599913 * log2(sqrt(u*u + 1.0) + u);
        db += knife + (1.0 - exp(-knife/6.0)) * (10.0 + 0.00002*d);
    }
    loss[index] = db;
}
