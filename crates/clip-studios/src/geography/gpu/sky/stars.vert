#version 330 core
layout(location=0) in vec4 a_direction_distance;
layout(location=1) in vec4 a_color_magnitude;
uniform mat3 u_axes;
uniform mat3 u_galactic;
uniform sampler3D u_extinction;
uniform bool u_absorb;
uniform vec3 u_eye;

// Approximate obscuration for translated viewpoints. Catalog magnitudes
// already include extinction as seen from Earth. Stop at foreground stars.
vec3 transmission(vec3 direction,float pc){
    vec3 eye=transpose(u_galactic)*u_eye;
    vec3 ray=transpose(u_galactic)*direction;
    vec3 inv=1./(ray+1e-8);
    vec3 a=(-432.-eye)*inv,b=(432.-eye)*inv;
    vec3 low=min(a,b),high=max(a,b);
    float first=max(0.,max(low.x,max(low.y,low.z)));
    float end=min(pc,min(high.x,min(high.y,high.z)));
    if(first>=end)return vec3(1.);
    float stepSize=(end-first)/24.;
    float tau=0.;
    for(int i=0;i<24;i++){
        vec3 p=eye+ray*(first+stepSize*(float(i)+.5));
        float d=textureLod(u_extinction,clamp(p/6.+72.,vec3(.5),vec3(143.5))/320.,0.).r;
        tau+=exp(4.8*d)-1.;
    }
    return exp(-vec3(.0008,.0011,.0015)*tau*stepSize*smoothstep(15.,85.,length(eye)));
}
uniform vec2 u_fov;
uniform vec2 u_viewport;
uniform float u_pixel_ratio;
uniform vec3 u_sun;
uniform float u_sun_radius;
uniform vec4 u_target;
uniform ivec2 u_hidden = ivec2(-1);
uniform vec4 u_disks[2];
uniform vec3 u_target_ray;
uniform float u_exposure;
uniform float u_detail_cutoff;
flat out vec2 v_disk;
flat out vec3 v_tint;
out vec2 v_offset;
flat out vec3 v_emission;
flat out float v_sigma;
void main() {
    float distance_pc = a_direction_distance.w;
    vec3 ray = a_direction_distance.xyz;
    bool target = all(equal(a_direction_distance, u_target));
    if (target) {
        ray = u_target_ray;
    } else if (distance_pc < 0.0) {
        ray = -u_eye / 10.0;
    } else if (distance_pc > 0.0) {
        ray -= u_eye / distance_pc;
    }
    float relative_distance = length(ray);
    vec3 camera = transpose(u_axes) * ray;
    float flux = pow(10.0, -0.4 * a_color_magnitude.w) / max(relative_distance * relative_distance, 0.001);
    float signal = flux * u_exposure;
    float eye_pc=length(u_eye);
    if(!target && eye_pc>0.) {
        // Expose a local volume of faint neighbors, not the full catalog sphere.
        float floor_light=.23*smoothstep(.08,4.,eye_pc)*(1.-smoothstep(65.,350.,eye_pc));
        if(distance_pc>0.)signal=max(signal,floor_light*(1.-smoothstep(1.,2.4,relative_distance*distance_pc/eye_pc)));
        signal*=1.-smoothstep(250.,1000.,eye_pc);
    }
    if (camera.z >= 0.0 || signal < .0006 ||
        any(equal(ivec2(gl_InstanceID), u_hidden)) ||
        (u_disks[0].w>0. && (dot(normalize(ray),u_disks[0].xyz)>sqrt(1.-u_disks[0].w*u_disks[0].w)
                         || dot(normalize(ray),u_disks[1].xyz)>sqrt(1.-u_disks[1].w*u_disks[1].w))) ||
        (u_sun_radius > 0.0 && dot(ray / relative_distance, u_sun) > sqrt(max(0.0, 1.0 - u_sun_radius * u_sun_radius)))) {
        gl_Position = vec4(0.0, 0.0, -2.0, 1.0);
        return;
    }
    // A display footprint for unresolved stars, never a catalog radius.
    // Keep the selected star detailed even under sustained frame pressure.
    float level = log(1.0 + signal);
    // Bound the inexpensive fallback too, so a lower detail budget cannot
    // bring back the large saturated points it replaces.
    float sigma = (.57 + .32 * min(level, 4.0)) * u_pixel_ratio;
    float cutoff = target ? 2.2 : u_detail_cutoff;
    float detail = smoothstep(cutoff,cutoff+1.1,level);
    float radius = min(4.0, .65 + .56*level);
    if (target) {
        float approach = 1.0-smoothstep(.001,.08,relative_distance);
        detail = max(detail,approach);
        radius = mix(radius,4.0,approach);
    }
    v_disk = vec2(radius*u_pixel_ratio, detail);
    v_tint = a_color_magnitude.xyz;
    v_sigma = sigma;
    if(u_absorb && eye_pc>15. && !target){
        float pc=distance_pc>0.?relative_distance*distance_pc:(distance_pc<0.?eye_pc:2000.);
        v_tint*=transmission(normalize(ray),pc);
    }
    v_emission = v_tint * min(signal, 80.0);
    vec2 corner = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1)) * 2.0 - 1.0;
    float extent = 4.0 * sigma + 1.0;
    if (detail > 0.0) extent = max(extent, 1.65*v_disk.x + 1.0);
    if (detail >= 1.0) extent = 1.65*v_disk.x + 1.0;
    v_offset = corner * extent;
    gl_Position = vec4(camera.xy / u_fov + 2.0 * v_offset / u_viewport * -camera.z, 0.0, -camera.z);
}
