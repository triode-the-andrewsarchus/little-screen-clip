#version 330 core
#include <polar>
#include <zodiacal>
in vec2 v_ndc;
out vec4 frag;
uniform mat3 u_axes;
uniform int u_world_id;
uniform vec3 u_shape = vec3(1.);
uniform float u_radius_km;
uniform vec3 u_sun_km;
uniform int u_casters;
uniform vec4 u_occulter[12];
#include <eclipse>
uniform mat3 u_surface = mat3(1.); // body-fixed -> J2000 ecliptic
uniform vec4 u_map; // center longitude/latitude and half spans, radians
uniform bool u_unlit;
uniform vec2 u_fov;
uniform vec4 u_ray_region = vec4(1.0,1.0,0.0,0.0);
uniform vec3 u_eye;
uniform vec3 u_color;
uniform float u_timeline_light = 1.0;
uniform sampler2D u_albedo;
uniform bool u_has_albedo;
uniform int u_giant;
uniform int u_air_body;
uniform vec2 u_air_km;
uniform bool u_venus;
uniform int u_band_count;
uniform vec4 u_bands[16];
uniform float u_arc_phase;

const float PI = 3.141592653589793;
uniform vec3 u_sun_direction;
uniform float u_sun_radius;
uniform vec2 u_solar_clock;
uniform bool u_emissive;
uniform bool u_background_only;
uniform vec3 u_solar_eye;
uniform vec4 u_dust_chart; // chart center in AU, plane scale, orthographic weight
uniform vec3 u_pole;
uniform float u_sky_brightness;
uniform float u_sky_gain;
uniform bool u_has_stars;
uniform sampler2D u_stars;
uniform bool u_tinted_star;
uniform vec3 u_star_tint;
uniform vec4 u_surface_star;
uniform float u_star_spin;
uniform bool u_binary;
uniform bool u_vega;
uniform vec3 u_vega_au; // camera to Vega, ecliptic AU
// CHARA concordance inclination 6.2°, position angle −58° east of north.
const vec3 VEGA_AXIS=vec3(-.22051923,.49081531,-.84289464);
uniform vec4 u_donor; // donor-to-primary vector in donor radii, sorted disk index + 1

uniform vec4 u_pair_disk[2], u_pair_color[2], u_pair_surface[2];

#include <celestial>
#include <regolith>
#include <giants>

float grain(vec2 cell) {
    vec2 seed = fract(cell * vec2(.1031,.11369));
    seed += dot(seed, seed.yx + 19.19);
    return fract((seed.x + seed.y) * seed.x);
}

float ring_dust(vec2 p) {
    vec2 cell = floor(p);
    vec2 f = fract(p);
    f = f*f*(3.0-2.0*f);
    return mix(mix(grain(cell),grain(cell+vec2(1,0)),f.x),
               mix(grain(cell+vec2(0,1)),grain(cell+1.0),f.x),f.y);
}

vec2 cylinder_span(vec2 eye, vec2 ray, float radius) {
    float speed = dot(ray,ray);
    if (speed < 1e-8)
        return dot(eye,eye) < radius*radius ? vec2(-1e9,1e9) : vec2(1,-1);
    float mid = -dot(eye,ray) / speed;
    vec2 offset = eye + mid*ray;
    float delta = (radius*radius - dot(offset,offset))/speed;
    if (delta < 0.0) return vec2(1,-1);
    return mid + sqrt(delta)*vec2(-1,1);
}

#include <rings>

#include <atmosphere>
#include <exosphere>
#include <mars>

// The band spans +/-33.75 degrees and wraps at the Galactic anticenter.
// Body ID, geometric albedo proxy, B-R or tint proxy, relief strength.
uniform vec4 u_material;

// Body-fixed 3D noise keeps the ice margins continuous across both poles
// and the map seam. All local features are illustrative.
vec3 dwarf_surface(vec3 p, vec3 sun, float pixel, vec3 seed) {
    float id=u_material.x;
    float broad=solar_noise(p*2.6+seed);
    float mid=solar_noise(p*7.7+seed.yzx+1.7*broad);
    float fine=solar_noise(p*24.+seed.zxy+2.1*mid);
    float grain=solar_noise(p*91.+seed+2.*fine)-.5;
    float field=.49*broad+.31*mid+.20*fine;
    field+=.073*grain*(1.-smoothstep(.002,.016,pixel));
    float edge=max(.025,pixel*2.);
    float frost=smoothstep(.48-edge,.61+edge,field);
    float rim=1.-smoothstep(.002,.023+edge,abs(field-.555));
    float slope=u_material.z-1.;
    vec3 hue=exp(vec3(.32,-.23,-.59)*slope);
    vec3 ice=vec3(1.03,1.04,1.06);
    float rough=u_material.w;
    vec3 color;
    if(id==2136199.) { // Eris: high reflectance and low regional contrast.
        color=mix(vec3(.91,.885,.875),vec3(1.04,1.04,1.055),frost);
        color+=.11*(field-.5)+.021*rim;
        // Frost softens the impact relief. Keep small variations in clean ice.
        rough*=1.-.68*frost;
        color+=.081*(fine-.5)*(1.-smoothstep(.009,.035,pixel));
    }else if(id==2136108.) { // Haumea's photometric red spot
        float spot=dot(p,normalize(vec3(.92,.37,-.12)))+.11*(mid-.5)+.055*(fine-.5);
        color=mix(hue*vec3(.84,.86,.88),ice,frost);
        color*=mix(vec3(1.),vec3(.86,.64,.56),smoothstep(.79,.95,spot));
    }else if(id==2136472. || id==999.) { // Methane-rich frost and redder deposits
        color=mix(hue*vec3(.94,.86,.81),ice,.12+.73*frost);
        color+=.065*rim;
        rough*=1.-.52*frost;
    }else if(id==2090482. || id==2050000.) { // Orcus and Quaoar
        float exposure=smoothstep(.54,.71,field);
        color=mix(hue*(.9+.6*(field-.44)),ice*1.38,exposure);
        color+=.08*rim;
    }else { // Red mantle on Sedna and Gonggong
        float exposed=smoothstep(.58,.74,field);
        color=mix(hue*(1.+.69*(field-.5)),ice*1.4,exposed*(id==2090377. ? .25 : .69));
        color*=1.+.18*(fine-.5);
    }
    float light=.9*pow(u_material.y,.29);
    return color*light*max(.25,1.+rough*regolith(p,sun,seed,pixel));
}

vec3 solid_surface(vec3 p, float pixel) {
    float id=u_material.x, rough=u_material.w;
    vec3 seed=rock_seed(id>2000000. ? mod(id,65521.) : id);
    vec3 sun=u_unlit ? vec3(0.) : transpose(u_surface)*u_sun_direction;
    // Ceres uses the rocky material while awaiting the Dawn mosaic.
    if (id>2000001. || id==999.) return dwarf_surface(p,sun,pixel,seed);
    float large=solar_noise(3.*p+seed);
    float mid=solar_noise(11.*p+seed+large*1.8);
    float fine=solar_noise(35.*p+seed+mid*2.);
    float patches=.54*large+.31*mid+.15*fine-.5;
    // A solar B-R near one is neutral. Compress the brightness range for
    // display, preserving the ordering of very dark rock and reflective ice.
    float slope=u_material.z-1.+.16*patches;
    vec3 hue=exp(vec3(.39,-.04,-.53)*slope);
    float value=.91*pow(u_material.y,.29);
    vec3 base=hue*value*(1.+(.26+rough)*patches);
    if(id==902.) { // Reddish patch on Nix. Location is illustrative.
        float stain=dot(p,normalize(vec3(1.,.33,-.25)))+.053*(mid-.5);
        base*=mix(vec3(1.),vec3(.95,.61,.50),smoothstep(.936,.99,stain));
    }
    if(id==618. || id==615. || id==635.) {
        // Dust accreted near the equator of Saturn's ring moons.
        float latitude=abs(p.z+.019*(mid-.5));
        float ridge=1.-smoothstep(.012,.15,latitude);
        base*=1.+ridge*(.17+.16*sign(p.z)*sun.z);
        rough*=1.-.74*ridge;
    }
    return base*max(.21,1.+rough*regolith(p,sun,seed,pixel));
}

float eclipse_light(vec3 point){
    float flux=1.;
    for(int i=0;i<u_casters;i++){
        vec4 caster=u_occulter[i];
        flux*=1.-shadow(u_sun_km-point,caster.xyz-point,caster.w).covered;
    }
    return mix(.055,1.,flux);
}

// Geocentric coordinates keep the same features in both projections.
// The surface normal of a triaxial body is the gradient of its quadric.
vec3 surface_color(vec3 position, vec2 ll, float footprint) {
    vec3 normal=normalize(position);
    if(u_shape!=vec3(1.)) normal=u_surface*normalize((transpose(u_surface)*position)/(u_shape*u_shape));
    vec3 albedo = u_color;
    if (u_giant != 0) {
        albedo = giant_clouds(u_albedo, u_has_albedo, u_giant, normal, u_sun_direction, footprint);
    } else if (u_venus) {
        // The selected layer is independent of projection.
        // Subtle contrast in visible light. The upper deck circulates
        // westward in roughly four days. Sample on a circle to close the seam.
        float lat = sin(ll.y);
        float wave = ll.x + 2.*PI*fract(u_solar_clock.x/4.08);
        float shear = 2.7*lat*lat + .32*sin(3.*wave+lat*5.);
        vec2 flow = cos(ll.y)*vec2(cos(wave+shear),sin(wave+shear));
        vec2 p = 2.*flow + vec2(0.,lat*5.);
        float broad = ring_dust(p);
        float folds = ring_dust(3.*p + vec2(broad,2.*broad));
        float filaments = ring_dust(10.*p+3.*folds)-.5;
        float clouds = .55*broad + .45*folds + .24*filaments*(1.-smoothstep(.002,.025,footprint));
        albedo = vec3(.94,.88,.76) * (.91+.16*clouds);
    } else if (u_has_albedo) {
        vec2 uv = .5 + ll / vec2(2.*PI,-PI);
        vec2 dx = dFdx(uv), dy = dFdy(uv);
        dx.x -= round(dx.x);
        dy.x -= round(dy.x);
        albedo = textureGrad(u_albedo,uv,dx,dy).rgb;
    } else if (u_material.x != 0.) {
        albedo = solid_surface(transpose(u_surface)*normalize(position), footprint);
    }
    float flux=u_casters>0 && !u_unlit ? eclipse_light(position*u_radius_km) : 1.;
    if (u_mola) return terrain_color(albedo,normal,ll,footprint)*mix(1.,flux,u_timeline_light);
    if (u_unlit) return albedo;
    float light = .25 + .75*pow(max(dot(normal,u_sun_direction),0.0),.54);
    if (u_world_id == 399) light = .022 + .96*sqrt(max(0.,dot(normal,u_sun_direction)));
    if (u_band_count>0) light *= ring_shadow(position,footprint);
    vec3 lit=albedo*mix(.66,light*flux,u_timeline_light);
    if (u_pole.z>0.) lit+=u_timeline_light*aurora(u_world_id,u_pole,
        transpose(u_surface)*normal,transpose(u_surface)*u_sun_direction,0.);
    return lit;
}

// Project Vega as an oblate spheroid with a near pole-on J2000 spin
// axis. The equatorial temperature falls by roughly 1,160 K (CHARA).
vec4 oblate_star(vec3 ray) {
    vec3 axis=VEGA_AXIS;
    float radius=u_sun_radius;
    // Stretch the ray and center into a sphere before solving the limb.
    float stretch=2.726/2.418-1.;
    vec3 path=ray+stretch*axis*dot(ray,axis);
    vec3 center=u_sun_direction+stretch*axis*dot(u_sun_direction,axis);
    vec3 d=normalize(path);
    float scale=length(center);
    vec3 transverse=cross(d,cross(d,center))/radius;
    float mu=sqrt(max(0.,1.-dot(transverse,transverse)));
    float lat=dot(transverse-d*mu,axis);
    float weight=clamp(lat*lat,0.,1.);
    float temperature=mix(8910.,10070.,weight);
    // Approximate daylight RGB from blackbody chromaticities at the two
    // endpoints. Preserve the catalog white balance at the mean temperature.
    vec3 chroma=mix(vec3(.9082,.9937,1.3338),vec3(.8705,.9945,1.4360),weight);
    vec3 tint=u_star_tint*chroma/vec3(.8922,.9941,1.3760);
    vec4 s=stellar_surface(d,center/scale,radius/scale,u_solar_clock,tint,u_surface_star,u_star_spin);
    s.rgb*=.84*pow(temperature/9360.,4./2.2);
    return s;
}

// Su et al. (2024), MIRI. A smooth optically thin profile, with no
// invented planets or sharp edges in the shallow dip near 60 AU.
vec3 vega_dust(float r) {
    float warm=smoothstep(3.,5.,r)*(1.-smoothstep(52.,112.,r));
    float gap=(r-60.)/13.;
    warm*=(.28+1.45/(1.+r*.11))*(1.-.26*exp(-gap*gap));
    float belt=smoothstep(54.,96.,r)*(1.-smoothstep(129.,185.,r));
    float halo=smoothstep(103.,151.,r)*exp(-max(0.,r-150.)/62.)*(1.-smoothstep(260.,320.,r));
    return warm*vec3(.86,.49,.30)+belt*vec3(.57,.56,.62)+halo*vec3(.13,.19,.30);
}

vec4 vega_disk(vec3 ray) {
    vec3 eye=-u_vega_au;
    float distance=length(eye);
    if(distance>8000. || distance<.5)return vec4(0);
    float height=dot(eye,VEGA_AXIS);
    float dz=dot(ray,VEGA_AXIS);
    float front=-dot(eye,ray);
    float d=length(cross(eye,ray));
    if(d>322. || front< -322.)return vec4(0);
    vec3 light=vec3(0);
    // For steep crossings integrate the thin sheet analytically. At low
    // grazing angles sample a flared Gaussian vertical density instead.
    float cosine=abs(dz);
    if(cosine>.13){
        float t=-height/dz;
        if(t>0.)light=vega_dust(length(eye+t*ray))/cosine;
    }
    if(cosine<.30){
        float width=sqrt(max(0.,322.*322.-d*d));
        float start=max(0.,front-width);
        float step_size=max(0.,front+width-start)/48.;
        vec3 column=vec3(0);
        for(int j=0;j<48;j++){
            float t=start+(float(j)+.5)*step_size;
            float z=height+t*dz;
            float r=length(eye+t*ray-z*VEGA_AXIS);
            float h=.8+.045*r;
            column+=vega_dust(r)*exp(-.5*z*z/(h*h))*(step_size/(2.5066*h));
        }
        light=mix(column,light,smoothstep(.13,.30,cosine));
    }
    light*=smoothstep(.5,3.,distance)*(1.-smoothstep(3500.,8000.,distance));
    vec3 color=.89*(1.-exp(-.59*light));
    return vec4(color,max(color.r,max(color.g,color.b))*.47);
}

vec4 pair_light(vec3 ray) {
    vec4 sum=vec4(0);
    for(int i=0;i<2;++i){
        vec4 disk=u_pair_disk[i],tint=u_pair_color[i];
        bool donor=u_donor.w==float(i+1);
        vec3 p=cross(ray,cross(ray,disk.xyz))/max(disk.w,1.e-9);
        if(donor)disk.w*=1.+.19*smoothstep(.08,1.,dot(p,normalize(u_donor.xyz)));
        vec4 s=stellar_surface(ray,disk.xyz,disk.w,u_solar_clock,tint.rgb,u_pair_surface[i],tint.w);
        sum+=(1.-sum.a)*s;
        if(donor && dot(disk.xyz,ray)>0. && length(p)<4. && disk.w>.002){
            sum+=(1.-sum.a)*gas_stream(p,ray,u_donor.xyz,vec3(.51,.28,.81),u_solar_clock);
        }
    }
    return sum;
}

void main() {
    vec2 ndc = v_ndc*u_ray_region.xy+u_ray_region.zw;
    float pixel_angle = max(u_fov.x*fwidth(ndc.x),u_fov.y*fwidth(ndc.y));
    vec3 ray = u_axes * normalize(vec3(ndc * u_fov, -1.0));
    if (u_background_only) {
        // Ecliptic coordinates -> J2000 equatorial coordinates.
        vec3 equatorial = vec3(ray.x,.917482*ray.y-.397777*ray.z,
                                      .397777*ray.y+.917482*ray.z);
        vec3 stars = u_has_stars ? star_color(u_stars,equatorial) : vec3(0);
        if (u_has_band) stars = milky_way(stars, equatorial);
        vec3 dust=vec3(0.);
        if(u_dust_chart.w>0.) {
            // Start parallel rays just outside the dust volume. A pan
            // translates their origins while the ecliptic stays fixed.
            vec2 plane=u_dust_chart.xy+ndc*u_fov*u_dust_chart.z;
            if(dot(plane,plane)<5.2*5.2)
                dust=zodiacal(-u_axes[2],u_axes*vec3(plane,5.2));
        }
        if(u_dust_chart.w<1.)
            dust=mix(zodiacal(ray,u_solar_eye),dust,u_dust_chart.w);
        // Compress the extra exposure into the shadows. The response is
        // monotone and rejoins the ordinary curve above the meter's shoulder.
        float shoulder = min(1.,dot(stars,vec3(.2126,.7152,.0722))/.35);
        stars *= (1.+u_sky_gain)/(1.+u_sky_gain*shoulder);
        vec3 sky = u_sky_brightness*sky_contrast(stars);
        // Screen-stable, neutral interleaved gradient noise before RGB8 rounding.
        float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(.06711056,.00583715))));
        sky += (noise - .5) / 255.0;
        vec4 sun = vec4(0);
        if (u_binary) {
            sun=pair_light(ray);
        } else if(u_tinted_star && u_vega) {
            sun=oblate_star(ray);
        } else if (u_tinted_star) {
            sun=stellar_surface(ray,u_sun_direction,u_sun_radius,u_solar_clock,
                                u_star_tint,u_surface_star,u_star_spin);
        } else {
            sun=solar_disk(ray,u_sun_direction,u_sun_radius,u_solar_clock);
        }
        if(u_vega) sun+=(1.-sun.a)*vega_disk(ray);
        sun *= u_timeline_light;
        frag = u_has_stars ? vec4(sun.rgb + sky*(1.0-sun.a),1.0) : sun;
        frag.rgb += dust*(1.-sun.a);
        return;
    }
    if (u_emissive) {
        frag = solar_disk(ray,normalize(-u_eye),1.0/length(u_eye),u_solar_clock);
        return;
    }
    if (u_map.z > 0.) {
        vec2 ll = u_map.xy + ndc*u_map.zw;
        vec3 local = vec3(cos(ll.y)*vec2(cos(ll.x),sin(ll.x)),sin(ll.y));
        float pixel = max(fwidth(ll.x)*cos(ll.y),fwidth(ll.y));
        frag = vec4(surface_color(u_surface*local/length(local/u_shape),ll,pixel),1.);
        return;
    }
    vec3 origin=u_eye, path=ray;
    float factor=1.;
    if(u_shape!=vec3(1.)){
        origin=(transpose(u_surface)*origin)/u_shape;
        path=(transpose(u_surface)*path)/u_shape;
        factor=length(path);
        path/=factor;
    }
    float line = -dot(path,origin);
    vec3 across = origin + path * line;
    float margin = 1.0-dot(across,across);
    float aa = max(fwidth(margin), .000001);
    float body_coverage = line > 0.0 ? smoothstep(-aa*.56, aa*.56, margin) : 0.0;
    vec4 body = vec4(0.0);
    float depth = (line - sqrt(max(0.0,margin)))/factor;
    if (u_mola && u_relief.x>0.) body_coverage=mars_hit(across,ray,line,margin,pixel_angle,depth);
    if (body_coverage > 0.0 && line > 0.0) {
        vec3 point=across+path*(depth*factor-line);
        if(u_shape!=vec3(1.)) point=u_surface*(point*u_shape);
        vec3 normal=normalize(point);
        vec3 local = transpose(u_surface)*normal;
        vec2 ll = vec2(atan(local.y,local.x),asin(clamp(local.z,-1.,1.)));
        float footprint = pixel_angle * depth / max(.1, -dot(normal,ray));
        body = vec4(surface_color(point,ll,footprint),1.)*body_coverage;
        if (u_giant != 0 && !u_unlit) body.rgb = giant_haze(body.rgb / body_coverage,normal,ray)*body_coverage;
    }
    bool opaque = body_coverage > .5 && depth > 0.0;
    vec4 globe = body;
    // The atmosphere integrator expects ecliptic coordinates.
    if (u_shape!=vec3(1.)) {
        line = -dot(ray,u_eye);
        across = u_eye + ray*line;
    }
    if (u_air_body != 0 && !u_unlit && u_timeline_light > 0.) {
        float shell = 1. + u_air_km.y / u_air_km.x;
        if (dot(across,across) < shell*shell + .5*aa) {
            vec3 local = transpose(u_surface)*normalize(across-ray*sqrt(max(margin,0.)));
            float cover = 0.;
            if (u_air_body == 801) {
                vec2 cell = local.xy*vec2(8.,18.);
                cover = smoothstep(.52,.88,.65*ring_dust(cell)+.35*ring_dust(cell*3.));
            }
            Air air = world_air(u_air_body, u_air_km, u_solar_clock.x, local, cover);
            float footprintKm = .5*aa*air.km.x;
            vec4 lit = vec4(0.);
            if (body_coverage > 0.) {
                float stop = depth-line;
                lit = body_coverage*through_air(air,ray,across,-line,stop,
                    u_sun_direction,body/body_coverage,footprintKm);
            }
            if (u_mola && body_coverage < 1.) {
                // Valleys can reveal sky below the reference-radius tangent.
                // Integrate that ray directly, including from inside the air.
                lit += (1.-body_coverage)*through_air(air,ray,across,-line,2.,
                    u_sun_direction,vec4(0.),footprintKm);
            } else if (body_coverage < 1. && dot(across,across) > .5) {
                // A limb pixel can cover both ground and a full chord of air.
                lit += air_limb(air,ray,across,-line,u_sun_direction,
                                vec4(0.),footprintKm,1.-body_coverage);
            }
            globe = mix(body, lit, u_timeline_light);
        }
    }
    if(u_pole.z>0. && !u_unlit && line>0. && margin<0. && margin>-.08) {
        float height=smoothstep(.007,.08,-margin);
        globe.rgb+=u_timeline_light*(1.-height)*aurora(u_world_id,u_pole,
            transpose(u_surface)*normalize(across),transpose(u_surface)*u_sun_direction,height);
    }
    if (u_effect != 0 && (u_effect != 503 || u_auroras) && !u_unlit && u_timeline_light > 0.) {
        globe.rgb += u_timeline_light*tenuous_light(ray,across,-line,opaque ? depth-line : 1e19);
    }
    vec4 front = rings(ray,opaque ? depth : 1e19,pixel_angle);
    // The display lift for faint rings belongs against dark sky. Keep
    // optically thin dust from drawing a luminous stripe across cloud tops.
    if (u_band_count>0 && faint_rings()) {
        float sky=1.-smoothstep(.0,.28,dot(globe.rgb,vec3(.21,.72,.07)));
        front.rgb=mix(min(front.rgb,vec3(front.a)),front.rgb,sky);
    }
    frag = front + globe*(1.0-front.a);
}
