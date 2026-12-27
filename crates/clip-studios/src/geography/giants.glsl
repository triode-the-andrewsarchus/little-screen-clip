// System III meridian, storm east longitudes, Red Spot width multiplier.
// Weather generation, Red Spot and Oval BA circulation, slow convective phase.
// Saturn, Uranus, Neptune meridians and Saturn's north polar wave drift.
// Neptune cloud abundance, vortex age/latitude/longitude.
// Saturn outbreak age, latitude, longitude, spare.
uniform vec4 u_weather[5];

// Ecliptic J2000 to each planet's equator, using fixed mean IAU poles.
// The ring slab, its shadow and the belts must share a plane.
mat3 giant_basis(int id) {
    if (id == 599) return transpose(mat3(
        .999425,-.031107,.013487, .030601,.998874,.036252, -.014599,-.035819,.999252));
    if (id == 699) return transpose(mat3(
        -.650509,.696826,-.302111, -.754676,-.548287,.360340, .085451,.462400,.882544));
    if (id == 799) return transpose(mat3(
        .975577,-.201533,.087375, -.057500,.149605,.987073, -.212000,-.967989,.134363));
    if (id == 899) return transpose(mat3(
        .871556,.449837,-.195028, -.337249,.838757,.427492, .355883,-.306810,.882731));
    return mat3(1.);
}

float wrap_degrees(float x) {
    return x - 360.0 * floor(x / 360.0 + .5);
}

// Planetocentric degrees, eastward m/s. Rounded BAA four-mission jet
// averages, with interpolated troughs and an equatorial minimum.
const vec2 JETS[30] = vec2[30](
    vec2(-78,0), vec2(-64.1,29), vec2(-61,-6), vec2(-57.7,25),
    vec2(-53,-7), vec2(-49,41), vec2(-44,-9), vec2(-39.4,43),
    vec2(-36,-7), vec2(-32.8,38), vec2(-29,-16), vec2(-23.6,49),
    vec2(-17.3,-59), vec2(-6.3,140), vec2(0,80), vec2(6.3,109),
    vec2(15,-22), vec2(21.1,149), vec2(27.9,-27), vec2(31.7,37),
    vec2(35.7,-18), vec2(39,22), vec2(41,-6), vec2(43.6,21),
    vec2(48,-8), vec2(52.2,21), vec2(56,-4), vec2(60.7,20),
    vec2(65.7,31), vec2(78,0)
);

float jovian_drift(float lat) {
    int lo = 0, hi = 29;
    for (int i = 0; i < 5; ++i) {
        int mid = (lo + hi) / 2;
        if (lat < JETS[mid].x) hi = mid; else lo = mid;
    }
    vec2 a = JETS[lo], b = JETS[hi];
    float speed = mix(a.y, b.y, smoothstep(a.x,b.x,lat));
    return degrees(speed * 86400.0 / (71492000.0 * max(.2,cos(radians(lat)))));
}

vec3 cloud_sample(sampler2D clouds, vec2 p, float lod) {
    return textureLod(clouds, vec2(.5) + p / vec2(360.,-180.), lod).rgb;
}

const vec2 RED_SOURCE = vec2(-49.0,-20.2);
const vec2 BA_SOURCE = vec2(120.8,-29.1);

// Inpaint the source ovals with other clouds in the same belt before
// transporting it. Otherwise the jet field leaves duplicate, torn storms.
vec3 jovian_belt(sampler2D clouds, bool mapped, vec2 p, float lod) {
    if (!mapped) {
        float belt = smoothstep(.26,.88,cos((abs(p.y)-14.)*.31));
        float zone = .05*cos(p.y*1.15) + .035*sin(p.y*2.3);
        return mix(vec3(.85,.81,.73), vec3(.69,.47,.32), belt) + zone;
    }
    vec3 base = cloud_sample(clouds,p,lod);
    vec2 red = vec2(wrap_degrees(p.x-RED_SOURCE.x),p.y-RED_SOURCE.y)/vec2(10.6,5.4);
    vec2 ba = vec2(wrap_degrees(p.x-BA_SOURCE.x),p.y-BA_SOURCE.y)/vec2(5.4,3.9);
    float fill = 1.0-smoothstep(.85,1.25,min(length(red),length(ba)));
    if (fill > 0.) base = mix(base,cloud_sample(clouds,p+vec2(54,0),lod),fill);
    return base;
}

vec2 jovian_turn(vec2 p, float angle) {
    float s = sin(angle), c = cos(angle);
    return mat2(c,s,-s,c) * p;
}

// Approximate eastward speeds in the adopted rotating frames. Saturn
// has a broad superrotating jet and much narrower midlatitude jets.
// Both ice giants have retrograde equatorial flow. Uranus spins west.
float cloud_drift(int id, float lat) {
    if (id == 599) return jovian_drift(lat);
    float y = abs(lat);
    float v, radius;
    if (id == 699) {
        float jet = .5+.5*cos(radians((y-29.)*23.));
        v = 380.*exp(-y*y/245.) + 116.*jet*jet*smoothstep(12.,28.,y);
        radius = 60268000.;
    } else {
        float high = smoothstep(9.,60.,y);
        v = id == 799 ? mix(55.,-210.,high) : mix(-380.,240.,high);
        radius = id == 799 ? 25559000. : 24764000.;
    }
    float drift = degrees(v * 86400. / (radius * max(.25,cos(radians(y)))));
    // Keck polar tracers move nearly together from 62 to 83 N.
    return id == 799 ? mix(drift,-4.08*24.,smoothstep(54.,62.,lat)) : drift;
}

float cloud_luma(vec3 c) {
    return dot(c,vec3(.25,.60,.15));
}

float cloud_band(float distance_deg, float width) {
    float d = distance_deg/width;
    return exp(-d*d);
}

// Longitude is periodic. One turn of the weather clock is 540 days.
// Integer harmonics keep traveling structures continuous across that wrap.
vec2 cloud_circle(float longitude) {
    float a = radians(wrap_degrees(longitude));
    return vec2(cos(a),sin(a));
}

vec3 saturn_bands(vec2 p, float albedo) {
    float y = abs(p.y);
    vec3 haze = mix(vec3(.90,.805,.625),vec3(.57,.57,.53),smoothstep(6.,77.,y));
    float ochre = .68*cloud_band(y-8.,2.5) + cloud_band(y-18.,3.8)
                 + .76*cloud_band(y-31.,2.7) + .82*cloud_band(y-51.,4.);
    float pale = cloud_band(y-25.,3.6)+.7*cloud_band(y-38.,2.1);
    haze += vec3(.025,-.031,-.073)*ochre + vec3(.048,.057,.068)*pale;
    return haze + .73*(albedo-.75) + .012*sin(p.y*1.4) + .007*sin(p.y*3.7);
}

vec3 belt_color(sampler2D clouds, bool mapped, int id, vec2 p, float lod) {
    if (id == 599) return jovian_belt(clouds,mapped,p,lod);
    float y = abs(p.y);
    vec3 source = mapped ? cloud_sample(clouds,p,lod) : vec3(.70);
    if (id == 699) {
        // Suppress the fixed equatorial outbreak in the JPL mosaic.
        vec2 storm = vec2(wrap_degrees(p.x+29.),p.y-9.) / vec2(33.,12.);
        if (mapped && length(storm)<1.35)
            source = mix(cloud_sample(clouds,p+vec2(95,0),lod),source,
                         smoothstep(.61,1.35,length(storm)));
        return saturn_bands(p,cloud_luma(source));
    }
    if (id == 799) {
        // Retain weak OPAL bands without baking a summer cap into winter.
        float belt = cloud_band(y-15.,5.)+.72*cloud_band(y-33.,4.);
        return vec3(.57,.772,.813) + .18*(cloud_luma(source)-.83)
             - vec3(.045,.025,.009)*belt + .012*cos(.52*p.y+sin(.34*p.y));
    }
    // Blue-green lower deck. A broad, meandering dark band near 60 S
    // remains visible even at a minimum in high cloud activity.
    float south = cloud_band(p.y+59.+2.1*sin(radians(p.x)),3.2);
    float belt = cloud_band(y-19.,5.)+.75*cloud_band(y-46.,4.);
    return vec3(.48,.688,.805) + .48*(cloud_luma(source)-.62)
         - vec3(.053,.039,.014)*(belt+south) + .017*cos(p.y*.34);
}

// Long filaments of condensate form in patches. The warp is in the
// transported sheet so even the finest streaks follow the modeled jets.
vec3 methane_clouds(vec3 base, int id, vec2 q, vec2 xy, vec2 fold, float detail) {
    bool uranus = id == 799;
    float y = abs(q.y);
    float mid = cloud_band(y-34.,14.)+.58*cloud_band(y-49.,7.);
    float polar = cloud_band(q.y+69.,3.);
    float cover = uranus ? .56*mid : u_weather[3].x*mid+.68*polar;
    if (cover < .035) return base;
    cover *= smoothstep(.035,.12,cover);
    float field = solar_noise(vec3(xy*5.3,q.y*.25)+fold.x*.4);
    float crest = q.y + .57*fold.y + .32*fold.x;
    vec3 filament = vec3(xy*9.,crest*1.3);
    float ridge = solar_noise(filament);
    float cluster = smoothstep(.46,.84,field);
    float streak = smoothstep(.54,.88,ridge);
    float tops = cluster*cover*(.14+.80*streak);
    if (detail > 0. && tops > 0.) {
        // Compact clouds on Uranus, longer parallel streamers on Neptune.
        float length_scale = uranus ? 5.7 : 2.9;
        vec3 fine = filament*vec3(length_scale,length_scale,3.8)+ridge*.7;
        float wisps = solar_noise(fine);
        float billows = solar_noise(fine*2.7+fold.y);
        tops *= 1.+detail*(1.22*(wisps-.5)+.66*(billows-.5));
    }
    return mix(base, vec3(.99,1.,1.), min(1.,tops*(uranus ? .60 : .92)));
}

// Transport each cloud sheet over a bounded interval. Tilt and roll the
// folds with a smooth periodic stream function in the moving sheet.
// Its meridional component is strongest in the turbulent temperate belts.
vec3 cloud_sheet(sampler2D clouds, bool mapped, int id, vec2 p, float lod, float age,
                  float index, float speed, float activity, float detail) {
    float shift = mod(index,360.);
    float advance = id == 599 ? 1. : (id == 699 ? 6. : -3.);
    vec2 q = p - vec2(speed * age + shift * advance,0);
    float phase = radians(shift * 17.) + u_weather[1].w;
    float a = radians(36. * q.x) + phase + .8*sin(.53*q.y);
    float b = .62*q.y + sin(radians(19.*q.x)-phase);
    vec2 curl = vec2(sin(a)*cos(b), -cos(a)*sin(b));
    q += curl * (.36 + 1.22*activity) * age;
    // Use a cylinder so no warp or fine noise has a longitude seam.
    vec2 xy = vec2(cos(radians(q.x)),sin(radians(q.x)));
    vec3 point = vec3(xy*31.,q.y*.73);
    vec2 fold = vec2(solar_noise(point+vec3(cos(phase),sin(phase),0)),
                     solar_noise(point+13.1))-.5;
    q += fold * vec2(1.75,.95) * (.27+activity);
    vec3 color = belt_color(clouds,mapped,id,q,lod);
    if (id == 899 || id == 799)
        color = methane_clouds(color,id,q,xy,fold,detail);
    if (detail > 0.) {
        float idle = sin(u_solar_clock.y * (2.*PI*101./4096.) + point.z + 4.*fold.x);
        vec3 w = vec3(xy*104.,q.y*4.1) + vec3(fold*2.,idle*.033);
        float plume = solar_noise(w)-.5;
        float thread = solar_noise(w*3.3+plume*2.6)-.5;
        float contrast = id == 599 ? .044+.078*activity : (id == 699 ? .043 : .021);
        color += detail*contrast*(plume+.68*thread);
    }
    return color;
}

// Sample in elliptical coordinates. The material circulates while the
// surrounding collar remains aligned with the belt, including at phase wrap.
vec3 jovian_storm(sampler2D clouds, bool mapped, vec3 base, vec2 d, bool red, float lod, float detail) {
    float r = length(d);
    if (r >= 1.58) return base;
    float phase = red ? u_weather[1].y : u_weather[1].z;
    vec2 source = red ? RED_SOURCE : BA_SOURCE;
    vec2 scale = red ? vec2(8.35,4.0) : vec2(4.2,3.1);
    vec2 core = jovian_turn(d, -phase + .55*r*r);
    float idle = .025*sin(u_solar_clock.y * (2.*PI*101./4096.) + 7.*r);
    float swirl = solar_noise(vec3(core*5.,r*3.+idle))-.5;
    vec3 storm = red ? vec3(.83,.49,.29) : vec3(.85,.81,.74);
    if (mapped) {
        vec3 fixedRim = cloud_sample(clouds,source+scale*d,lod);
        vec3 rotating = cloud_sample(clouds,source+scale*core,lod);
        storm = mix(rotating,fixedRim,smoothstep(.71,1.12,r));
    }
    // Redder modern core than in the Cassini mosaic.
    if (red) {
        float pigment = 1.-.62*smoothstep(1.02,1.55,u_weather[0].w);
        storm += vec3(.066,-.085,-.083)*pigment*(1.-smoothstep(.63,1.04,r));
    }
    if (detail > 0.) {
        vec2 tangent = jovian_turn(core,1.4*r + .18*swirl);
        vec3 curve = vec3(tangent*17.,r*39. + swirl*3.);
        float wisps = solar_noise(curve)-.5;
        float fibers = solar_noise(curve*3.1+wisps*2.8)-.5;
        storm += detail*(.13*wisps+.085*fibers+.052*swirl);
    }
    return mix(base,storm,1.-smoothstep(1.05,1.58,r));
}

// A row of cloud complexes carried by one jet. Each cell gets a different
// latitude, size and life cycle. Confine the footprint inside its cell.
vec3 storm_row(vec3 base, vec2 p, float latitude, float drift, float count, float detail, bool saturn) {
    float y = p.y-latitude;
    if (abs(y)>9.) return base;
    float x = (p.x-mod(drift*u_weather[1].x,360.))*count/360.;
    float seed = solar_hash(vec3(mod(floor(x),count),latitude,4.));
    float phase = u_weather[1].w+seed*2.*PI;
    float life = smoothstep(-.86,.63,cos(phase));
    float size = (.67+.42*seed)*(.76+.24*life);
    vec2 d = vec2((fract(x)-.5)*360./count+3.*(seed-.5), y-5.*(seed-.5)-.45*sin(phase));
    vec2 extent = saturn ? vec2(3.65,1.74) : vec2(3.3,1.37);
    // Compensate for the convergence of meridians inside the hexagon.
    if (latitude > 70.) extent = vec2(7.7,1.28);
    d /= size*extent;
    float r = length(d);
    if (r >= 2.6 || life == 0.) return base;
    // Differential circulation rolls the wisps into the skirt of the oval.
    vec2 core = jovian_turn(d,sign(latitude)*(3.8/(1.+r*r)-u_weather[1].z));
    float billow = solar_noise(vec3(core*3.2,seed*7.))-.5;
    float fold = solar_noise(vec3(core*9.,r*11.)+billow*2.)-.5;
    float edge = r+.24*billow+.085*detail*fold;
    float center = 1.-smoothstep(.23,1.04,edge);
    float rim = cloud_band(edge-1.,.23);
    float spiral = (billow+.65*detail*fold)*(1.-smoothstep(1.,2.6,r));
    if (saturn) {
        float tone = seed < .52 ? -.115 : .106;
        return base + life*(tone*center + .055*rim + .114*spiral)*vec3(.90,1.,1.08);
    }
    // Methane ice peaks stand out against darker material on the flanks.
    float ice = max(0.,center*(.83+.65*billow)+.32*spiral);
    return mix(base,vec3(.97,1.,1.),life*ice*.66) - life*.034*rim;
}

// Voyager's northern ribbon at 42 N varies in amplitude. Smaller waves
// and adjacent eddies break up the bright and dark banks along its course.
vec3 saturn_jets(vec3 base, vec2 p, float detail) {
    float lat = abs(p.y);
    float flow = p.x-mod(17.*u_weather[1].x,360.);
    vec2 xy = cloud_circle(flow);
    float wave = sin(radians(14.*flow)+.9*sin(radians(5.*flow))+u_weather[1].w);
    float curl = solar_noise(vec3(xy*16.,p.y*.32))-.5;
    float dy = p.y-42. - (.9+.47*sin(u_weather[1].w))*wave - curl*1.8;
    float edge = cloud_band(dy,.70)-.86*cloud_band(dy-1.1,.84);
    base += vec3(.091,.084,.073)*edge;
    if (lat < 22.) {
        // Sheared, diffuse streamers within the fast equatorial jet.
        vec2 jet = cloud_circle(p.x-46.*u_weather[1].x);
        float plume = solar_noise(vec3(jet*8.,p.y*.48))-.5;
        float tail = solar_noise(vec3(jet*19.,p.y*2.1+plume*2.6))-.5;
        return base + (1.-smoothstep(16.,22.,lat))*(.069*plume+.048*tail);
    }
    if (lat > 65.) return base;
    float center = p.y > 0. ? 38. : -35.;
    float temperate = cloud_band(p.y-center,11.)*smoothstep(22.,29.,lat);
    vec3 lane = vec3(xy*10.,p.y*.86+curl*2.+.45*wave);
    float rolls = solar_noise(lane)-.5;
    float lace = solar_noise(lane*3.8+rolls*3.)-.5;
    base += temperate*(.103*rolls+.075*detail*lace);
    return storm_row(base,p,center,p.y > 0. ? 8. : -4.,13.,detail,true);
}

// Cassini saw two spiral arms and an inner convective wall in the
// approximately 8,000 km wide southern cyclone. No southern hexagon.
vec3 saturn_south(vec3 base, vec2 p, float detail) {
    float r = 90.+p.y;
    float angle = p.x-mod(285.*u_weather[1].x,360.);
    vec2 disk = cloud_circle(angle-21.*r)*r;
    float clouds = solar_noise(vec3(disk*.93,r))-.5;
    float turrets = solar_noise(vec3(disk*3.8,r*4.)+2.*clouds)-.5;
    float wall = r+.32*clouds;
    float arms = cos(2.*radians(angle)-.96*r+clouds);
    vec3 eye = mix(vec3(.33,.29,.24),base,smoothstep(2.6,4.6,wall));
    eye += (.078+.048*arms+.14*detail*turrets)*cloud_band(wall-3.9,.59);
    eye += (.104+.16*clouds)*cloud_band(wall-2.1,.39);
    float bank = smoothstep(.32,.97,arms)*smoothstep(3.,5.,wall);
    eye += .072*bank+.083*clouds+.047*detail*turrets;
    return mix(eye,base,smoothstep(7.,14.,r));
}

// Saturn's north polar jet follows a slowly drifting six-sided wave,
// while clouds stream around it. The central cyclone rotates faster.
vec3 saturn_pole(vec3 base, vec2 p, float detail) {
    if (p.y < -76.) return saturn_south(base,p,detail);
    float r = 90.-p.y;
    if (r > 21.) return base;
    float a = radians(p.x-u_weather[2].w);
    float sector = mod(a+PI/6.,PI/3.)-PI/6.;
    float border = r*cos(sector) - 14.;
    float flow = p.x-mod(48.*u_weather[1].x,360.);
    vec3 pos = vec3(cloud_circle(flow+8.*border),border*.16);
    float cloud = solar_noise(pos*8.)-.5;
    border += .39*cloud;
    float outside = smoothstep(-.9,.9,border);
    vec3 polar = mix(vec3(.38,.47,.46),vec3(.67,.63,.51),outside);
    polar += .092*exp(-pow(abs(border+.67)*1.8,2.)) + .09*cloud;
    polar += detail*.067*(solar_noise(pos*34.+cloud*2.)-.5);
    // A few small vortices travel around the inside of the jet.
    polar = storm_row(polar,vec2(flow,p.y),80.,0.,7.,detail,true);
    float swirl = solar_noise(vec3(cloud_circle(p.x-310.*u_weather[1].x+39.*r)*r,r))-.5;
    polar = mix(vec3(.34,.39,.38)+.15*swirl,polar,smoothstep(1.,6.,r));
    polar += .15*exp(-pow(abs(r-1.6)*2.2,2.));
    polar *= .65+.35*smoothstep(.5,1.35,r);
    return mix(polar,base,smoothstep(16.5,21.,r));
}

vec3 saturn_season(vec3 color, vec2 p, float season, float detail) {
    vec3 polar = saturn_pole(saturn_jets(color,p,detail),p,detail);
    // Summer haze warms the pole facing the Sun. The cyclone stays cool.
    float summer = clamp(season*2.2,-1.,1.) * sin(radians(p.y));
    polar += vec3(.094,.047,-.037)*summer*(1.-smoothstep(85.,89.,abs(p.y)));
    float age = u_weather[4].x;
    if (age >= 315.) return polar;
    float life = smoothstep(0.,14.,age)*(1.-smoothstep(175.,315.,age));
    float x = wrap_degrees(p.x-u_weather[4].z);
    float y = p.y-u_weather[4].y;
    float turbulence = solar_noise(vec3(cos(radians(x))*28.,sin(radians(x))*28.,y*.5));
    y += 1.9*(turbulence-.5);
    float head = exp(-.011*x*x-.17*y*y);
    float tail = exp(-.12*y*y) * (1.-smoothstep(0.,clamp(age*2.,.1,180.),abs(x)));
    return polar + life*(.24*head+.22*tail*(.4+turbulence));
}

// Keck/Gemini resolve 600–700 km cells in the northern polar region.
// Map them in a rotating tangent disk to keep their size near the pole.
float polar_cells(vec2 p, float detail) {
    vec2 pos = (90.-abs(p.y))*cloud_circle(p.x+147.*u_weather[1].x);
    vec3 coord = vec3(pos*.54, .45*sin(u_weather[1].w));
    float field = solar_noise(coord*.34);
    float cells = solar_noise(coord);
    float flecks = smoothstep(.67,.92,cells)*smoothstep(.38,.69,field);
    return (.031*(field-.5)+(.039+.062*detail)*flecks)*smoothstep(54.,63.,abs(p.y));
}

vec3 uranus_season(vec3 color, vec2 p, float season, float detail) {
    float lat = abs(p.y);
    float summer = smoothstep(.01,.94,season*sign(p.y));
    float flow = p.x+mod(68.*u_weather[1].x,360.);
    vec2 xy = cloud_circle(flow);
    float curl = solar_noise(vec3(xy*11.,lat*.34))-.5;
    float edge = 51.-9.*summer+.54*sin(radians(flow*8.))+1.2*curl;
    float cap = smoothstep(edge-6.,edge+14.,lat);
    float collar = cloud_band(lat-edge,1.68)-.48*cloud_band(lat-edge+2.7,1.45);
    float inner = smoothstep(63.,82.,lat);
    float lane = cloud_band(lat-edge-10.-curl,2.6);
    color += summer*(vec3(.164,.084,.031)*cap+.056*collar+.036*inner-.022*lane)
           + vec3(.012,.016,-.009)*abs(season);
    if (lat > 54.) color += polar_cells(p,detail)*(p.y > 0. ? 1. : .43);
    // Low-contrast scallops south of the equator move east relative to
    // the bulk rotation, independently of the polar cap and cloud tracers.
    if (lat < 14.) {
        float a = radians(p.x-mod(14.*u_weather[1].x,360.));
        float amplitude = .67+.31*sin(5.*a+u_weather[1].w);
        float wave = sin(27.*a+sin(6.*a)+.61*sin(3.*a+u_weather[1].w)+.6*curl);
        float y = p.y+5.1-amplitude*(wave+.33*wave*wave)+curl*1.26;
        color += vec3(.029,.025,.022)*amplitude*(cloud_band(y,.88)-.68*cloud_band(y+1.5,1.2));
    }
    float latitude = p.y > 0. ? 38. : -32.;
    return storm_row(color,p,latitude,p.y > 0. ? -57. : -29.,10.,detail,false);
}

// A narrow, persistent south polar cloud complex, even when the
// midlatitude streaks are scarce. Longitude and fine structure are modeled.
vec3 neptune_polar(vec3 base, vec2 p, float detail) {
    if (p.y > -50.) return base;
    float lon = p.x-mod(178.*u_weather[1].x,360.);
    float wave = sin(radians(lon*3.)+u_weather[1].w);
    float dy = p.y+69.5+.83*wave;
    float curl = solar_noise(vec3(cloud_circle(lon)*13.,dy*.71))-.5;
    float cap = smoothstep(68.,84.,-p.y);
    float band = cloud_band(dy+.72*curl,1.16);
    float center = wrap_degrees(lon-16.*wave);
    float spot = cloud_band(center,10.)*cloud_band(dy+curl,1.85);
    return base + vec3(-.048,-.063,-.037)*cap + (.04+.046*curl)*band
           + vec3(.33,.25,.16)*spot*(1.+detail*curl);
}

vec3 neptune_vortex(vec3 color, vec2 p) {
    float age = u_weather[3].y;
    float life = 1.-smoothstep(.55,1.,abs(age));
    if (life <= 0.) return color;
    vec2 q = vec2(wrap_degrees(p.x-u_weather[3].w),p.y-u_weather[3].z);
    q.y *= sign(u_weather[3].z);
    vec2 d = q/vec2(14.,5.8);
    float r = length(d);
    if (r > 4.) return color;
    vec2 core = jovian_turn(d,2.5/(1.+r*r)-u_weather[1].z);
    float curl = solar_noise(vec3(core*4.,sin(u_weather[1].w)));
    float filament = solar_noise(vec3(core*vec2(9.,21.),4.*r)+curl*2.)-.5;
    float dark = 1.-smoothstep(.48,1.23,r+.15*(curl-.5));
    // Bright companion clouds flank the vortex.
    float cap = exp(-.015*(q.x-8.)*(q.x-8.)-.31*pow(abs(q.y-5.-curl),2.));
    float trail = exp(-.003*(q.x+11.)*(q.x+11.)-.72*pow(abs(q.y+5.+curl),2.));
    float streamer = (.21*cap+.17*trail)*(.93+.59*filament+.35*(curl-.5));
    vec3 shade = vec3(.145,.127,.081)*dark*(1.+.31*filament);
    return color + life*(streamer-shade);
}

vec3 giant_clouds(sampler2D clouds, bool mapped, int id, vec3 normal, vec3 sun, float pixel) {
    vec3 equator = giant_basis(id)*normal;
    float spin = id == 599 ? u_weather[0].x :
                 (id == 699 ? u_weather[2].x : (id == 799 ? u_weather[2].y : u_weather[2].z));
    vec2 p = vec2(degrees(atan(equator.y,equator.x))-spin,
                  degrees(asin(clamp(equator.z,-1.,1.))));
    float width = mapped ? float(textureSize(clouds,0).x) : 3600.;
    float lod = log2(max(1.,width*pixel/(2.*PI)));
    float detail = 1.-smoothstep(.001,.008,pixel);
    vec2 red = vec2(wrap_degrees(p.x-u_weather[0].y),p.y+20.05)/vec2(6.0*u_weather[0].w,3.9);
    vec2 ba = vec2(wrap_degrees(p.x-u_weather[0].z),p.y+29.1)/vec2(4.2,3.1);
    vec2 behind = (red+vec2(2.8,-.82))*vec2(.46,1.1);
    float wake = exp(-dot(behind,behind));
    float activity = max(wake,smoothstep(20.,40.,abs(p.y))) * (1.-smoothstep(65.,83.,abs(p.y)));
    if (id == 699) activity = .17 + .64*cloud_band(abs(p.y)-37.,14.);
    if (id == 799) activity = .18;
    if (id == 899) activity = .34;
    float speed = cloud_drift(id,p.y);
    // Stagger the handover around the sphere so the entire disk never
    // dissolves together. Adjacent sheets agree exactly at the boundary.
    float offset = .27*sin(radians(5.*p.x)+p.y*.14) + .16*cos(p.y*.38);
    // Faster jets need shorter histories to avoid excessive shear.
    float rate = id == 599 ? 1. : (id == 699 ? 3. : 6.);
    float generation = u_weather[1].x * rate + offset;
    float k = floor(generation), f = fract(generation);
    float interval = 1.5/rate;
    float age = interval*(f-offset);
    vec3 a = cloud_sheet(clouds,mapped,id,p,lod,age,k,speed,activity,detail);
    vec3 b = cloud_sheet(clouds,mapped,id,p,lod,age-interval,k+1.,speed,activity,detail);
    vec3 color = mix(a,b,smoothstep(.08,.92,f));
    float season = (giant_basis(id)*sun).z;
    if (id == 699) return saturn_season(color,p,season,detail);
    if (id == 799) return uranus_season(color,p,season,detail);
    if (id == 899) return neptune_vortex(neptune_polar(color,p,detail),p);
    // Anchor Cassini's turbulent SEB wake to the west of the oval.
    // Small folds travel through it without moving the parent structure.
    if (mapped && wake > .015 && red.x < 0.) {
        vec2 tail = red*vec2(6.9,3.9);
        float flow = u_weather[1].y;
        tail += vec2(1.05*sin(.72*tail.x+flow),.45*cos(.96*tail.x+flow));
        vec3 trail = cloud_sample(clouds,RED_SOURCE+tail,lod);
        color = mix(color,trail,.76*smoothstep(.015,.8,wake)*smoothstep(.9,1.55,-red.x));
    }
    // Keep the long-lived southern chain of white ovals together.
    if (mapped && abs(p.y+36.8)<3.2) {
        vec2 train = p - vec2(2.*u_weather[1].x,0);
        color = mix(color,cloud_sample(clouds,train,lod),
                    1.-smoothstep(1.05,3.2,abs(p.y+36.8)));
    }
    color = jovian_storm(clouds,mapped,color,ba,false,lod,detail);
    color = jovian_storm(clouds,mapped,color,red,true,lod,detail);
    return max(color,vec3(0.));
}
