// Single scattering in spherical shells. Geometry enters in planet radii,
// scale heights in km, extinction as dimensionless vertical optical depth.
// RGB samples approximate visible bands. The diffuse term approximates light
// scattered more than once, particularly above Titan's opaque lower haze.
struct Air {
    int id;
    vec2 km;                 // radius of visible disk, atmosphere above it
    vec2 scale;              // molecular and aerosol scale heights
    vec3 gas, dust;          // extinction
    vec3 albedo;             // aerosol single-scattering albedo
    float g, diffuse;
    float detached;          // Titan's detached layer (km)
};

Air earth_air() {
    // Bruneton's clear-sky profiles, including a 300 DU ozone column.
    return Air(399, vec2(6378.137,96.), vec2(8.,1.2),
        vec3(.0464,.1085,.265), vec3(.0053), vec3(.9), .80,.035,0.);
}

Air world_air(int id, vec2 km, float day, vec3 local, float cloudCover) {
    if (id == 399) return earth_air();
    if (id == 299) {
        // Only the upper gas and sulfuric acid haze above the Venus cloud deck.
        return Air(id,km,vec2(5.2,3.8),vec3(.014,.032,.071),
            vec3(.24),vec3(.998,.985,.935),.78,.18,0.);
    }
    if (id == 499) {
        // Smooth dust climatology. Perihelion near JD 2452195, Martian year
        // ~687 days. Use the same phase for forward and reverse playback.
        float season = .5+.5*cos(6.2831853*(day-650.)/686.996);
        float depth = mix(.19,.53,season);
        return Air(id,km,vec2(10.8,10.5),vec3(.002,.004,.009),
            depth*vec3(1.,.97,.92),vec3(.97,.83,.61),.68,.075,0.);
    }
    if (id == 606) {
        // Cassini saw a collapse around 2012 and a return at 450 to 510
        // km in 2016-17. Extrapolate that cycle by Saturn half-years.
        float cycle = abs(sin(3.14159265*(day-5114.)/5376.1));
        // The winter hemisphere is slightly darker in visible light,
        // particularly toward the blue. Northern spring began in 2009.
        float season = sin(6.2831853*(day-3507.)/10752.2);
        float winter = .5-.5*season*(2.*smoothstep(-.27,.27,local.z)-1.);
        vec3 haze = vec3(.998,.82,.50)-winter*vec3(.043,.082,.108);
        return Air(id,km,vec2(36.,62.),vec3(.35,.8,1.85),
            vec3(2.9,4.3,6.8),haze,.72,.44,
            mix(370.,510.,smoothstep(.24,.71,cycle)));
    }
    if (id == 801) {
        // Thin Voyager haze with localized low condensate over southern
        // latitudes. Triton's spin pole is opposite conventional north.
        float cloud = smoothstep(.48,.94,local.z)*cloudCover;
        return Air(id,km,vec2(10.,2.5),vec3(.003,.005,.008),
            vec3(.11*cloud),vec3(.99),.68,.015,0.);
    }
    // Blue, optically thin aggregate haze on Pluto (New Horizons).
    return Air(id,km,vec2(50.,45.),vec3(.00004,.00009,.00022),
        vec3(.005,.012,.026)*(1.+.18*local.z),vec3(.97),.78,.01,0.);
}

// Approximate Chapman slant column for two exponential profiles. For a
// descending solar ray include both sides of its closest approach.
vec2 solar_column(vec2 H, float r, float h, float mu, float tangent) {
    vec2 a = sqrt(.63661977*H/r);
    vec2 outgoing = exp(-h/H)/(abs(mu)+a/(1.+abs(mu)*a*r/H));
    if (mu >= 0.) return outgoing;
    return max(vec2(0.), 2.*exp(-max(0.,tangent)/H)/a - outgoing);
}

// Path through a constant-density slab along [lo,hi], distances in km
// from the point of closest approach. Used for high, non-exponential layers.
float shell_path(float radius, float impact2, float lo, float hi) {
    float halfWidth = sqrt(max(0.,radius*radius-impact2));
    return max(0., min(hi,halfWidth)-max(lo,-halfWidth));
}

float slab(float center, float width, float impact2, float lo, float hi) {
    return (shell_path(center+.5*width,impact2,lo,hi)
           -shell_path(center-.5*width,impact2,lo,hi))/width;
}

float hg_phase(float g, float cosine) {
    float d = 1.+g*g-2.*g*cosine;
    return (1.-g*g)/(d*sqrt(d));
}

vec3 aerosol_phase(Air air, float cosine) {
    // Mars dust has a narrower forward lobe in blue light. Keep the rest
    // of the sky ochre, including the limb at ordinary viewing angles.
    vec3 phase = vec3(hg_phase(air.g,cosine));
    if (air.id == 499) {
        phase = mix(phase,vec3(hg_phase(.68,cosine),hg_phase(.76,cosine),
                              hg_phase(.87,cosine)),vec3(.6));
    }
    return air.albedo * (.22 + .78*phase);
}

const vec3 ozone_depth = vec3(.013,.019,.0009);

vec3 incident_sun(Air air, float r, float h, float mu) {
    float R = air.km.x;
    float impact2 = r*r*max(0.,1.-mu*mu);
    float tangent = sqrt(impact2)-R;
    float horizon = mu + sqrt(max(0.,1.-R*R/(r*r)));
    float penumbra = air.id == 399 ? .00465 : (air.id == 299 ? .0064 : .003);
    float visible = smoothstep(-penumbra,penumbra,horizon);
    if (visible == 0.) return vec3(0.);
    vec2 column = solar_column(air.scale,r,h,mu,tangent);
    vec3 optical = air.gas*column.x + air.dust*column.y;
    if (air.id == 399)
        optical += ozone_depth*slab(R+25.,30.,impact2,r*mu,2.*R);
    return visible*exp(-optical);
}

vec4 through_air(Air air, vec3 ray, vec3 across, float start, float stop,
                 vec3 sun, vec4 surface, float footprintKm) {
    float R = air.km.x;
    float outer = R + air.km.y;
    float impact2 = dot(across,across)*R*R;
    float chord = sqrt(max(0.,outer*outer-impact2));
    float lo = max(start*R,-chord), hi = min(stop*R,chord);
    if (lo >= hi) return surface;

    float cosine = clamp(dot(ray,sun),-1.,1.);
    float rayleigh = .75*(1.+cosine*cosine);
    vec3 aerosol = aerosol_phase(air,cosine);
    if (air.id == 801) rayleigh = mix(rayleigh,hg_phase(.62,cosine),.72);
    float impact = sqrt(impact2);
    float solarOffset = dot(across,sun)*R;
    float layer = smoothstep(382.,450.,air.detached);
    // The wave spacing represents the observed vertical structure, not
    // a map of specific haze strata. Average it away from grazing rays.
    float bands = 1.;
    if (air.id == 999 && hi > 0.) {
        float z = max(0.,impact-R);
        bands += .17*sin(.61*z+.7*sin(.13*z))*smoothstep(0.,12.,z)*(1.-smoothstep(2.,6.,footprintKm));
    }
    // Integrate back to front. Concentrate samples near the surface on
    // disk and near the tangent on the limb. Shorten rays inside the shell.
    bool limb = hi > 0.;
    int count = limb ? 20 : 8;
    vec3 L = vec3(0.), transmission = vec3(1.);
    float end = hi;
    for (int i=1; i<=count; ++i) {
        float t = float(i)/float(count);
        float next = limb ? mix(hi,lo,t) : mix(hi,lo,t*t);
        float mid = .5*(end+next);
        float ds = end-next;
        float r = sqrt(impact2+mid*mid);
        float h = max(0.,r-R);
        float mu = (solarOffset+mid*cosine)/r;
        vec2 density = exp(-h/air.scale)*ds/air.scale;
        density *= 1.-smoothstep(.86*air.km.y,air.km.y,h);
        vec3 gas = air.gas*density.x;
        vec3 dust = air.dust*(density.y*bands);
        vec3 extinction = gas+dust;
        vec3 scatter = gas*rayleigh + dust*aerosol;
        if (air.id == 399) {
            extinction += ozone_depth*slab(R+25.,30.,impact2,next,end);
        }
        if (air.id == 606) {
            float gap = smoothstep(air.detached-95.,air.detached-35.,h);
            float depletion = layer*gap*.88;
            vec3 upper = vec3(.0006,.0012,.0025)*layer*
                slab(R+air.detached,24.,impact2,next,end);
            extinction += upper-dust*depletion;
            scatter += upper*(.45+.55*hg_phase(.66,cosine))-dust*aerosol*depletion;
        }
        vec3 beam = incident_sun(air,r,h,mu);
        vec3 diffuse = air.diffuse*smoothstep(-.09,.55,mu)*
            (gas+dust*air.albedo*air.albedo);
        vec3 source = (.25*scatter*beam+diffuse)/max(extinction,vec3(1e-8));
        vec3 pass = exp(-extinction);
        L = L*pass + source*(1.-pass);
        transmission *= pass;
        end = next;
    }
    // Textures and the destination are display encoded. Compress bright
    // forward peaks before compositing. Outside the solid limb OpenGL
    // needs a single premultiplied alpha for the separate star background.
    vec3 base = surface.rgb*surface.rgb;
    if (hi <= 0. && surface.a > 0.) {
        // Maps already include an overhead daylight grade. Apply only the
        // extra extinction on the slanted incoming path to a sunlit surface.
        float mu = (solarOffset+hi*cosine)/R;
        vec3 vertical = air.gas+air.dust;
        if (air.id == 399) vertical += ozone_depth;
        vec3 direct = incident_sun(air,R,0.,mu)*exp(vertical);
        // The viewer keeps an ambient floor on the dark hemisphere.
        // Extinguish the direct component only, preserving that floor.
        float fraction = max(0.,mu)/(.13+max(0.,mu));
        base *= mix(vec3(1.),min(direct,vec3(1.)),fraction);
    }
    vec3 radiance = base*transmission + L/(1.+L);
    float alpha = 1.-(1.-surface.a)*sqrt(dot(transmission,vec3(.21,.72,.07)));
    return vec4(sqrt(max(radiance,vec3(0.))),alpha);
}


// Integrate the visible part of a pixel across thin limbs. In particular
// Venus' entire upper atmosphere often occupies less than one pixel.
vec4 air_limb(Air air, vec3 ray, vec3 across, float start, vec3 sun,
              vec4 background, float pixelKm, float maxCoverage) {
    float z = (length(across)-1.)*air.km.x;
    float width = max(.001,pixelKm);
    float bottom = max(0.,z-.5*width);
    float top = min(air.km.y,z+.5*width);
    if (top <= bottom) return background;
    int n = width > .7*air.scale.x ? 3 : 1;
    vec4 total = vec4(0.);
    vec3 normal = normalize(across);
    for (int i=0; i<n; ++i) {
        float h = mix(bottom,top,(float(i)+.5)/float(n));
        total += through_air(air,ray,normal*(1.+h/air.km.x),start,2.,sun,background,width);
    }
    // Use the complement of the antialiased surface coverage at the
    // inner edge. A second linear ramp here creates a dark dotted seam.
    float coverage = min(maxCoverage,(air.km.y-bottom)/width);
    return mix(background,total/float(n),coverage);
}
