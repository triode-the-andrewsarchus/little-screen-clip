// Optically thin columns, enhanced for visibility. UV oxygen emission on the
// icy moons is mapped to cyan. These are illustrations, not event predictions.
uniform int u_effect;
uniform float u_extent;

float bell(float x) { return exp(-x*x); }

float umbrella(vec3 p, vec3 vent, float top) {
    vec3 delta = p-vent;
    float h = dot(delta,vent)/top;
    float r = length(delta-vent*h*top)/top;
    // Ballistic envelope and a denser fountain below its apex.
    return bell(r/(.11+.23*h))*bell(h) +
        .48*bell((h+.40*r*r-1.)/.115)*bell(r*.76);
}

float ice_jets(vec3 p) {
    float h = max(0.,-p.z-1.);
    vec2 q = vec2(p.x+p.y,p.x-p.y)*.7071;
    float column = .27*bell(length(q)/(.21+.38*h));
    for (int i=0; i<4; ++i) {
        float k = float(i)-1.5;
        vec2 vent = vec2(.085*k,.055*sin(4.*k));
        vec2 d = q-vent*(1.+2.6*h);
        column += bell(d.x/(.016+.069*h))*bell(d.y/(.092+.24*h));
    }
    return column*exp(-3.5*h)*(1.-smoothstep(.87,1.33,h))*smoothstep(.92,1.,-p.z);
}

vec3 emission(vec3 p, vec3 sun, float forward) {
    float h = max(0.,length(p)-1.);
    float mu = dot(p,sun);
    float lit = smoothstep(-.03,.045,mu+sqrt(h*(2.+h)));
    float day = u_solar_clock.x;
    if (u_effect==199) {
        // Resonant Na D emission and the near portion of the anti-solar tail.
        float r = length(p-sun*mu);
        float sodium = exp(-h*10.)*(.24+max(0.,mu));
        float tail = smoothstep(.0,1.1,-mu)*bell(r/(.85-.17*mu))*exp(.69*mu);
        float season = .64+.36*sin(2.*PI*(day-3.)/87.969);
        return vec3(1.,.67,.16)*lit*(.17*sodium+.32*season*tail);
    }
    if (u_effect==602) {
        float tide = .76+.24*sin(2.*PI*day/1.370218);
        return vec3(.66,.85,1.)*ice_jets(p)*tide*(.4+.6*lit)*(.86+2.9*forward);
    }
    if (u_effect==501) {
        // Pele and a more episodic high northern Tvashtar-like eruption.
        float plume = umbrella(p,normalize(vec3(-.24,.91,-.32)),.162)
            + umbrella(p,normalize(vec3(-.25,-.41,.875)),.18)
                *smoothstep(-.35,.7,sin(day*.38));
        float glow = exp(-h*66.)*(1.-lit);
        return vec3(.74,.81,1.)*plume*(.65+1.65*lit+forward)
             + vec3(.37,.10,.045)*glow;
    }
    float lat = asin(clamp(normalize(p).z,-1.,1.));
    if (u_effect==503) {
        // Paired ovals rock with the changing Jovian field.
        float rock = .036*sin(2.*PI*day/.438)*normalize(p).y;
        float oval = bell((abs(lat-rock)-.70)/.082);
        return vec3(.12,.66,1.)*oval*bell((h-.026)/.021)*(1.6-1.18*lit);
    }
    // Europa: tenuous oxygen plus an intermittent *candidate* southern plume.
    float candidate = smoothstep(.88,.998,cos(day*1.77));
    float jet = bell(length(normalize(p)-normalize(vec3(.16,.36,-.92)))/(.035+.46*h));
    return vec3(.24,.63,1.)*(.26*exp(-h*43.)*(.5+.5*abs(sin(lat)))
           +candidate*jet*bell(h/.092)*(.9+forward));
}

vec3 tenuous_light(vec3 ray, vec3 across, float eye, float stop) {
    float rr = dot(across,across);
    float chord = sqrt(max(0.,u_extent*u_extent-rr));
    float start = max(eye,-chord);
    float end = min(stop,chord);
    if (end<=start) return vec3(0.);
    mat3 local = transpose(u_surface);
    vec3 sun = local*u_sun_direction;
    float forward = pow(max(0.,dot(ray,u_sun_direction)),5.);
    vec3 sum = vec3(0.);
    float stepSize = (end-start)/24.;
    for (int i=0; i<24; ++i) {
        vec3 p = local*(across+ray*(start+(float(i)+.5)*stepSize));
        sum += emission(p,sun,forward)*(1.-smoothstep(u_extent-.035,u_extent,length(p)));
    }
    return sum*stepSize;
}

// Single scattering above the visible cloud deck. Use a finite grazing
// column and a forward lobe, confined to the resolved disk.
vec3 giant_haze(vec3 color, vec3 n, vec3 ray) {
    float mu = max(0.,-dot(n,ray));
    float incident = dot(n,u_sun_direction);
    float phase = pow(max(0.,dot(ray,u_sun_direction)),6.);
    bool ice = u_giant==799 || u_giant==899;
    vec3 tint = ice ? vec3(.56,.83,1.) : vec3(1.,.89,.72);
    float tau = u_giant==699 ? .046 : u_giant==799 ? .041 : .024;
    float amount = (1.-exp(-tau/sqrt(mu*mu+.008))) * smoothstep(-.08,.15,incident);
    return mix(color,tint*(.64+.58*phase),amount*u_timeline_light);
}
