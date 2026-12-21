// All lengths below are in km. A band stores inner and outer edges,
// representative normal optical depth and full vertical extent.
// The camera and stellar shadow use the same plane and optical profile.
mat3 ring_basis() {
    if (u_world_id==2136108) return transpose(u_surface);
    // Quaoar Q1R + Q2R joint pole, ICRS (259.5, 55.0) to J2000 ecliptic.
    if (u_world_id==2050000) return transpose(mat3(
        .98325491,-.16719784,.07248910, .14927860,.96712797,.20586253,
        -.10452600,-.19159427,.97589239));
    return giant_basis(u_giant);
}

// Box-filter the annulus in the projected radial direction. Narrow rings
// lose coverage, not optical depth. Adjacent bands partition the same pixel.
float ring_cover(float r, float width, vec2 edges) {
    vec2 f=clamp((edges-r)/width+.5,0.,1.);
    return f.y-f.x;
}

float radial_noise(float r, float pitch, float pixel) {
    float weight=1.-smoothstep(.18,.55,pixel/pitch);
    if (weight<=0.) return 0.;
    float p=r/pitch;
    float i=floor(p);
    float a=grain(vec2(mod(i,1024.),pitch));
    float b=grain(vec2(mod(i+1.,1024.),pitch));
    return weight*(mix(a,b,smoothstep(0.,1.,fract(p)))-.5);
}

// Trailing self-gravity wakes. Unresolved wakes still affect transmission:
// the gaps expose more background along a wake than across it. Filter the
// individual filaments away before their ~70 m spacing reaches Nyquist.
float wakes(vec2 p, vec3 ray, float footprint) {
    vec2 radial=normalize(p);
    vec2 axis=mat2(-.33,.944,-.944,-.33)*radial;
    float along=dot(ray.xy,axis);
    float factor=1.+.25*(dot(ray.xy,ray.xy)-2.*along*along);
    float visible=1.-smoothstep(.009,.032,footprint);
    if (visible<=0.) return factor;
    vec2 q=p/.070;
    float field=0.;
    for(int k=-2;k<=2;k++) {
        vec2 v=q+float(k)*axis*.82;
        vec2 f=smoothstep(vec2(0.),vec2(1.),fract(v));
        vec2 c=mod(floor(v),512.);
        float a=mix(grain(c),grain(mod(c+vec2(1,0),512.)),f.x);
        float b=mix(grain(mod(c+vec2(0,1),512.)),grain(mod(c+1.,512.)),f.x);
        field+=mix(a,b,f.y);
    }
    return factor*mix(1.,.21+1.58*smoothstep(1.95,3.05,field),visible);
}

float saturn_profile(vec4 band, vec2 p, vec3 ray, float r, float dr, float footprint) {
    float tau=band.z;
    // C ring gaps, the Maxwell ringlet and the inner Cassini Division.
    if (band.x==74491.) {
        tau*=1.-ring_cover(r,dr,vec2(77748,77926))-ring_cover(r,dr,vec2(87343,87610));
        tau+=1.6*ring_cover(r,dr,vec2(87480,87539));
    }
    if (band.x==117500.) {
        tau*=1.-ring_cover(r,dr,vec2(117500,117930));
        tau+=1.4*ring_cover(r,dr,vec2(117806,117824));
    }
    if (band.x==139826.) {
        float core=(r-140220.)/max(30.,dr);
        return tau+.115*exp(-core*core)*min(1.,55./dr);
    }
    if (band.x==180000.) {
        float distance=(r-239000.)/(r<239000. ? 31000. : 75000.);
        return tau*exp(-distance*distance);
    }
    bool dense=(band.x>=91975. && band.x<117500.) || (band.x>=122050. && band.x<136770.);
    if (dense) tau*=wakes(p,ray,footprint);
    // Structure inside the measured zones is illustrative. Absolute radii
    // keep it fixed through rotation and zoom, including time reversal.
    float lanes=.28*radial_noise(r,2160.,dr)+.58*radial_noise(r,740.,dr)
               +.46*radial_noise(r,168.,dr)
               +.29*radial_noise(r,37.,dr)+.23*radial_noise(r,6.1,dr)
               +.17*radial_noise(r,.81,dr);
    return max(0.,tau*(1.+lanes));
}

// The eccentric epsilon ring is narrower and denser at periapse.
vec4 local_band(vec4 b, vec2 p) {
    if (u_world_id==799 && b.x==51120.) {
        float c=dot(p,vec2(cos(u_arc_phase),sin(u_arc_phase)))/max(length(p),1.);
        float r=51149.*(1.-.00794*.00794)/(1.+.00794*c);
        float width=58.-38.*c;
        return vec4(r+vec2(-.5,.5)*width,clamp(48./width,.5,2.3),0.);
    }
    return b;
}

float ring_tau(vec4 band, vec2 p, vec3 ray, float dr, float footprint) {
    float r=length(p);
    if (u_world_id==699) return saturn_profile(band,p,ray,r,dr,footprint);
    if (u_world_id==2050000 && band.x>4000.) {
        // One illustrative dense sector within the diffuse Q1R. Integrate
        // its occultation-derived 5 km FWHM Lorentzian across the pixel.
        float az=atan(p.y,p.x)-u_arc_phase;
        float sector=smoothstep(.82,.99,cos(az));
        vec2 ends=(r-4096.+vec2(-.5,.5)*dr)/2.5;
        return band.z+.395*sector*2.5*(atan(ends.y)-atan(ends.x))/dr;
    }
    if (u_world_id==799 && band.z<.001) {
        float h=(2.*r-band.x-band.y)/(band.y-band.x);
        return band.z*exp(-h*h*3.);
    }
    if (u_world_id==899) {
        if (band.x==53207.5) return band.z*(1.+2.*smoothstep(56500.,57200.,r)); // Arago
        if (band.x>62000.) {
            // Adams arcs, with the leading arcs much fainter. The phase
            // models mean motion, not measured longitudes at this date.
            float a=atan(p.y,p.x)-u_arc_phase;
            float phi=degrees(atan(sin(a),cos(a)));
            vec4 d=(phi-vec4(0.,10.7,14.,26.))/vec4(5.,1.9,1.8,2.1);
            float courage=(phi-33.)/1.6;
            return band.z+dot(exp(-d*d),vec4(.093,.060,.046,.009))+.006*exp(-courage*courage);
        }
    }
    return band.z;
}

vec3 ring_tint(vec4 band) {
    if (u_world_id==699) {
        if (band.x>=166000.) return vec3(.64,.80,1.);
        if (band.x==74491. || band.x==117500.) return vec3(.61,.56,.52);
        return mix(vec3(.83,.765,.68),vec3(.97,.93,.85),smoothstep(.15,1.8,band.z));
    }
    if (u_world_id==599) return vec3(.82,.61,.46);
    if (u_world_id==799 && band.x>80000.) return vec3(.47,.66,1.);
    if (u_world_id==799 && band.x>60000.) return vec3(.89,.53,.39);
    if (u_world_id==2136108) return vec3(.73,.74,.77);
    return vec3(.45,.415,.39);
}

bool faint_rings() { return u_world_id==599 || u_world_id==799 || u_world_id==899 || u_world_id==2050000; }

// Attenuation and visible radiance are separate. A gentle display lift
// reveals tenuous backlit dust without making it opaque against the planet.
vec4 ring_light(vec4 band, vec3 p, vec3 ray, vec3 sun, float tau, float coverage) {
    float blocked=1.-exp(-tau);
    float behind=-dot(p/u_shape,normalize(sun/u_shape));
    float miss=length(p/u_shape+behind*normalize(sun/u_shape))/u_radius_km;
    float shadow=behind>0. ? smoothstep(.986,1.014,miss) : 1.;
    float phase=clamp(dot(ray,sun),-1.,1.);
    float scatter;
    if (band.z<.03) {
        float forward=pow(max(0.,phase),8.);
        scatter=pow(blocked,.36)*(.48+1.55*forward);
    } else {
        float opening=abs(sun.z);
        float incidence=opening/(opening+abs(ray.z)+.001);
        float litSide=ray.z*sun.z<=0. ? 1. : .16+.55*exp(-band.z/max(.06,opening));
        // Saturation of the slant column at low elevation does not make
        // every band equally reflective. Retain the normal-depth structure.
        float normalDepth=tau*abs(ray.z);
        float reflectance=.57+.38*(1.-exp(-normalDepth*.87));
        if (u_world_id==699) {
            // The B ring saturates in transmission. Preserve structure in
            // reflected light, including across the opaque central zones.
            float relative=clamp(normalDepth/band.z,.4,1.6);
            reflectance*=.72+.28*relative;
        }
        scatter=blocked*(.09+.93*sqrt(incidence)*litSide)*reflectance;
    }
    float brightness=u_unlit ? pow(blocked,.45) :
        mix(.63*blocked,scatter*mix(.09,1.,shadow),u_timeline_light);
    // Lift the reflected light of faint systems independently of their
    // extinction. A small floor on the unshadowed illumination keeps the
    // narrow rings readable even when seen from their unlit side.
    if (faint_rings()) {
        float gain = 2.25;
        if (u_world_id==599) gain = band.z>.000001 ? 10.5 : 4.;
        if (u_world_id==799) gain = band.z<.001 ? 3. : 1.3;
        if (u_world_id==899) gain = band.z>.001 ? 7. : 3.;
        float illumination = mix(.09,1.,shadow)*(1.25+.50*sqrt(max(0.,scatter)));
        float light = mix(1.4,illumination,u_unlit ? 0. : u_timeline_light);
        float exposed = gain*pow(blocked,.36);
        brightness = max(brightness,light*exposed/(1.+exposed));
    }
    return coverage*vec4(ring_tint(band)*brightness,blocked);
}

// Integrate a parabolic vertical density through one annular chord.
// Jupiter's halo and gossamers, and Saturn's dusty F and E rings, have
// enough vertical extent to resolve even when the main rings disappear.
float dust_column(float z, float slope, vec2 span, float height) {
    vec2 h=(z+span*slope)/height;
    return .75*(span.y-span.x)/height*max(0.,1.-(dot(h,h)+h.x*h.y)/3.);
}

vec4 ring_chord(vec4 b, vec3 eye, vec3 ray, vec3 sun, vec2 span, float pixel) {
    if (span.x>=span.y) return vec4(0.);
    float height=.5*b.w;
    float t=.5*(span.x+span.y);
    float footprint=max(.001,t*pixel);
    float cover=1.;
    float column;
    if (b.w<1.) {
        // Near the plane, integrate the apparent angular height instead of
        // inventing a minimum thickness. This also handles parallel rays.
        vec2 distances=max(span,vec2(.0001));
        vec2 bottom=(eye.z-height)/distances+ray.z;
        vec2 top=(eye.z+height)/distances+ray.z;
        float lo=max(-.5*pixel,min(bottom.x,bottom.y));
        float hi=min(.5*pixel,max(top.x,top.y));
        if (lo>=hi) return vec4(0.);
        cover=(hi-lo)/pixel;
        column=1./max(abs(ray.z),.00001);
    } else {
        // Broaden only the filter kernel for subpixel dust. Preserve the
        // integrated column by normalizing with that same kernel width.
        height=max(height,.55*footprint);
        if (abs(ray.z)>.0000001) {
            vec2 cut=(vec2(-height,height)-eye.z)/ray.z;
            span=vec2(max(span.x,min(cut.x,cut.y)),min(span.y,max(cut.x,cut.y)));
            if (span.x>=span.y) return vec4(0.);
        } else if (abs(eye.z)>=height) return vec4(0.);
        column=dust_column(eye.z,ray.z,span,height);
        t=.5*(span.x+span.y);
    }
    vec3 p=eye+t*ray;
    float width=max(footprint,span.y-span.x);
    float tau=ring_tau(b,p.xy,ray,width,width)*column;
    return ring_light(b,p,ray,sun,tau,cover);
}

vec4 ring_volume(vec4 b, vec3 eye, vec3 ray, vec3 sun, float limit, float pixel) {
    vec2 span=cylinder_span(eye.xy,ray.xy,b.y);
    span=vec2(max(0.,span.x),min(limit,span.y));
    if (span.x>=span.y) return vec4(0.);
    vec2 gap=cylinder_span(eye.xy,ray.xy,b.x);
    if (gap.x>=gap.y) return ring_chord(b,eye,ray,sun,span,pixel);
    vec4 front=ring_chord(b,eye,ray,sun,vec2(span.x,min(span.y,gap.x)),pixel);
    vec4 back=ring_chord(b,eye,ray,sun,vec2(max(span.x,gap.y),span.y),pixel);
    return front+(1.-front.a)*back;
}

vec4 rings(vec3 ray, float surface_depth, float pixel_angle) {
    if (u_band_count==0) return vec4(0.);
    mat3 basis=ring_basis();
    vec3 eye=(basis*u_eye)*u_radius_km;
    ray=basis*ray;
    vec3 sun=basis*u_sun_direction;
    float limit=min(surface_depth,1.e10)*u_radius_km;
    float mu=abs(ray.z);
    float t=-eye.z/(mu>1.e-9 ? ray.z : 1.e-9);
    bool onPlane=t>0. && t<limit;
    vec3 point=eye+ray*t;
    float r=length(point.xy);
    float footprint=max(.001,pixel_angle*t);
    float slope=dot(point.xy,ray.xy)/max(r*mu,.00001);
    float dr=footprint*sqrt(1.+slope*slope);
    float grazing=1.-smoothstep(1.,3.,mu/pixel_angle);
    vec4 sheet=vec4(0.), volume=vec4(0.);
    for(int i=0;i<u_band_count;++i) {
        vec4 b=local_band(u_bands[i],point.xy);
        if (b.w>=1. || grazing>0.) {
            vec4 chord=ring_volume(b,eye,ray,sun,limit,pixel_angle);
            if (b.w<1.) chord*=grazing;
            volume+=(1.-volume.a)*chord;
            if (b.w>=1.) continue;
        }
        if (!onPlane || grazing>=1.) continue;
        float coverage=ring_cover(r,dr,b.xy);
        // For subpixel ringlets, filter color with a smooth line spread.
        // Keep true coverage for extinction, including across the planet.
        float energy=coverage;
        if (faint_rings()) {
            float width=(b.y-b.x)/dr;
            float offset=abs(r-.5*(b.x+b.y))/dr;
            if (width<2. && offset<2.) {
                float spread=1.-smoothstep(.0,1.85,offset);
                float thin=pow(width,.40)*spread*spread;
                energy=mix(thin,coverage,smoothstep(.55,2.,width));
            }
        }
        if (energy<=0. && coverage<=0.) continue;
        float tau=ring_tau(b,point.xy,ray,dr,footprint/mu)/mu;
        vec4 layer=ring_light(b,point,ray,sun,tau,1.);
        // Combine adjacent subpixel spans in linear light before encoding.
        sheet+=vec4(energy*layer.rgb*layer.rgb,coverage*layer.a);
    }
    sheet.rgb=sqrt(sheet.rgb);
    sheet*=1.-grazing;
    return sheet+(1.-sheet.a)*volume;
}

// Project optical depth along the solar ray onto the body. Average
// transmission over each covered segment, including unresolved dark lanes.
float ring_shadow(vec3 position, float pixel) {
    mat3 basis=ring_basis();
    vec3 p=basis*position, sun=basis*u_sun_direction;
    if (p.z*sun.z>=0. || abs(sun.z)<.0001) return 1.;
    vec2 hit=(p.xy-sun.xy*p.z/sun.z)*u_radius_km;
    float r=length(hit), width=max(.001,pixel*u_radius_km/abs(sun.z));
    float blocked=0.;
    for(int i=0;i<u_band_count;++i) {
        vec4 b=local_band(u_bands[i],hit);
        float coverage=ring_cover(r,width,b.xy);
        if (coverage<=0.) continue;
        float tau=ring_tau(b,hit,sun,width,width);
        blocked+=coverage*(1.-exp(-tau/abs(sun.z)));
    }
    return 1.-.78*min(1.,blocked)*smoothstep(.0,.025,abs(sun.z));
}
