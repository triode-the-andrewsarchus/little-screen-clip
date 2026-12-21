#version 330 core
layout(location=0) in vec3 a_position;
layout(location=1) in vec3 a_normal;
uniform mat3 u_axes;
uniform mat3 u_body_basis;
uniform vec2 u_scale;
uniform float u_spin;
out vec3 v_position;
out vec3 v_normal;
void main() {
    float s = sin(u_spin), c = cos(u_spin);
    mat2 rotation = mat2(c,s,-s,c);
    vec3 position = u_body_basis * vec3(rotation * a_position.xy, a_position.z);
    v_position = a_position;
    v_normal = u_body_basis * vec3(rotation * a_normal.xy,a_normal.z);
    vec3 camera = transpose(u_axes) * position;
    // Keep all depths inside the clip planes even as the camera zooms.
    gl_Position = vec4(camera.xy * u_scale, -atan(camera.z) * .60, 1.0);
}
