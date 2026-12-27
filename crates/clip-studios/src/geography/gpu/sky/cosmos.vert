#version 330 core
layout(location=0) in vec4 a_center;
layout(location=1) in vec4 a_model; // position angle, inclination, morphology, seed
layout(location=2) in vec4 a_profile; // exposure, concentration, gas fraction, projected b/a
layout(location=3) in vec4 a_survey; // ICRS Mpc, survey weight
uniform sampler2D u_neighbors;
flat out vec4 v_profile;
flat out vec3 v_offset;
uniform mat3 u_axes;
uniform mat3 u_galactic;
uniform vec2 u_fov;
uniform vec2 u_viewport;
uniform vec3 u_eye;
uniform int u_mode;
uniform float u_animation;
#include <disk>
layout(location=4) in vec4 a_tracer;
layout(location=5) in vec3 a_start;
layout(location=6) in vec3 a_end;
uniform float u_step;
uniform vec3 u_m31_shift;
uniform sampler2D u_density;
flat out vec3 v_origin;
flat out vec3 v_model;
out vec3 v_ray;
noperspective out vec2 v_corner;

float hash(uint n) {
    n = (n ^ (n>>16u))*0x7feb352du;
    n = (n ^ (n>>15u))*0x846ca68bu;
    return float(n ^ (n>>16u))/4294967296.;
}

void cosmicWeb(vec2 q){
    vec3 eye=u_eye*1e-6;
    vec3 p=transpose(u_axes)*(a_survey.xyz-eye);
    float range=length(eye);
    float w=a_survey.w;
    float zoom=smoothstep(1.,9.,range);
    // Reveal successively deeper shells as we pull away from the Local Group.
    float reach=1.-smoothstep(range*1.25,range*3.6,length(a_survey.xyz));
    float focal=.5*u_viewport.y/u_fov.y;
    float scale=focal/max(1.,-p.z);
    float size;
    float detail=clamp(focal/max(1.,range),.18,5.);
    float depth=abs(p.z+range)/max(range,1.);
    float contrast=1.-.91*smoothstep(.21,.93,depth);
    if(w<0.){
        size=clamp(1.35*scale,1.85,15.);
        bool modeled=w< -1.;
        float strength=modeled?-1.-w:-w;
        float glow=smoothstep(55.,235.,range)*(.033+.205*strength);
        vec3 tint=modeled?vec3(.66,.48,.98):vec3(.37,.66,1.);
        v_model=tint*glow*min(1.,.46*detail)*contrast;
    }else if(w<1.){
        size=2.2+1.35*w;
        v_model=mix(vec3(.56,.75,1.),vec3(1.,.85,.69),w)*(.28+.53*w);
    }else{
        size=2.45+.86*w;
        v_model=vec3(1.,.76,.49)*min(.96,.31+.13*w);
    }
    if(w>0.){
        float fade=min(1.,.27*pow(detail,1.35));
        float sparse=smoothstep(0.,min(140.,range*.6),length(a_survey.xyz));
        v_model*=fade*contrast*(.22+.78*sparse);
    }
    v_model*=zoom*reach*smoothstep(.1,1.,-p.z);
    if(p.z>=0. || v_model.z<.002){gl_Position=vec4(2,2,0,1);return;}
    gl_Position=vec4(p.xy/u_fov-2.*size*q*p.z/u_viewport,0,-p.z);
    v_profile.x=w;
}

mat3 skyFrame(vec3 center) {
    vec3 east=normalize(cross(vec3(0,0,1),center));
    return mat3(east,cross(center,east),center);
}
mat3 galaxyFrame(vec3 center,float pa,float tilt){
    mat3 basis=skyFrame(center);
    vec3 major=basis[1]*cos(pa)+basis[0]*sin(pa);
    vec3 minor=cross(major,center)*cos(tilt)+center*sin(tilt);
    return mat3(major,minor,cross(major,minor));
}

void tracer(vec2 q) {
    vec3 pos=a_tracer.xyz;
    float type=floor(a_tracer.w), weight=fract(a_tracer.w);
    vec3 center=u_galactic[0]*8150.;
    vec3 tint;
    float radius;
    if(u_mode==6){
        type=6.;
        pos=mix(a_start,a_end,u_step);
        weight=hash(uint(gl_InstanceID)+873u);
        radius=6.+4.*weight;
        tint=vec3(1.,.76,.48)*(.58+.68*weight);
    }else if(type==0.){
        float speed=.24136/max(2.,length(pos.xy));
        pos.xy=turn(-u_myr*speed)*pos.xy;
        tint=mix(vec3(.32,.64,1.),vec3(1.,.82,.58),weight)*.33;
        radius=3.6;
    }else if(type==2. || type==4.){
        // Streamlines are present-day measurements. Illustrate slow dispersal
        // along each ribbon, never graft the debris onto the rotating disk.
        float h=hash(uint(gl_InstanceID));
        float phase=h*6.283185+u_myr*.003;
        pos+=sin(u_myr*.0017)*vec3(cos(phase),sin(phase),h-.5)*2.;
        radius=3.1+2.7*h;
        tint=(type==2.?vec3(.66,.72,1.):vec3(.125,.10,.074))*(.042+.14*h*h*h);
        if(type==4.) tint*=1.-smoothstep(78.,118.,pos.z);
    }else{
        radius=type==5.?5.2:4.8+4.8*weight;
        tint=type==5.?vec3(.033,.015,.026):vec3(1.,.24,.33)*(.11+.23*weight);
        if(type==3.) tint*=.53;
        else pos.xy=turn(u_rotation)*pos.xy;
    }
    bool neighbor=type==3. || type==4.;
    mat3 basis=u_galactic;
    if(neighbor){
        center=vec3(578314.5,109112.51,516464.7);
        vec3 axis=normalize(center);
        center+=u_m31_shift;
        if(type==3.){
            basis=galaxyFrame(axis,radians(38.),radians(77.));
            pos.z=23.5*midplane(pos.xy/23.5,length(pos.xy)/23.5,5.);
        }else basis=skyFrame(axis);
    }
    vec3 eye=center-u_eye;
    float range=length(eye);
    vec3 p=transpose(u_axes)*(eye+basis*(pos*1000.));
    float fade=smoothstep(1000.,8500.,length(u_eye))*(1.-smoothstep(90000.,300000.,range));
    fade*=smoothstep(400.,3500.,-p.z);
    if(p.z>=0. || fade<.003){gl_Position=vec4(2,2,0,1);return;}
    // Stay legible at large scales without making nearby gas regions
    // or foreground survey concentrations saturate to white.
    if(type<=1. || type==5.) fade*=.57*smoothstep(0.,.94,-p.z/max(1.,range));
    radius*=clamp(.5*u_viewport.y/(u_fov.y*max(1.,-p.z)) * 52.,.64,2.15);
    gl_Position=vec4(p.xy/u_fov-2.*radius*q*p.z/u_viewport,0.,-p.z);
    v_model=tint*fade;
    v_profile.x=type;
}

void main(){
    vec2 q=2.*vec2(gl_VertexID&1,(gl_VertexID>>1)&1)-1.;
    v_corner=q;
    if(u_mode==4){cosmicWeb(q);return;}
    if(u_mode==5 || u_mode==6){tracer(q);return;}
    if(u_mode==1){
        gl_Position=vec4(q,0,1);
        v_origin=transpose(u_galactic)*u_eye/1250.;
        v_ray=transpose(u_galactic)*u_axes*vec3(q*u_fov,-1);
        return;
    }
    float c=cos(u_rotation),s=sin(u_rotation);
    mat3 disk=u_galactic*mat3(c,s,0,-s,c,0,0,0,1);
    v_profile=a_profile;
    vec3 delta=a_center.xyz+(a_model.w<0.?u_m31_shift:vec3(0))-u_eye;
    float kind=a_model.z;
    mat3 axes=kind==20.?mat3(1.):(kind==21.?u_galactic:disk);
    bool cloud=kind==23. || kind==24.;
    if((cloud && length(u_eye)>=1600.) || (kind>=25. && kind<29. && length(u_eye)<=4e6)){
        gl_Position=vec4(2,2,0,1);return;
    }
    if(u_mode!=2 && kind>0. && kind!=20. && kind!=21. && !cloud){
        axes=galaxyFrame(normalize(a_center.xyz),a_model.x,a_model.y);
    }
    // At survey scales the galaxy samples already represent these sources.
    if(kind>=30. && u_mode==0 && length(delta)>a_center.w*550.){
        gl_Position=vec4(2,2,0,1);return;
    }
    if(cloud){
        axes=u_galactic;
        v_offset=vec3(a_model.xy,a_model.w);
    }
    if(u_mode>=2){
        bool local=u_mode==2;
        uint id=uint(gl_InstanceID)*4u;
        if(!local) id+=uint(abs(a_model.w)*1000.);
        vec2 xy=2.*vec2(hash(id),hash(id+1u))-1.;
        float t=2.*hash(id+2u)-1.;
        vec3 rgb;
        vec3 relative;
        float fade=1.;
        if(local){
            rgb=textureLod(u_density,.5+.5*xy,0.).rgb;
            float r=length(xy);
            // Representative older stars orbit through the arms. Short-lived
            // associations trace the changing density pattern.
            if(hash(id+1256u)>.36){
                xy=turn(-.24136*u_myr/max(1.7,16.8*r)-u_rotation)*xy;
                rgb.g*=.13;
            }
            float z=midplane(xy,r,0.)+t*t*t*(.027+.035*rgb.r+.035*r*r);
            vec3 fromEye=u_galactic[0]*8150.-u_eye;
            relative=disk*(vec3(xy,z)*16800.)+fromEye;
            float sinAngle=abs(dot(normalize(fromEye),disk[2]));
            fade*=mix(.23,.78,smoothstep(.02,.53,sinAngle));
        }else{
            float r=length(xy);
            float z;
            if(kind>=5. && kind<=10.){
                float index=kind-5.;
                vec2 tile=vec2(mod(index,3.),floor(index/3.));
                rgb=textureLod(u_neighbors,(tile+.5+.5*xy)/vec2(3,2),0.).rgb;
                if(kind==5.) rgb*=.56;
                z=midplane(xy,r,kind)+t*t*t*((kind>=7. && kind<=9.)?.17:.034)+t*.054*rgb.r;
            }else if(kind>=30. && kind<35.){
                float arm=ridges(xy,r,kind,abs(a_model.w));
                rgb=vec3(.66*exp(-r*3.2),arm*.62,0.);
                z=t*t*t*.055;
            }else{
                // Inverse Plummer sampling. Match the measured sky ellipse.
                float a=hash(id), phi=6.283185*hash(id+1u);
                r=.25*sqrt(a/max(.00001,1.-a));
                xy=vec2(cos(phi),sin(phi)*a_profile.w)*sqrt(1.-t*t)*r;
                z=r*t*a_profile.w*.8;
                bool irregular=kind==2. || (kind>=13. && kind<=15.) || kind==17. || kind==35.;
                vec2 uv=turn(a_model.w)*xy;
                float young=irregular?smoothstep(.4,.8,.64*cloudNoise(uv*7.+abs(a_model.w))
                    +.36*cloudNoise(turn(.79)*uv*19.)):0.;
                rgb=vec3(.45,.42*young,0.)*sqrt(a_profile.x);
                if(kind==4.) rgb*=.24;
            }
            fade=(1.-smoothstep(3.,6.,length(delta)/a_center.w))*(1.-smoothstep(.84,1.,r));
            relative=delta+axes*(vec3(xy,z)*a_center.w);
        }
        vec3 p=transpose(u_axes)*relative;
        float intensity=pow(hash(id+3u),5.)*min(1.,rgb.r+.85*rgb.g)*fade;
        // Independent, slow glints. Integer cycles keep the 4096 s clock wrap continuous.
        float phase=hash(id+972461u);
        float cycles=floor(310.+670.*hash(id+510341u));
        float wave=sin(6.2831853*(phase+cycles*(u_animation/4096.)));
        float radius=2.6+1.65*intensity;
        intensity*=.84+.16*wave+.32*pow(max(0.,wave),12.)*intensity;
        if(p.z>=0. || intensity<.003){
            gl_Position=vec4(2,2,0,1);
            return;
        }
        gl_Position=vec4(p.xy/u_fov-2.*radius*q*p.z/u_viewport,0,-p.z);
        v_model=mix(vec3(1,.76,.52),vec3(.58,.78,1),smoothstep(.03,.25,rgb.g))*intensity;
        return;
    }
    vec3 p=transpose(u_axes)*delta;
    float r=a_center.w;
    float size=r*min(u_viewport.x/u_fov.x,u_viewport.y/u_fov.y)/max(1.,length(delta));
    v_model=vec3(a_model.z,size,abs(a_model.w));
    if(kind>=21. && kind<30. && size<6.){gl_Position=vec4(2,2,0,1);return;}
    if(size<5.){
        // The point glow uses v_corner, not a ray/volume intersection. Keep
        // its quad six pixels wide and let clip space reject off-screen points.
        gl_Position=p.z<0. ? vec4(p.xy/u_fov-6.*q*p.z/u_viewport,0.,-p.z)
                           : vec4(2.,2.,0.,1.);
        return;
    }
    v_origin=-transpose(axes)*delta/r;
    vec2 ndc=q;
    if(-p.z>1.6*r){
        vec2 center=p.xy/(-p.z*u_fov);
        vec2 extent=max((1.1/u_fov+abs(center))*r/(-p.z-1.15*r),6./u_viewport);
        ndc=center+extent*q;
    } else if(p.z>1.2*r) ndc=vec2(2.);
    gl_Position=vec4(ndc,0,1);
    v_ray=transpose(axes)*u_axes*vec3(ndc*u_fov,-1);
}
