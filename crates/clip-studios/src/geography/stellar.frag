#version 330 core
// Local system over the ordinary camera. Rays and poles are equatorial J2000.
in vec2 v_ndc;
out vec4 frag;
uniform mat3 axes;
uniform vec2 fov,clock_time;
uniform float pixel;
uniform vec3 pole;
uniform int count;
uniform bool lens;
uniform sampler2D background;
uniform vec4 disks[12], model[12], companion[12];
const float PI=3.14159265359;
const float TAU=2.*PI;
#include <celestial>
#include <regolith>

const int STAR=0, PLANET=1, BROWN=2, HOLE=3, JET=4, PULSAR=5, MAGNETAR=6,
    NURSERY=7, SHELL=8, CONTACT=9, ACCRETOR=10, DONOR=11, WIND=12,
    CARBON=13, ERUPTIVE=14, FLARE=15, DARK=16;
float sq(float x){return x*x;}
float bell(float x){return exp(-x*x);}
mat2 turn(float a){return mat2(cos(a),sin(a),-sin(a),cos(a));}
#include <stellar_disks>
vec3 tint(float t){
    if(t<=0.)return SOL_TINT;
    vec3 warm=mix(vec3(1.,.21,.047),SOL_TINT,smoothstep(1800.,5772.,t));
    return mix(warm,vec3(.46,.66,1.),smoothstep(5772.,14200.,t));
}

// Surface brightness is an illustrative X-ray temperature map in a rotating
// magnetic frame. Returning particles heat asymmetric polar arcs. Magnetars
// add narrow hot current sheets following a distorted surface field.
vec3 neutron_surface(vec3 n,float mu,float aa,bool magnetar){
    vec2 uv=n.xy;
    float side=sign(n.z);
    vec2 q=uv+side*vec2(.086,-.063);
    q.x+=.48*q.y*q.y*side;
    vec3 bend=vec3(solar_noise(n*3.7),solar_noise(n*4.1+47.),solar_noise(n*4.9-7.))-.5;
    vec3 flow=n+.18*bend;
    float broad=mist(flow*5.);
    float fine=1.-smoothstep(.006,.087,aa/max(mu,.15));
    float threads=mist(flow*vec3(39.,24.,8.)+broad*3.);
    float grain=(solar_noise(flow*131.+threads*4.)-.5)*fine;
    float ring=length(q*vec2(1.,.71))-.19-.05*(broad-.5);
    float arc=bell(ring/.052)*smoothstep(-.18,.12,q.x*side);
    float cap=bell(length(q*vec2(1.,.62))/.22);
    float heat=(.67*cap+arc)*(.92+.14*side);
    float bands=.53+.47*cos(32.*flow.z+6.*broad+1.8*threads);
    float strata=.61*broad+.33*threads+.06*bands+.13*grain;
    float crust=solar_noise(flow*6.+.85*vec3(threads,broad,flow.y));
    float seams=exp(-abs(crust-.49)*38.)*smoothstep(.34,.61,broad);
    vec3 deep=magnetar ? vec3(.11,.025,.15) : vec3(.016,.047,.16);
    vec3 mid=magnetar ? vec3(.83,.16,.095) : vec3(.065,.45,.86);
    vec3 hot=magnetar ? vec3(1.,.68,.21) : vec3(.35,.91,1.);
    float flux=.13+.68*strata+.21*abs(n.z)+heat;
    flux+=magnetar ? .61*seams+.19*bands*threads : .07*threads;
    vec3 color=mix(deep,mid,smoothstep(.18,.85,flux));
    color=mix(color,hot,smoothstep(.74,1.16,flux));
    color=mix(color,vec3(1.,.99,.96),smoothstep(1.13,1.61,flux));
    return color*(.65+.35*sqrt(mu)) + .16*hot*bell(mu/.17);
}

vec4 neutron(vec3 ray,vec3 p,float phase,float aa,bool magnetar){
    float r=length(p);
    if(r>9.)return vec4(0);
    mat3 spin=basis(pole)*mat3(turn(-phase));
    vec3 m=spin*normalize(vec3(1.,0.,.79));
    vec3 side=spin[1];
    mat3 magnetic=mat3(side,cross(m,side),m);
    float mu=sqrt(max(0.,1.-r*r));
    // Approximate light bending, cos(alpha) = u + (1-u)cos(psi).
    // The rim therefore sees past the geometric equator.
    float cosPsi=(mu-.34)/.66;
    vec3 n=p*sqrt(max(0.,1.-cosPsi*cosPsi))/max(r,.00001)-ray*cosPsi;
    float disk=1.-smoothstep(1.-aa*.65,1.+aa*.65,r);
    vec3 base=vec3(0.);
    if(disk>0.)base=neutron_surface(n*magnetic,mu,aa,magnetar);
    vec3 plane=p*magnetic;
    float across=length(plane.xy);
    float axial=abs(plane.z);
    // Project the magnetic axis into the view. Core plus soft fan, fading
    // where the projected axis points straight into the camera.
    vec3 normal=cross(ray,m);
    float lateral=abs(dot(p,normal))/max(.001,length(normal));
    float beam=(bell(lateral/(.04+.041*r))+.21*bell(lateral/(.12+.17*r)))
              *exp(-.245*r)*smoothstep(.72,1.2,r)*smoothstep(.0,.25,length(normal));
    float field=sq(across/max(r,.001))/max(r,.001);
    float knots=mist(plane*2.4);
    float arcs=pow(.5+.5*cos(48.*field+knots*2.),10.)*exp(-.68*r)*smoothstep(.1,.6,across);
    float rim=exp(-max(0.,r-1.)*6.)*(.30+.41*knots+.38*axial);
    vec3 light=magnetar?vec3(1.,.36,.13):vec3(.19,.61,1.);
    vec4 corona=glow(light,(1.55*beam+.72*arcs+rim+.19*exp(-r))*(1.-smoothstep(6.,9.,r)));
    return over(vec4(base*disk,disk),corona);
}

// Fast white-light ribbons and longer cooling arches share footpoints.
// Use the same body rotation and front-surface depth as stellar_surface.
vec4 flare_region(vec3 p,vec3 ray,float phase,float aa){
    float r=length(p);
    if(r>1.84 || aa>.23)return vec4(0.);
    p.xy=turn(-phase)*p.xy;
    ray.xy=turn(-phase)*ray.xy;
    float front=r<1. ? -sqrt(1.-r*r) : 2.;
    vec3 surface=p+ray*front;
    float cycle=clock_time.y/4096.;
    vec3 light=vec3(0.);
    for(int j=0;j<5;j++){
        float id=float(j);
        float lon=id*2.4+.41, z=.61*sin(3.72*id+.92);
        vec3 anchor=vec3(sqrt(1.-z*z)*vec2(cos(lon),sin(lon)),z);
        vec3 east=vec3(-sin(lon),cos(lon),0.);
        vec3 axis=normalize(east+.67*sin(1.81*id+.5)*cross(anchor,east));
        vec3 delta=anchor-p;
        if(dot(anchor,ray)>.72 || length(delta-ray*dot(delta,ray))>.88)continue;
        float age=fract(cycle*(171.+id*23.)+.27*id+.92);
        float rise=smoothstep(.015,.064,age);
        float flash=rise*exp(-max(0.,age-.064)*19.);
        float decay=rise*exp(-max(0.,age-.064)*5.8)*(1.-smoothstep(.69,.97,age));
        float span=.145+.055*sin(id*4.)+.065*decay;
        if(r<1.){
            vec3 d=surface-anchor;
            vec2 q=vec2(dot(d,axis),dot(d,cross(anchor,axis)));
            float split=abs(q.x+.013*sin(89.*q.y))-.82*span;
            float ribbon=bell(split/(.021+aa))*bell(q.y/.091)*smoothstep(.6,.91,dot(surface,anchor));
            float facula=bell(length(d)/.24);
            float strands=mist(surface*53.);
            light+=vec3(.63,.82,1.)*(ribbon*(flash*4.8+decay)*(.5+strands)+facula*flash*2.12)
                  +vec3(1.,.25,.095)*facula*decay*strands;
        }
        float loops=solar_arcade(anchor,axis,span,age*12.+id,p,ray,front,aa,decay);
        light+=mix(vec3(.98,.15,.065),vec3(.51,.79,1.),min(1.,flash+.63*decay))
              *loops*(.28+2.95*decay);
    }
    vec3 rgb=1.-exp(-light*(1.-smoothstep(.06,.23,aa)));
    return vec4(rgb,max(rgb.r,max(rgb.g,rgb.b)));
}

vec3 brown_dwarf(vec3 n,vec4 props){
    vec3 local=n* basis(pole);
    local.xy=turn(TAU*props.w)*local.xy;
    float earth=props.y*109.2;
    float temp=props.z;
    float warp=mist(4.*local+vec3(earth,0,0));
    float drift=.22*sin(clock_time.y*TAU*(69./4096.)+local.z*7.);
    float cloud=mist(13.*local+vec3(warp*3.,warp*4.,drift));
    float fine=mist(62.*local+cloud*5.);
    float z=local.z+.094*(cloud-.5)+.016*(fine-.5);
    float band=.46+.22*sin(z*36.+warp*6.)+.13*sin(z*98.+fine*4.)+.4*(cloud-.5);
    vec3 deep=mix(vec3(.145,.11,.22),vec3(.33,.082,.045),smoothstep(380.,1400.,temp));
    vec3 top=mix(vec3(.51,.77,.87),vec3(1.,.66,.32),smoothstep(400.,1300.,temp));
    return mix(deep,top,smoothstep(.07,.97,band+.45*(warp-.4)+.12*fine));
}

// Appearance from prepare_stellar.py: material family, reflectivity and
// cloud proxies, synchronous spin score. Pole and seed follow depth sorting.
uniform vec4 appearance[12], planet_axis[12];
uniform float host_temp;

vec3 planet_color(int i, vec3 n, vec3 sun, float aa, float mu){
    vec4 look=appearance[i], axis=planet_axis[i];
    int family=int(look.x);
    float temp=model[i].z;
    vec3 seed=rock_seed(axis.w);
    vec3 up=length(axis.xyz)>.5 ? axis.xyz : pole;
    mat3 frame=basis(up);
    vec3 east=cross(up,sun);
    bool locked=look.w>=.5 && length(east)>.001;
    if(locked){
        east=normalize(east);
        frame=mat3(cross(east,up),east,up);
    }else{
        frame=frame*mat3(turn(TAU*model[i].w));
    }
    vec3 p=n*frame;
    float day=dot(n,sun);
    float warp=mist(3.2*p+seed);
    float rock=mist(8.*p+seed.zxy+2.4*warp);
    float weather=sin(.72*clock_time.x+5.*p.z+seed.x);
    float clouds=mist(12.*p+seed.yzx+vec3(3.*warp,4.*warp,.34*weather));
    float fine=mist(57.*p+5.*clouds+seed);
    float hot=locked ? smoothstep(-.25,1.,day) : 1.-p.z*p.z;
    vec3 base, emission=vec3(0.);
    if(family>=4){
        float z=p.z+.096*(clouds-.5)+.022*(fine-.5);
        float phase=seed.y+.83*weather;
        float bands=.48+.19*sin(31.*z+6.*warp+phase)+.12*sin(96.*z+4.*fine)+.4*(clouds-.5);
        vec3 deep=mix(vec3(.24,.43,.52),vec3(.68,.38,.21),smoothstep(220.,900.,temp));
        vec3 high=vec3(.98,.88,.73);
        if(family==4)deep=mix(vec3(.36,.52,.58),vec3(.71,.54,.38),smoothstep(350.,860.,temp));
        if(family==5)deep=vec3(.075,.38,.61);
        if(family==7)deep=mix(vec3(.32,.23,.27),vec3(.74,.35,.16),hot);
        if(family==8){deep=vec3(.025,.14,.56);high=vec3(.19,.51,.93);}
        float cover=smoothstep(.42,.96,bands+.63*(look.z-.44));
        base=mix(deep,high,cover)*(.83+.3*fine);
        emission=vec3(1.,.26,.065)*smoothstep(1500.,3200.,temp)*(.15+.72*hot)*(.63+.5*bands);
    }else if(family>0){
        // The cold class illustrates possible frost, never inferred oceans.
        float ice=family==3 ? 1.-smoothstep(146.,250.,temp+74.*(hot-.5)+92.*(rock-.5)) : 0.;
        base=mix(vec3(.36,.29,.25),vec3(.85,.76,.62),smoothstep(.21,.79,rock));
        base=mix(base,vec3(.81,.88,.94)*(.73+.42*warp),ice);
        float airless=1.-smoothstep(.0,.18,look.z);
        float relief=regolith(p,sun*frame,seed,aa/max(.15,mu));
        base*=max(.25,1.+relief*(.24+.56*airless)*(1.-.72*ice));
        float cover=smoothstep(.52,.74,clouds+.19*(fine-.5)+.09*hot);
        base=mix(base,vec3(.94,.91,.86),cover*min(1.,look.z*3.));
        if(family==2){
            float heat=smoothstep(1050.,2000.,temp)*smoothstep(.14,.92,hot+.72*(rock-.5));
            emission=vec3(1.,.26,.028)*heat*(.32+smoothstep(.43,.69,fine));
        }
    }else{
        // No composition constraint. Avoid implying a specific surface.
        base=vec3(.62,.59,.56)*(.66+.68*warp+.24*(rock-.5));
    }
    float brightness=.39+.85*sqrt(look.y);
    vec3 incident=mix(vec3(1.),tint(host_temp),.43);
    vec3 lit=base*brightness*incident*(.105+.95*sqrt(max(0.,day)));
    vec3 limb=vec3(.27,.43,.58)*pow(1.-mu,3.)*smoothstep(-.4,.4,day)*look.z;
    return lit+limb+emission;
}

// Each remnant uses an independent emissivity field in a rotating 3D frame.
// The phase of the noise is fixed in expanding coordinates.
vec4 shell(vec3 p,vec3 ray,float year){
    if(length(p)>1.28)return vec4(0);
    mat3 frame=basis(pole);
    p=p*frame;
    ray=ray*frame;
    vec3 sum=vec3(0);
    float jitter=solar_hash(vec3(gl_FragCoord.xy,1.));
    for(int i=0;i<60;i++){
        vec3 q=p+ray*((float(i)+jitter)*.041-1.23);
        float d=length(q);
        if(d>1.28)continue;
        float n=mist(q*4.+year*.001);
        float f=solar_noise(q*19.+3.*n);
        float vein=bell((f-.53)*19.);
        float shock=bell((d-.85-.24*(n-.5))/.036);
        float filament=bell((d-.75-.48*(n-.5)-.1*f)/.078)*(.14+vein);
        if(year>1980.){
            float ring=bell((length(q.xy)-.48)/.045)*bell(q.z/.045);
            float twin=bell((length(q.xy)-.68)/.038)*bell((abs(q.z)-.46)/.044);
            sum+=vec3(1.,.52,.23)*ring*(.2+3.*f*f)+vec3(.48,.52,1.)*twin*.48;
            sum+=vec3(.44,.76,1.)*bell(d/.21)*n*vein;
        }else if(year<0.){
            float strand=bell((f-.47)*9.);
            sum+=(vec3(.16,.81,.93)*shock*strand+vec3(1.,.22,.065)*filament*.44)*smoothstep(.36,.68,n);
        }else if(year<1200.){
            float torus=bell(q.z/.085)*bell((length(q.xy)-.26)/.15);
            sum+=vec3(1.,.43,.16)*filament*(.33+1.5*f)+vec3(.15,.62,1.)*(.075*bell(d/.51)+.46*torus);
        }else if(year<1600.){
            sum+=vec3(.23,.53,1.)*bell((d-.93-.07*n)/.017)*.42+vec3(.97,.38,.11)*filament*(.2+n);
        }else{
            float plumes=bell(length(q.xy)/.12)*bell((abs(q.z)-.89)/.17);
            sum+=vec3(.27,.74,.83)*(shock*.26+plumes*f)+vec3(1.,.37,.13)*filament*2.*n;
        }
    }
    vec3 light=1.-exp(-sum*.65);
    return vec4(light,max(light.x,max(light.y,light.z)));
}


vec4 atmosphere(vec3 p,vec3 ray,float r,int kind,float phase){
    float noise=mist(normalize(p+vec3(.0001))*8.+phase);
    if(kind==CARBON){
        float shells=.5+.5*cos(25.*r-3.*noise-2.*phase);
        return glow(vec3(.95,.29,.087),(.13+.38*shells)*noise*exp(-1.3*abs(r-1.)));
    }
    if(kind==WIND||kind==ERUPTIVE){
        float rays=pow(noise,3.);
        float outflow=(.4+.6*rays)*(1.2+.52*sin(20.*r-phase*2.+noise*7.));
        vec3 projected=pole-ray*dot(ray,pole);
        vec3 z=p-projected*dot(p,projected)/max(.001,dot(projected,projected));
        float lobe=bell((length(z)-.46*r)/.19)*smoothstep(1.,1.6,r);
        if(kind==ERUPTIVE)return glow(vec3(.99,.49,.2),lobe*outflow*bell((r-1.8)/.9));
        return glow(vec3(.49,.72,1.),outflow*exp(-1.85*abs(r-1.)));
    }
    if(kind==ACCRETOR){
        float tilt=max(.12,abs(dot(ray,pole)));
        float ring=length(vec2(length(p-pole*dot(p,pole)),dot(p,pole)/tilt));
        return glow(vec3(.53,.72,1.),(.65+.35*noise)*smoothstep(.9,1.2,ring)*(1.-smoothstep(1.2,5.,ring)));
    }
    return vec4(0);
}

vec4 component(int i,vec3 ray){
    vec4 disk=disks[i], params=model[i];
    vec3 c=disk.xyz;
    float facing=dot(c,ray);
    if(facing<=0.)return vec4(0);
    int kind=int(params.x);
    vec3 across=cross(ray,cross(ray,c));
    float theta=length(across);
    float angle=disk.w;
    if(angle<0.)return vec4(0);
    if(kind==SHELL && angle<=0.)return glow(vec3(1.,.87,.7),2.*bell(theta/(pixel*3.)));
    if(theta>max(9.*pixel,angle*26.))return vec4(0);
    // Smooth markers remain pickable at orbital scales. Never inflate the
    // physical hit radius used for the surface, occultation or size readout.
    vec3 color=tint(params.z);
    if(angle<2.5*pixel){
        if(kind==PLANET)color=vec3(.44,.75,1.);
        if(kind==DARK||kind==HOLE||kind==JET)color=vec3(1.,.52,.19);
        return glow(color,2.35*bell(theta/(pixel*2.25)));
    }
    float r=theta/angle;
    vec3 p=across/angle;
    if(kind==HOLE||kind==JET||kind==DARK)return black_hole(ray,c,p,angle,kind);
    if(kind==PULSAR||kind==MAGNETAR)return neutron(ray,p,TAU*params.w,pixel/angle,kind==MAGNETAR);
    if(kind==SHELL)return shell(p,ray,companion[i].w);
    if(kind==NURSERY)return nursery(p,ray,false);
    if(r>5.)return vec4(0);
    vec3 partner=companion[i].xyz;
    if(kind==PLANET||kind==BROWN){
        float aa=pixel/angle;
        if(r>1.+aa)return vec4(0);
        float mu=sqrt(max(0.,1.-r*r));
        vec3 n=normalize(p-ray*mu);
        vec3 light=normalize(partner+vec3(.00001));
        vec3 albedo=kind==BROWN ? brown_dwarf(n,params)*(.43+.57*mu)
                               : planet_color(i,n,light,aa,mu);
        return vec4(albedo,1.)*(1.-smoothstep(1.-aa,1.+aa,r));
    }
    if(kind==CONTACT||kind==DONOR){
        float along=dot(p,normalize(partner));
        angle*=1.+(kind==CONTACT?.28:.18)*smoothstep(.05,1.,along);
    }
    if(kind==CARBON)color=vec3(1.,.084,.019);
    vec4 diskColor=stellar_surface(ray,c,angle,clock_time,color,vec4(params.yz,.73,1.),TAU*params.w);
    if(kind==FLARE)return over(flare_region(p,ray,TAU*params.w,pixel/angle),diskColor);
    if(kind==DONOR)return over(diskColor,gas_stream(p,ray,partner,pole,clock_time));
    if(kind==STAR||kind==CONTACT)return diskColor;
    return over(atmosphere(p,ray,r,kind,TAU*params.w),diskColor);
}
void main(){
    vec3 ray=axes*normalize(vec3(v_ndc*fov,-1.));
    vec4 sum=vec4(0);
    for(int i=0;i<count;++i){
        sum=over(sum,component(i,ray));
        if(sum.a>.9999)break;
    }
    frag=sum;
}
