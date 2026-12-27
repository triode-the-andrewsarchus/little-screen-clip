#version 330 core
uniform sampler2D u_atlas;
uniform vec2 u_grid=vec2(4.,3.);
uniform vec3 u_sun;
uniform float u_sun_radius;
in vec2 v_plane;
in vec3 v_ray;
flat in vec2 v_tile;
flat in float v_strength;
out vec4 frag;

void main() {
    vec3 rgb = texture(u_atlas,(v_tile+v_plane)/u_grid).rgb;
    float edge = 1.-smoothstep(.28,.49,length(v_plane-.5));
    float opacity = edge*v_strength;
    if (u_sun_radius>0. && dot(normalize(v_ray),u_sun)>sqrt(max(0.,1.-u_sun_radius*u_sun_radius))) {
        opacity = 0.;
    }
    // Hubble details replace the parent field, preserving dark silhouettes.
    // At survey scales the sky is still visible between the luminous clouds.
    bool detail=v_tile.y*u_grid.x+v_tile.x>=24.;
    float extinction=detail ? 1. : max(rgb.r,max(rgb.g,rgb.b));
    frag=vec4(rgb,extinction)*opacity;
}
