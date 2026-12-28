#version 330 core
uniform vec3 u_sun;
in vec3 v_position;
in vec3 v_normal;
out vec4 frag;

float grain(vec3 p) {
    vec3 hash = fract(p * vec3(.1031,.11369,.13787));
    hash += dot(hash,hash.yzx + 19.19);
    return fract((hash.x + hash.y) * hash.z);
}

float rock_noise(vec3 p) {
    vec3 cell = floor(p);
    vec3 u = smoothstep(0.0,1.0,fract(p));
    return mix(
        mix(mix(grain(cell),grain(cell+vec3(1,0,0)),u.x),
            mix(grain(cell+vec3(0,1,0)),grain(cell+vec3(1,1,0)),u.x),u.y),
        mix(mix(grain(cell+vec3(0,0,1)),grain(cell+vec3(1,0,1)),u.x),
            mix(grain(cell+vec3(0,1,1)),grain(cell+vec3(1,1,1)),u.x),u.y),u.z);
}

void main() {
    float direct = max(dot(normalize(v_normal), normalize(u_sun)), 0.0);
    float footprint = max(length(dFdx(v_position)),length(dFdy(v_position)));
    float pores = 1.0 - smoothstep(.015,.06,footprint);
    float dust = .73 + .20 * rock_noise(v_position * 7.0)
        + .07 * pores * rock_noise(v_position * 47.0);
    vec3 albedo = vec3(.68,.63,.56);
    frag = vec4(albedo * dust * (.12 + .88 * sqrt(direct)), 1.0);
}
