#version 330 core
layout(location=0) in vec4 a_inertial;
uniform mat3 u_camera_inertial;
uniform vec2 u_fov;
uniform vec3 u_eye;
void main() {
    // Invert the sky's ray camera. Directional chords project to the same
    // lines as great-circle arcs, and the frustum clips them at the viewport.
    vec3 position = a_inertial.w > 0.0 ? a_inertial.xyz * a_inertial.w - u_eye : a_inertial.xyz;
    vec3 camera = transpose(u_camera_inertial) * position;
    gl_Position = vec4(camera.xy / u_fov, 0.0, -camera.z);
}
