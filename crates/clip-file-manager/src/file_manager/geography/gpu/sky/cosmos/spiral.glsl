vec2 interval(vec3 ray,vec3 bound){
    vec3 inv=1./(ray+vec3(1e-8));
    vec3 mid=-v_origin*inv;
    vec3 span=abs(inv)*bound;
    vec3 a=mid-span,b=mid+span;
    return vec2(max(0.,max(max(a.x,a.y),a.z)),min(min(b.x,b.y),b.z));
}

// Peanuts seen from the side, bars seen from above. The Milky Way's
// bar rotates at 39 km/s/kpc independently of its arm pattern.
float bulge(vec3 p,bool mw) {
    vec2 uv=mw?turn(.467+.03988*u_myr+u_rotation)*p.xy:p.xy;
    vec3 d=abs(vec3(uv,p.z))*(mw?vec3(7.9,19.,24.):vec3(9.,15.,21.));
    float box=pow(dot(d*d,d*d),.25);
    float ridge=abs(d.z-.75*d.x);
    float x=exp(-ridge*ridge*5.-d.y*d.y);
    float core=exp(-length(d)*3.);
    return (mw?.77:1.1)*exp(-box*1.6)*(.73+1.05*x)+1.8*core;
}

// Integrate each disk through its own old-star, young-star and dust map.
// M31 has a central spheroid. The Clouds and Leo A have thicker populations.
vec3 spiral(vec3 ray,float jitter){
    float kind=v_model.x;
    bool mw=kind==0.;
    bool thick_disk=kind>=7. && kind<=9.;
    float height=thick_disk?.34:.16;
    vec2 limits=interval(ray,vec3(1.,1.,height));
    if(limits.y<=limits.x) return vec3(0.);
    int steps=(mw || kind==5.) && v_model.y>310.?56:32;
    float step_size=(limits.y-limits.x)/float(steps);
    vec3 p=v_origin+ray*(limits.x+jitter*step_size);
    vec3 sum=vec3(0);
    vec3 trans=vec3(1.);
    float lod=clamp(log2((mw?1024.:768.)/max(v_model.y,1.)),0.,6.);
    float index=kind-5.;
    vec2 tile=vec2(mod(index,3.),floor(index/3.));
    float thickness=thick_disk?2.65:1.;
    for(int i=0;i<steps;i++,p+=ray*step_size){
        if(dot(p.xy,p.xy)>1.) continue;
        vec2 uv=.5+.5*p.xy;
        vec3 d=mw?textureLod(u_density,uv,lod).rgb:
            textureLod(u_neighbors,(tile+uv)/vec2(3,2),lod).rgb;
        float r=length(p.xy);
        float flare=1.+(mw?1.3:.57)*smoothstep(.56,1.,r);
        float h=abs(p.z-midplane(p.xy,r,kind))/(thickness*flare);
        float thin=exp(-h*125.)/(thickness*flare);
        float oldLayer=mw?.79*exp(-h*56.)+.21*exp(-h*18.7):exp(-h*37.);
        float thick=oldLayer/(thickness*flare);
        float nucleus=0.;
        if((mw || kind==5.) && r<.47){
            nucleus=bulge(p,mw)*(1.-smoothstep(.33,.47,r));
            if(mw){
                // Remove the original arm-locked bar from older density maps.
                vec2 bar=turn(.467)*p.xy/vec2(.23,.064);
                d.r=max(.75*exp(-2.25*r),d.r-.5*exp(-dot(bar,bar)));
            }
        }
        vec3 old=vec3(1.,.78,.57)*(d.r*thick*19.+nucleus*30.);
        vec3 blue=vec3(.42,.68,1.)*d.g*thin*(kind==5.?32.:38.);
        float dust=d.b*thin*(kind==5.?335.:195.);
        if(mw && h<.025) dust*=.67+.93*cloudNoise(p.xy*145.);
        vec3 opacity=vec3(.71,1.,1.3)*dust+vec3(11.*thick*d.r+5.*nucleus);
        vec3 att=exp(-step_size*opacity);
        sum+=trans*(old+blue)*mix(vec3(step_size),(1.-att)/max(opacity,vec3(.0001)),step(vec3(.001),opacity));
        trans*=att;
    }
    return 1.-exp(-sum*1.08);
}
