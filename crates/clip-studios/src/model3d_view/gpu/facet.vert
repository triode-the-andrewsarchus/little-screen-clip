#version 330 core
// One instance is one complete face. The same upload drives both display modes.
layout (location=0) in vec3 a;
layout (location=1) in vec3 b;
layout (location=2) in vec3 c;
layout (location=3) in vec3 surfaceNormal;
layout (location=4) in vec4 material;

uniform vec3 origin;
uniform mat3 rotation;
uniform vec3 factor;
uniform vec2 pan;
uniform vec3 accent;
uniform bool wire;
flat out vec3 shade;

void main() {
    int i = wire ? ((gl_VertexID + 1) / 2) % 3 : gl_VertexID;
    vec3 corner = i == 0 ? a : i == 1 ? b : c;
    vec3 p = rotation * (corner - origin);
    gl_Position = vec4(p * factor + vec3(pan, 0.0), 1.0);
    vec3 n = rotation * surfaceNormal;
    n = n.z < 0.0 ? -n : n;
    float light = max(dot(n, normalize(vec3(0.4,0.7,0.6))), 0.0);
    vec3 paint = material.a > 0.0 ? material.rgb : accent;
    shade = wire ? accent : clamp(0.25 + 0.75 * light, 0.0, 1.0) * paint;
}
