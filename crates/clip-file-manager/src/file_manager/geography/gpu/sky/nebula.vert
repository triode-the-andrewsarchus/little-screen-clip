#version 330 core
layout(location=0) in vec4 a_center_pc;
layout(location=1) in vec2 a_span_tile;
uniform mat3 u_axes;
uniform vec2 u_fov;
uniform vec2 u_grid=vec2(4.,3.);
uniform vec3 u_eye;
out vec2 v_plane;
out vec3 v_ray;
flat out vec2 v_tile;
flat out float v_strength;

void main() {
    vec3 center = a_center_pc.xyz;
    vec3 west = normalize(cross(center, vec3(0,0,1)));
    vec3 north = cross(west, center);
    vec2 corner = 2.0*vec2(gl_VertexID & 1, (gl_VertexID >> 1) & 1)-1.0;
    vec3 relative = center - u_eye/a_center_pc.w;
    v_ray = relative + (west*corner.x + north*corner.y)*a_span_tile.x;
    vec3 eye = transpose(u_axes)*v_ray;
    gl_Position = vec4(eye.xy/u_fov, 0, -eye.z);
    v_plane = corner*vec2(.5,-.5)+.5;
    v_tile = vec2(mod(a_span_tile.y,u_grid.x),floor(a_span_tile.y/u_grid.x));
    float size = a_span_tile.x / (min(u_fov.x,u_fov.y)*max(.001,length(relative)));
    float detail = a_span_tile.y >= 24. ? smoothstep(.035,.33,size) : mix(.12,.84,smoothstep(.002,.42,size));
    v_strength = detail*(1.-smoothstep(200.,980.,length(u_eye)));
}
