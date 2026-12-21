// Global PDS MEGDR (0..360 E) and a moving window of the USGS (-180..180)
// raster. R16_SNORM preserves the signed metre values through filtering.
uniform bool u_mola;
uniform sampler2D u_mola_base;
uniform sampler2D u_mola_tile;
uniform vec4 u_window;
uniform vec3 u_relief; // vertical exaggeration, elevation colors, contours
uniform vec2 u_shape_m; // moon envelope above mean radius, metres per sample
float terrain_radius() { return u_shape_m.x>0. ? u_radius_km*1000. : 3389500.; }
const float SAMPLE_ANGLE = PI/23040.;

vec2 mars_ll(vec3 p) {
    return vec2(atan(p.y,p.x),atan(p.z,length(p.xy)));
}

float elevation(vec2 ll,float footprint) {
    vec2 uv = vec2(ll.x/(2.*PI),.5-ll.y/PI);
    if (u_shape_m.x>0.) return textureLod(u_mola_base,uv,0.).r*32767.*u_shape_m.y;
    float level = log2(max(1.,footprint/SAMPLE_ANGLE));
    float coarse = textureLod(u_mola_base,uv,max(0.,level-3.)).r;
    if (u_window.z<=0. || level>=4.) return coarse*32767.;
    vec2 p = vec2(uv.x+.5,uv.y*.5)*u_window.w-u_window.xy;
    p.x = mod(p.x,u_window.w);
    vec2 edge = min(p,vec2(u_window.z)-p);
    if (u_window.y==0.) edge.y=u_window.z-p.y;
    if (u_window.y+u_window.z==.5*u_window.w) edge.y=p.y;
    float blend = smoothstep(16.,144.,min(edge.x,edge.y))*(1.-smoothstep(2.5,4.,level));
    if (blend<=0.) return coarse*32767.;
    return mix(coarse,textureLod(u_mola_tile,p/u_window.z,level).r,blend)*32767.;
}

// Trace from the top of the relief towards the first visible slope. Refine
// crossings on steep slopes, including rays outside the mean-radius disk.
float mars_hit(vec3 across,vec3 ray,float line,float margin,float pixel,out float depth) {
    float shell = 1.+(u_shape_m.x>0. ? u_shape_m.x : 23000.)*u_relief.x/terrain_radius();
    float disc = margin+(shell-1.)*(shell+1.);
    depth=0.;
    if (disc<=0. || line<=0.) return 0.;
    vec3 origin=transpose(u_surface)*across, dir=transpose(u_surface)*ray;
    float t=max(-sqrt(disc),-line);
    float previous=t;
    float closest=1.;
    float best=t;
    float tolerance=max(2.e-7,pixel*max(.0001,line+t)*.25);
    // Near a tangent, convergence to a small irregular moon can stall at
    // a local crest. Advance through it and bisect the first sign change.
    int steps = u_shape_m.x>0. ? 108 : 26;
    for (int i=0;i<steps;i++) {
        vec3 p=origin+t*dir;
        float gap=(length(p)-1.)-elevation(mars_ll(p),pixel*(line+t))*u_relief.x/terrain_radius();
        if (gap<closest) {closest=gap;best=t;}
        if (gap<tolerance) {
            if (gap< -tolerance) {
                for (int j=0;j<6;++j) {
                    float middle=.5*(previous+t);
                    vec3 q=origin+dir*middle;
                    float h=elevation(mars_ll(q),pixel*(line+middle));
                    if (length(q)>1.+h*u_relief.x/terrain_radius()) previous=middle;
                    else t=middle;
                }
            }
            depth=line+t;
            return 1.;
        }
        previous=t;
        t+= u_shape_m.x>0. ? max(.004,.50*gap) : gap/max(.14,-t);
        if (t>sqrt(disc)) break;
    }
    depth=line+best;
    return 1.-smoothstep(tolerance,3.*tolerance,closest);
}

vec3 mars_palette(float h) {
    vec3 low=mix(vec3(.15,.19,.38),vec3(.24,.59,.63),smoothstep(-8100.,-3200.,h));
    vec3 high=mix(vec3(.82,.48,.25),vec3(.98,.91,.78),smoothstep(4200.,19800.,h));
    vec3 plain=mix(low,vec3(.79,.71,.43),smoothstep(-3500.,600.,h));
    return mix(plain,high,smoothstep(0.,4500.,h));
}

vec3 terrain_color(vec3 albedo, vec3 n, vec2 ll, float pixel) {
    float h=elevation(ll,pixel);
    if (u_relief.y>0.) albedo=mars_palette(h);
    if (u_relief.z>0.) {
        float interval=max(1.,fwidth(h));
        float contour=abs(fract(h*.001+.5)-.5)*1000.;
        float ink=(1.-smoothstep(.2,1.1,contour/interval))*(1.-smoothstep(170.,550.,interval));
        albedo*=1.-.57*ink;
    }
    float stepAngle=max(u_shape_m.x>0. ? PI/float(textureSize(u_mola_base,0).y) : SAMPLE_ANGLE,pixel);
    vec2 dx=vec2(stepAngle/max(.08,cos(ll.y)),0.),dy=vec2(0.,stepAngle);
    vec2 slope=vec2(elevation(ll+dx,pixel)-elevation(ll-dx,pixel),
                    elevation(ll+dy,pixel)-elevation(ll-dy,pixel))*u_relief.x/(2.*stepAngle*(terrain_radius()+h*u_relief.x));
    vec3 east=u_surface*vec3(-sin(ll.x),cos(ll.x),0.);
    vec3 north=cross(n,east);
    vec3 normal=normalize(n-east*slope.x-north*slope.y);
    // A fixed cartographic hillshade keeps the relief legible in full daylight.
    if (u_unlit) return albedo*clamp(1.+.62*dot(normal,north-east),.44,1.23);
    float up=dot(u_shape_m.x>0. ? normal : n,u_sun_direction);
    float light=max(0.,dot(normal,u_sun_direction))*smoothstep(-.02,.03,up);
    if (u_shape_m.x==0. && light>0. && up<.65 && u_relief.x>0.) {
        vec2 direction=vec2(dot(east,u_sun_direction),dot(north,u_sun_direction));
        float distance=1.5;
        for (int i=0;i<7;++i) {
            float neighbor=elevation(ll+distance*(dx*direction.x+dy*direction.y),pixel);
            float angle=stepAngle*distance;
            float ridge=(neighbor-h)*u_relief.x/(angle*terrain_radius())-.5*angle;
            light*=1.-.82*smoothstep(up+.005,up+.04,ridge);
            distance*=1.85;
        }
    }
    return albedo*mix(.66,.25+.75*pow(light,.54),u_timeline_light);
}
