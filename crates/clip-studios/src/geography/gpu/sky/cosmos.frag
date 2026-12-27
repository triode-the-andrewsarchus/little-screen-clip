#version 330 core
#include <disk>
uniform sampler2D u_density;
uniform sampler2D u_neighbors;
flat in vec4 v_profile;
flat in vec3 v_offset;
uniform sampler3D u_dust;
uniform int u_mode;
uniform vec3 u_eye;
flat in vec3 v_origin;
flat in vec3 v_model;
in vec3 v_ray;
noperspective in vec2 v_corner;
out vec4 color;

#include <spiral>

vec3 local_dust(vec3 ray,float jitter){
    vec2 limits=interval(ray,vec3(1));
    if(limits.y<=limits.x) discard;
    float step_size=(limits.y-limits.x)/64.;
    vec3 p=v_origin+ray*(limits.x+jitter*step_size);
    vec3 sum=vec3(0);
    float trans=1.;
    for(int i=0;i<64;i++,p+=ray*step_size){
        float d=textureLod(u_dust,p*.5+.5,0.).r;
        float alpha=d*d*step_size*6.;
        sum+=trans*alpha*mix(vec3(.17,.32,.51),vec3(1.,.60,.31),smoothstep(.25,.85,d));
        trans*=exp(-alpha*1.6);
    }
    return sum;
}

// Smooth noise in the remnant's frame, stable when the camera moves.
float mottling(vec3 p){
    vec3 f=fract(p);
    f=f*f*(3.-2.*f);
    float cell=dot(floor(p),vec3(1,157,113));
    vec4 corners=cell+vec4(0,1,157,158);
    vec4 v=mix(fract(sin(corners)*43758.5),fract(sin(corners+113.)*43758.5),f.z);
    vec2 row=mix(v.xz,v.yw,f.x);
    return mix(row.x,row.y,f.y);
}

// Low surface brightness remnant with a compact core and tidal wings.
// Find the closest point along the forward ray in scaled body coordinates.
vec3 sagittarius(vec3 ray){
    vec3 scale=vec3(1.,2.4,3.1);
    vec3 d=normalize(ray*scale);
    vec3 eye=v_origin*scale;
    vec3 p=eye-d*min(dot(eye,d),0.);
    float x=p.x;
    p.yz-=vec2(.24,-.38)*x*abs(x);
    float r=length(p);
    if(r>1.15) discard;
    float knots=mottling(17.*p+5.);
    float grain=mottling(93.*p);
    float resolved=smoothstep(90.,420.,v_model.y);
    float body=.175*pow(1.+16.*r*r,-2.)*(.52+.85*knots);
    float wings=.049*exp(-length(p.yz)*9.-abs(x)*1.8)*(.25+1.5*knots);
    float core=.43*exp(-r*115.);
    vec3 light=vec3(1.,.83,.68)*(body+wings)*(1.+resolved*(grain-.5)*1.65);
    return (light+vec3(1.,.96,.87)*core)*(1.-smoothstep(.76,1.15,r));
}

// Fit the observed sky ellipse directly. Line-of-sight depth, substructure
// and individual stellar associations are modeled in the local frame.
vec3 satellite(vec3 ray){
    float kind=v_model.x;
    float seed=v_model.z;
    float ratio=max(.1,v_profile.w);
    float depth=mix(.58,.98,fract(seed*.357))*ratio;
    vec3 scale=vec3(1.,1./ratio,1./depth);
    vec3 d=normalize(ray*scale);
    vec3 eye=v_origin*scale;
    vec3 p=eye-d*min(dot(eye,d),0.);
    float r=length(p);
    if(r>=1.) discard;
    float a=fract(.013*seed);
    vec3 origin=vec3(fract(seed*.27),a,fract(seed*.61))*27.;
    // Sample on an oblique plane through the ellipsoid. Rotate each
    // octave and warp its sampling coordinates to avoid grid-aligned cells.
    vec2 uv=vec2(dot(p,vec3(.83,.52,.43)),dot(p,vec3(-.61,.89,.71)));
    uv=turn(seed)*uv+origin.xy;
    vec2 drift=vec2(cloudNoise(uv*3.),cloudNoise(uv*4.+13.))-.5;
    uv+=drift*.092;
    float knots=.53*cloudNoise(uv*6.)+.3*cloudNoise(turn(.75)*uv*14.)+.17*cloudNoise(uv*39.);
    float grain=.55*cloudNoise(turn(.49)*uv*126.)+.45*cloudNoise(uv*285.);
    float irregular=kind==2. || (kind>=13. && kind<=15.) || kind==17. || kind==35.?1.:0.;
    float skew=irregular*(knots-.5)*.23;
    float radius=length(p+vec3(skew,-skew,.0));
    float profile=pow(1.+16.*radius*radius,-2.);
    float cusp=max(0.,v_profile.y-1.1);
    profile+=cusp*.25*exp(-radius*41.);
    float youth=irregular*(.18+.82*v_profile.z);
    if(kind==11.) profile=1.45*exp(-4.5*pow(r,.61))+1.3*exp(-r*66.); // M32
    if(kind==12.) {profile+=.38*exp(-r*85.); youth=.15;} // NGC 205
    if(kind==13.) { // Sextans A: roughly rectangular stellar distribution
        float box=length(p*p);
        profile=.69*exp(-10.*box);
        youth*=1.4;
    }
    if(kind==14.) profile*=.65+.85*exp(-5.*length(p.yz));
    if(kind==15.) youth*=2.4; // IC 10 starburst
    if(kind==16.) profile+=.25*exp(-12.*length(p.yz)-2.2*abs(p.x));
    if(kind==17.) youth*=.36;
    if(kind==18.) profile=exp(-r*6.7)+.1*exp(-28.*r);
    float resolved=smoothstep(35.,360.,v_model.y);
    float clumps=pow(1.55*knots,4.)*(.25+grain*1.5);
    vec3 old=mix(vec3(.98,.76,.58),vec3(.88,.84,.78),a);
    vec3 light=old*(.76+.32*knots)+vec3(.42,.69,1.)*youth*clumps;
    light+=vec3(.85,.18,.26)*youth*pow(smoothstep(.53,.85,knots),3.);
    light*=1.+(grain-.5)*resolved*mix(.7,1.45,irregular);
    float exposure=v_profile.x*.66+resolved*(.41+.25*v_profile.x);
    return (1.-exp(-light*profile*exposure))*(1.-smoothstep(.72,1.,r));
}

// Near-infrared geometry plus arm family from S4G. Integrate across
// the inclined slab to keep the dust on the near side when viewed edge-on.
vec3 spitzer(vec3 ray){
    vec2 hit=interval(ray,vec3(1.,1.,.22));
    if(hit.y<=hit.x) discard;
    float kind=v_model.x, seed=v_model.z;
    float ds=(hit.y-hit.x)/20.;
    vec3 p=v_origin+ray*(hit.x+ds*.5);
    vec3 sum=vec3(0), trans=vec3(1.);
    for(int i=0;i<20;i++,p+=ds*ray){
        float r=length(p.xy);
        if(r>=1.) continue;
        float h=abs(p.z);
        float fall=1.-smoothstep(.64,1.,r);
        float arm=ridges(p.xy,r,kind,seed)*smoothstep(.05,.27,r)*fall;
        float speck=cloudNoise(turn(.79)*p.xy*82.+seed);
        float knots=cloudNoise(p.xy*32.+seed);
        float lane=exp(-h*94.)*arm*(.32+speck);
        float disk=exp(-r*1.68/max(.12,v_profile.z)-h*27.)*fall;
        vec2 b=turn(seed*2.)*p.xy/vec2(.42,.085);
        float bar=v_profile.y*exp(-dot(b,b)-h*34.);
        float core=exp(-length(p*vec3(1.,1.,1.65))*(kind==33.?10.:17.));
        vec3 stars=vec3(1.,.78,.55)*(disk*11.+bar*8.+core*19.);
        stars+=vec3(.50,.72,1.)*lane*(15.+41.*speck);
        stars+=vec3(1.,.25,.34)*lane*95.*smoothstep(.59,.85,knots);
        sum+=ds*trans*stars;
        trans*=exp(-ds*(vec3(36.,60.,78.)*lane+8.*disk));
    }
    return 1.-exp(-sum);
}

// Faint stellar envelope. A tilted triaxial accreted component for the
// Galaxy and a more nearly spherical envelope around M31.
vec3 halo(vec3 ray){
    bool mw=v_model.x==21.;
    vec3 o=v_origin, d=ray;
    if(mw) {o.xz=turn(.44)*o.xz; d.xz=turn(.44)*d.xz;}
    vec3 scale=mw?vec3(1.,1.26,1.46):vec3(1.,1.,1.16);
    vec3 dir=normalize(d*scale);
    vec3 p=o*scale-dir*min(0.,dot(o*scale,dir));
    float r=length(p);
    if(r>1.) discard;
    float fall=.036/(1.+32.*r*r)*(1.-smoothstep(.4,1.,r));
    vec3 result=vec3(1.,.82,.62)*fall*(.72+.58*mottling(p*61.));
    if(mw){
        // Two false-color lobes, each extending ~7.7 kpc from the center.
        vec3 inv=vec3(29.,29.,22.);
        vec3 a=normalize(ray*inv);
        for(int i=-1;i<=1;i+=2){
            vec3 b=(v_origin-vec3(0,0,.045*float(i)))*inv;
            float u=length(b-a*min(dot(a,b),0.));
            float shell=exp(-55.*(u-.84)*(u-.84))+.35*(1.-smoothstep(.3,1.,u));
            result+=vec3(.51,.32,1.)*.065*shell;
        }
    }
    return result*smoothstep(.07,.26,length(v_origin))*smoothstep(16.,80.,v_model.y);
}

// Model the gas in fixed ICRS kpc. Fade out below resolution rather than
// turning the integration kernels into a dotted string of point sources.
vec3 magellanic(vec3 ray){
    vec3 p=v_origin-ray*min(0.,dot(v_origin,ray));
    float r2=dot(p,p);
    if(r2>1.) discard;
    vec3 world=v_profile.xyz+p*v_profile.w;
    vec3 curl=vec3(mottling(world*.31),mottling(world*.43+21.),mottling(world*.56+41.));
    float strands=1.-abs(2.*mottling(world*.55+curl)-1.);
    float wisps=.28+.64*strands*strands+.52*mottling(world*1.7+curl)+.24*mottling(world*5.);
    float amount=v_model.z*exp(-5.2*r2)*wisps*wisps*smoothstep(5.,22.,v_model.y);
    return vec3(.43,.74,1.)*amount;
}

// Sample a fitted shell or one of the 1 pc hydrogen density cutouts.
// Cartesian texture coordinates keep the parallax and depth of each knot.
vec3 molecular(vec3 ray,float jitter){
    bool shell=v_model.x==24.;
    vec3 halfBox=.5*v_profile.xyz/v_profile.w;
    vec2 hit=interval(ray,halfBox);
    if(hit.y<=hit.x) discard;
    float steps=clamp((hit.y-hit.x)*v_profile.w,12.,88.);
    float ds=(hit.y-hit.x)/steps;
    vec3 p=v_origin+ray*(hit.x+ds*(.28+.44*jitter));
    vec3 sum=vec3(0);
    float trans=1.;
    for(int i=0;i<88;i++,p+=ray*ds){
        if(float(i)>=steps || trans<.025)break;
        vec3 index=p*v_profile.w+.5*v_profile.xyz;
        vec3 uv=(v_offset+clamp(index,vec3(.5),v_profile.xyz-.5))/320.;
        float d=textureLod(u_dust,uv,0.).r;
        if(d<.045)continue;
        vec3 q=p*v_profile.w;
        float filaments=cloudNoise(q.xy*.64+q.z*vec2(.39,-.33));
        float mist=cloudNoise(q.yz*1.72+q.x*.91);
        d*=.74+.37*filaments+.15*mist;
        vec3 tint=shell?mix(vec3(.18,.43,.78),vec3(.49,.91,.87),d):
            mix(vec3(.27,.51,.86),vec3(1.,.53,.27),smoothstep(.12,.65,d));
        float tau=ds*v_profile.w*d*d*(shell?.18:.34);
        float absorbed=1.-exp(-tau);
        vec3 side=normalize(vec3(-.56,.8,.33));
        vec3 samplePos=clamp(index+side*2.,vec3(.5),v_profile.xyz-.5);
        float shadow=textureLod(u_dust,(v_offset+samplePos)/320.,0.).r;
        float lighting=clamp(.87+1.45*(d-shadow),.17,1.34);
        sum+=trans*absorbed*tint*lighting;
        trans*=1.-absorbed;
    }
    return sum*(shell?.88:.93);
}

// X-ray emission scales with electron density squared. Core radii in kpc
// and relative densities from Pinzke et al. (2011), table VI.
float beta(float r,float core,float slope){
    return pow(1.+r*r/(core*core),-3.*slope);
}
float plasma(float r,float kind){
    if(kind==25.)return 156.25*beta(r,1.6,.42)+beta(r,20.,.47);
    if(kind==26.)return 420000.*beta(r,.36,.54)+16.6*beta(r,190.,41.)+beta(r,183.,.8);
    if(kind==27.){
        float n=9.58*beta(r,57.,.6)+beta(r,200.,.29);
        return n*n;
    }
    return beta(r,245.,.65);
}
vec3 xray(vec3 ray,float jitter){
    float k=v_model.x;
    float t=-dot(v_origin,ray);
    vec3 mid=v_origin+t*ray;
    float b=dot(mid,mid);
    if(b>1.)discard;
    float halfChord=sqrt(1.-b);
    if(t+halfChord<=0.)discard;
    // Denser samples near closest approach resolve compact cool cores.
    float sum=0.;
    for(int i=0;i<32;i++){
        float u=(float(i)+.33+.34*jitter)/16.-1.;
        float z=u*abs(u)*halfChord;
        if(t+z<=0.)continue;
        float r=sqrt(b+z*z);
        vec3 p=mid+z*ray;
        float textureGas=.67+.66*cloudNoise(p.xy*14.+p.z*5.+k);
        sum+=plasma(r*v_model.z,k)*textureGas*(1.-smoothstep(.74,1.,r))*abs(u)*halfChord/8.;
    }
    float norm=k==25.?240.:k==26.?110.:k==27.?7.:21.;
    float glow=log(1.+sqrt(sum*norm));
    return mix(vec3(.08,.22,.50),vec3(.51,.28,.55),smoothstep(.34,2.,glow))*min(glow,1.45);
}

void main(){
    float distance_pc=length(u_eye);
    vec3 seed=fract(gl_FragCoord.xyx*vec3(.1031,.1030,.0973));
    seed+=dot(seed,seed.yzx+33.33);
    float jitter=fract((seed.x+seed.y)*seed.z);
    vec3 light;
    if(u_mode==0 && v_model.x>=23. && v_model.x<=28.){
        if(v_model.x<25.){
            light=molecular(normalize(v_ray),jitter)*smoothstep(15.,90.,distance_pc)*(1.-smoothstep(800.,1600.,distance_pc));
        }else{
            light=xray(normalize(v_ray),jitter)*smoothstep(4e6,12e6,distance_pc);
        }
        light*=smoothstep(6.,20.,v_model.y);
    }else if(u_mode==1){
        light=local_dust(normalize(v_ray),jitter)*smoothstep(15.,140.,distance_pc)*(1.-smoothstep(1100.,4200.,distance_pc));
    }else if(u_mode==5 || u_mode==6){
        float r=dot(v_corner,v_corner);
        float glow=v_profile.x==6.?exp(-r*26.)+.21*exp(-r*4.8):
            .55*exp(-r*10.)+.15*exp(-r*3.5);
        light=v_model*glow*(1.-smoothstep(.68,1.,r));
    }else if(u_mode==4){
        float r2=dot(v_corner,v_corner);
        float glow=v_profile.x<0.?exp(-5.2*r2):(.85*exp(-23.*r2)+.18*exp(-4.6*r2));
        light=v_model*glow*(1.-smoothstep(.7,1.,r2));
    }else if(u_mode>=2){
        float r2=dot(v_corner,v_corner);
        float glow=(.41*exp(-10.*r2)+.083*exp(-3.7*r2))*(1.-smoothstep(.65,1.,r2));
        light=v_model*glow;
        if(u_mode==2) light*=smoothstep(250.,2400.,distance_pc)*(1.-smoothstep(60000.,180000.,distance_pc));
    }else{
        float alpha=v_model.x<.5?smoothstep(100.,1050.,distance_pc):smoothstep(600.,8500.,distance_pc);
        if(v_model.x==21. || v_model.x==22.){
            light=halo(normalize(v_ray));
        }else if(v_model.x==20.){
            if(v_model.y<5.) discard;
            light=magellanic(normalize(v_ray));
        }else if(v_model.y<5.){
            float strength=v_model.x==4.?.18:clamp(v_profile.x,.18,1.);
            light=vec3(.45,.504,.60)*strength*exp(-6.*dot(v_corner,v_corner));
        }else if(v_model.x>=30. && v_model.x<35.){
            light=spitzer(normalize(v_ray));
        }else if(v_model.x==4.){
            light=sagittarius(normalize(v_ray));
        }else if(v_model.x==0. || (v_model.x>=5. && v_model.x<=10.)){
            light=spiral(normalize(v_ray),jitter);
        }else{
            light=satellite(normalize(v_ray));
        }
        float coverage=v_model.x>=30.?smoothstep(4.,15.,v_model.y):1.-smoothstep(4e6,18e6,distance_pc);
        light*=alpha*coverage;
    }
    color=vec4(max(vec3(0),light+(jitter-.5)/255.),1.);
}
