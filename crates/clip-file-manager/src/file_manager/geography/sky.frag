#version 330 core
#include <polar>
#include <zodiacal>
in vec2 v_ndc;
out vec4 frag;
uniform mat3 u_inertial_from_fixed;
uniform mat3 u_camera_basis; // East, north, outward in Earth-fixed coordinates.
uniform vec2 u_fov;          // Half extents at unit focal depth.
uniform float u_camera_distance;
uniform bool u_sky_eye_override;
uniform vec3 u_sky_eye;
uniform bool u_moon_view;
uniform bool u_moon_only;
uniform vec3 u_moon_eye;
uniform sampler2D u_earth_west;
uniform sampler2D u_earth_east;
uniform sampler2D u_earth_night;
uniform sampler2D u_day_map;
uniform bool u_blue_marble;
uniform ivec2 u_earth_tiles;
uniform bool u_light_earth_disk;
uniform bool u_earth_night_available;
uniform float u_opacity;
uniform float u_atmosphere;
uniform bool u_readable_sky;
uniform float u_readable_disk_zoom;
uniform sampler2D u_stars;
uniform vec3 u_sun;
uniform vec2 u_solar_clock;
uniform vec3 u_moon;
uniform vec3 u_planets[7];
uniform sampler2D u_planet_maps[7];
uniform int u_planet_maps_mask;

#include <lunar>
#include <celestial>

const float PI = 3.141592653589793;
#include <giants>
const float EARTH_RADIUS_KM = 6378.137;
const float READABLE_DISK_SCALE = 16.0;
const float planet_radius[7] = float[7](2439.7, 6051.8, 3389.5, 69911.0, 58232.0, 25362.0, 24622.0);
const vec3 planet_color[7] = vec3[7](
    vec3(.67,.62,.57), vec3(1,.88,.66), vec3(.92,.46,.31), vec3(.93,.77,.62),
    vec3(.93,.82,.54), vec3(.58,.83,.84), vec3(.44,.58,.89));
const float planet_emphasis[7] = float[7](.60, 1.0, .72, 1.0, .75, .40, .40);

// Leave objects at their physical size as they cross Earth's limb.
float limb_clearance(vec3 eye, vec3 toward_body) {
    return length(eye + toward_body * max(0.0, -dot(eye, toward_body))) - EARTH_RADIUS_KM;
}

float disk_enlargement(vec3 sun, vec3 moon) {
    vec3 a = normalize(sun), b = normalize(moon);
    float separation = atan(length(cross(a,b)), dot(a,b));
    float radii = SOLAR_RADIUS_KM / length(sun) + MOON_RADIUS_KM / length(moon);
    // Ease back to physical sizes before any of the enlarged disks could overlap.
    return smoothstep(READABLE_DISK_SCALE * radii, (READABLE_DISK_SCALE + 1.5) * radii, separation);
}

float disk(vec3 ray, vec3 offset, float radius, float pixel, out float distance) {
    distance = dot(ray, offset);
    float off_axis = length(cross(ray, offset)) / max(length(offset), 1.0);
    float angular = radius / max(length(offset), 1.0);
    float aperture = min(1.0, PI * (angular / pixel) * (angular / pixel));
    return distance > 0.0 ? aperture * (1.0 - smoothstep(max(0.0, angular - pixel*.5), angular + pixel*.5, off_axis)) : 0.0;
}

vec3 lunar_surface(vec3 ray, vec3 offset) {
    vec3 across = cross(ray, cross(ray, offset));
    float chord = sqrt(max(0.0, MOON_RADIUS_KM * MOON_RADIUS_KM - dot(across, across)));
    vec3 normal = normalize(across - ray * chord);
    return lunar_color(normal, normal, 1.0, 0.0);
}
vec3 earth_surface(vec3 ray, vec3 offset) {
    vec3 across = cross(ray, cross(ray, offset));
    float chord = sqrt(max(0.0, EARTH_RADIUS_KM * EARTH_RADIUS_KM - dot(across, across)));
    vec3 normal = normalize(across - ray * chord);
    vec2 uv = vec2(fract(.5 + atan(normal.y, normal.x) / (2.0 * PI)),
        .5 - asin(clamp(normal.z, -1.0, 1.0)) / PI);
    vec2 tile_uv = (vec2(fract(uv.x * 2.0), uv.y) * 256.0 + 1.0) / 258.0;
    vec3 ocean = vec3(.15, .32, .52);
    vec4 sample_rgb = vec4(ocean, 0.0);
    if (uv.x < .5 && u_earth_tiles.x != 0) sample_rgb = texture(u_earth_west, tile_uv);
    if (uv.x >= .5 && u_earth_tiles.y != 0) sample_rgb = texture(u_earth_east, tile_uv);
    vec3 surface = mix(ocean, sample_rgb.rgb, sample_rgb.a);
    if (u_blue_marble) {
        vec2 dx=dFdx(uv),dy=dFdy(uv);
        dx.x-=round(dx.x); dy.x-=round(dy.x);
        surface=textureGrad(u_day_map,uv,dx,dy).rgb*.91+vec3(.009,.016,.029);
    }
    if (!u_light_earth_disk) return surface;
    float sunlight = dot(normal, normalize(u_sun - normal * EARTH_RADIUS_KM));
    float day = smoothstep(-.10, .08, sunlight);
    float incidence=.34+.66*sqrt(max(sunlight,0.));
    vec3 color = surface * mix(.022, incidence, day);
    if (u_earth_night_available) {
        vec3 observed = max(textureLod(u_earth_night, uv, 2.0).rgb - vec3(.10, .11, .15), 0.0);
        float lights = smoothstep(.08, .62, dot(observed, vec3(.5, .4, .1)));
        color = mix(color, vec3(1.0, .80, .46), lights * .63 * (1.0 - day));
    }
    float stop = min(0.,dot(normal,ray));
    vec4 filtered = through_air(earth_air(),ray,normal-stop*ray,-2.,stop,
                                normalize(u_sun),vec4(color,1.),0.);
    return mix(surface*.66,filtered.rgb,u_timeline_light);
}

vec3 remote_planet_albedo(int planet, vec2 uv, vec3 ecliptic, vec3 sun, float footprint) {
    // GLSL 330 requires literal sampler array indices.
    switch (planet) {
        case 0: return textureLod(u_planet_maps[0],uv,2.0).rgb;
        case 1: return textureLod(u_planet_maps[1],uv,2.0).rgb;
        case 2: return textureLod(u_planet_maps[2],uv,2.0).rgb;
        case 3: return giant_clouds(u_planet_maps[3], true, 599, ecliptic, sun, footprint);
        case 4: return giant_clouds(u_planet_maps[4], true, 699, ecliptic, sun, footprint);
        case 5: return giant_clouds(u_planet_maps[5], true, 799, ecliptic, sun, footprint);
        default: return giant_clouds(u_planet_maps[6], true, 899, ecliptic, sun, footprint);
    }
}

vec3 planet_ecliptic(vec3 fixedVector) {
    vec3 eq = u_inertial_from_fixed * fixedVector;
    return vec3(eq.x,.917482*eq.y+.397777*eq.z,-.397777*eq.y+.917482*eq.z);
}

vec3 planet_disk(int i, vec3 ray, vec3 offset, float radius, float pixel) {
    vec3 albedo = planet_color[i];
    if ((u_planet_maps_mask & (1 << i)) == 0) return albedo;
    vec3 across = cross(ray,cross(ray,offset)) / radius;
    vec3 normal = normalize(across - ray*sqrt(max(0.0,1.0-dot(across,across))));
    vec3 ecliptic = planet_ecliptic(normal);
    vec3 sun = normalize(u_sun-u_planets[i]);
    vec2 uv = vec2(.5+atan(ecliptic.y,ecliptic.x)/(2.0*PI),
                  .5-asin(clamp(ecliptic.z,-1.0,1.0))/PI);
    albedo = remote_planet_albedo(i,uv,ecliptic,planet_ecliptic(sun),pixel*length(offset)/radius);
    if (i == 1) albedo = vec3(.92,.85,.70)*(.94+.05*albedo.r);
    float lighting = .32+.68*pow(max(dot(normal,sun),0.0),.54);
    return albedo*mix(.66,lighting,u_timeline_light);
}

void main() {
    vec3 eye = u_sky_eye_override ? u_sky_eye : u_camera_basis[2] * u_camera_distance;
    vec3 ray = u_camera_basis * normalize(vec3(v_ndc * u_fov, -1.0));
    if (u_moon_only) {
        vec3 across = cross(ray, cross(u_moon_eye, ray));
        float margin = 1.0 - dot(across, across);
        float feather = max(fwidth(margin), .000001);
        float coverage = smoothstep(-feather * .55, feather * .55, margin);
        if (dot(u_moon_eye, ray) >= 0.0 || coverage == 0.0) discard;
        vec3 normal = normalize(across - ray * sqrt(max(0.0, margin)));
        frag = vec4(lunar_color(normal, normal, u_moon_phase, .22) * coverage, coverage);
        return;
    }
    vec3 icrf = u_inertial_from_fixed * ray;
    mat3 ecliptic=mat3(1.,0.,0.,0.,.917482,-.397777,0.,.397777,.917482);
    vec3 survey = star_color(u_stars, icrf);
    // The Earth view uses a star-bearing map. Retain bright point sources
    // where the higher resolution, star-cleaned Galactic panorama fades in.
    vec3 field = survey;
    if (u_has_band) field = max(milky_way(survey,icrf),star_signal(survey));
    vec3 rgb = sky_contrast(field);
    float grain = fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715))));
    rgb += (grain-.5)/255.;
    float pixel = max(length(dFdx(ray)), length(dFdy(ray)));
    rgb+=zodiacal(ecliptic*icrf,ecliptic*u_inertial_from_fixed*(eye-u_sun)/149597870.);
    float nearest = 1e20;
    float distance;
    // A point marker provides a way to see a planet below pixel resolution.
    for (int i=0; i<7; ++i) {
        if (u_planets[i] == vec3(0.0)) continue;
        vec3 offset = u_planets[i] - eye;
        vec3 direction = normalize(offset);
        float marker_growth = u_readable_sky ? smoothstep(0.0, 250.0, limb_clearance(eye, direction)) : 0.0;
        float radius = planet_radius[i] * mix(1.0, 4.0, marker_growth);
        float coverage = disk(ray, offset, radius, pixel, distance);
        if (distance <= 0.0 || distance >= nearest) continue;
        if (planet_radius[i] / length(offset) < .65 * pixel) {
            float point = length(cross(ray, direction)) / pixel;
            float emphasis = planet_emphasis[i] * marker_growth;
            point /= mix(1.0, 8.0, marker_growth);
            float marker = 1.0 - smoothstep(.55 + .45 * emphasis, 1.7 + 1.4 * emphasis, point);
            float halo = 1.0 - smoothstep(1.1, 5.5, point);
            rgb += planet_color[i] * (.22 * emphasis * halo);
            rgb = mix(rgb, planet_color[i] * (.87 + .13 * emphasis), (.72 + .23 * emphasis) * marker);
        }
        if (coverage > 0.0) {
            vec3 surface = planet_disk(i,ray,offset,radius,pixel);
            rgb = mix(rgb, surface, coverage);
            nearest = distance;
        }
    }
    vec3 sun_offset = u_sun - eye, moon_offset = u_moon - eye;
    vec3 sun_direction = normalize(sun_offset), moon_direction = normalize(moon_offset);
    float enlargement = u_readable_sky ? (u_moon_view ? 1.0 : disk_enlargement(sun_offset, moon_offset)) : 0.0;
    float sun_growth = enlargement * smoothstep(0.0, 600.0, limb_clearance(eye, sun_direction));
    float moon_growth = enlargement * smoothstep(0.0, 600.0, limb_clearance(eye, moon_direction));
    float sun_scale = mix(1.0, READABLE_DISK_SCALE, sun_growth * u_readable_disk_zoom);
    float moon_scale = mix(1.0, READABLE_DISK_SCALE, moon_growth * u_readable_disk_zoom);
    float sun = disk(ray, sun_offset, SOLAR_RADIUS_KM * sun_scale, pixel, distance);
    if (dot(ray,sun_direction) > 0.0 && (distance <= 0.0 || distance < nearest)) {
        vec4 emission = solar_disk(u_inertial_from_fixed*ray,
            u_inertial_from_fixed*sun_direction, SOLAR_RADIUS_KM*sun_scale/length(sun_offset),
            u_solar_clock);
        emission *= u_timeline_light;
        rgb = emission.rgb + rgb*(1.0-emission.a);
        if (sun > 0.0) nearest = distance;
    }
    float moon = disk(ray, moon_offset, MOON_RADIUS_KM * moon_scale, pixel, distance);
    if (!u_moon_view && moon > 0.0 && distance < nearest) {
        vec3 surface_ray = normalize(mix(moon_direction, ray, 1.0 / moon_scale));
        rgb = mix(rgb, lunar_surface(surface_ray, moon_offset), moon);
    }
    if (u_moon_view) {
        float earth = disk(ray, -eye, EARTH_RADIUS_KM, pixel, distance);
        if (earth > 0.0 && distance < nearest) {
            rgb = mix(rgb, earth_surface(ray, -eye), earth);
        }
    }
    float air = u_moon_view ? (u_light_earth_disk ? u_timeline_light : 0.) : u_atmosphere;
    if (air > 0. && dot(eye,ray) < 0.) {
        Air profile = earth_air();
        if (!u_moon_view && u_sky_eye_override) profile.km.x = 6371.;
        vec3 tangent = cross(ray,cross(eye,ray))/profile.km.x;
        float impact = length(tangent);
        float pixelKm = length(eye)*pixel;
        if(impact>=1. && impact<1.055) {
            float height=smoothstep(1.012,1.05,impact);
            rgb+=air*(1.-height)*aurora(399,earthPole,normalize(tangent),normalize(u_sun),height);
        }
        if (impact >= 1. && impact < 1.+(profile.km.y+.5*pixelKm)/profile.km.x) {
            vec3 view = ray;
            if (!u_sky_eye_override && !u_moon_view) {
                // Match the map's orthographic surface normals at the limb.
                view = -u_camera_basis[2];
                tangent = normalize(ray-dot(view,ray)*view)*impact;
            }
            vec4 filtered = air_limb(profile,view,tangent,-2.,normalize(u_sun),
                                     vec4(rgb,1.),pixelKm,1.);
            rgb = mix(rgb,filtered.rgb,air);
        }
    }
    frag = vec4(rgb * u_opacity, u_opacity);
}
