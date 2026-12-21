#version 330 core
#include <celestial>
uniform vec2 u_solar_clock;
flat in vec2 v_disk;
flat in vec3 v_tint;
in vec2 v_offset;
flat in vec3 v_emission;
flat in float v_sigma;
out vec4 frag;

// Integrate the normalized Gaussian across the pixel footprint. Its flux stays
// stable as the projected center moves between pixels.
vec2 erf_approx(vec2 x) {
    vec2 a = abs(x);
    vec2 t = 1.0 / (1.0 + .3275911 * a);
    return sign(x) * (1.0 - (((((1.061405429 * t - 1.453152027) * t)
        + 1.421413741) * t - .284496736) * t + .254829592) * t * exp(-a * a));
}
vec3 point_color() {
    float scale = .70710678 / v_sigma;
    vec2 integral = .5 * (erf_approx((v_offset + .5) * scale) - erf_approx((v_offset - .5) * scale));
    vec3 linear = max(vec3(0.0), v_emission * integral.x * integral.y);
    return pow(1.0 - exp(-linear), vec3(.454545));
}

void main() {
    if (v_disk.y <= 0.0) {
        frag = vec4(point_color(), 0.0);
        return;
    }
    // The same surface as the selected photosphere, in a tiny tangent
    // viewport. Use local coordinates to avoid losing subpixel precision.
    vec3 ray = normalize(vec3(.01*v_offset/v_disk.x, -1.0));
    vec3 disk = stellar_disk(ray, vec3(0,0,-1), .01, u_solar_clock, v_tint).rgb;
    if (v_disk.y < 1.0) disk = mix(point_color(), disk, v_disk.y);
    frag = vec4(disk, 0.0);
}
