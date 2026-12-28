float mist(vec3 p){
    float a=solar_noise(p);
    a+=.5*solar_noise(p.yzx*2.06+7.);
    a+=.25*solar_noise(p.zxy*4.12+13.);
    return a/1.75;
}
mat3 basis(vec3 z){
    vec3 x=normalize(cross(z,abs(z.z)<.95?vec3(0,0,1):vec3(1,0,0)));
    return mat3(x,cross(z,x),z);
}
vec4 over(vec4 a,vec4 b){return a+(1.-a.a)*b;}
vec4 glow(vec3 color,float strength){
    float a=1.-exp(-max(strength,0.));
    return vec4(a*color,a);
}

// Disk and shadow sizes are in Schwarzschild radii. The asymptotic shadow
// impact parameter is 3 sqrt(3)/2. This is a screen-space deflection model.
vec4 black_hole(vec3 ray,vec3 c,vec3 plane,float angle,int kind){
    float r=length(plane);
    if(r>26.)return vec4(0);
    float aa=clamp(pixel/angle,.008,.65);
    float shadow=1.-smoothstep(2.598-aa,2.598+aa,r);
    vec4 color=vec4(0,0,0,shadow);
    if(lens && r>2.598-aa){
        vec3 q=transpose(axes)*plane;
        float bend=(2./max(2.6,r))*(1.-smoothstep(8.,26.,r));
        vec2 uv=.5*(1.+v_ndc-bend*q.xy/(fov*max(r,.01)));
        vec2 edge=smoothstep(vec2(0),vec2(.05),min(uv,1.-uv));
        color=over(color,vec4(textureLod(background,clamp(uv,.001,.999),0.).rgb,1.)*
            edge.x*edge.y*(1.-smoothstep(20.,26.,r)));
    }
    if(kind==DARK)return color;
    vec3 side=cross(pole,ray);
    side=length(side)>.0001?normalize(side):basis(ray)[0];
    vec2 p=vec2(dot(plane,side),dot(plane,cross(ray,side)));
    float incl=abs(dot(ray,pole));
    float speed=sin(clock_time.y*TAU/4096.*128.+clock_time.x*.4);
    float phase=clock_time.y*TAU/4096.*96.+clock_time.x*.17;
    // Direct image and a folded far side. The hotter projected approaching
    // edge is brighter. Fade the higher order arc when seen face-on.
    float energy=0.;
    for(int n=0;n<2;n++){
        vec2 uv=p;
        if(n==0)uv.y/=max(.14,incl);
        else uv.y=(abs(p.y)-2.62*bell(p.x*.18))/(.19+.25*incl);
        float d=length(uv);
        float a=atan(uv.y,uv.x+.00001)+phase-2.*log(1.+d);
        float flow=mist(vec3(cos(a)*3.,sin(a)*3.,d*3.+speed*.13));
        float bands=.22+1.10*flow+.14*sin(11.*d+flow*10.);
        float edge=smoothstep(2.73,3.45,d)*(1.-smoothstep(5.,12.,d));
        float face=n==0?1.-shadow*step(0.,p.y):(.87-.83*incl)*(1.-shadow);
        energy+=edge*bands*face*(n==0?1.:.7);
    }
    float doppler=clamp(1.+.86*p.x/max(r,1.)*sqrt(max(0.,1.-incl*incl)),.15,2.);
    float photon=bell((r-2.63)/max(aa,.048));
    energy=energy*doppler*doppler+.85*photon*doppler;
    vec3 hot=mix(vec3(1.,.31,.075),vec3(1.,.96,.75),smoothstep(.1,1.65,energy));
    color=over(glow(hot,energy*1.65),color);
    if(kind==JET){
        float jet=bell(p.x/(.2+.095*abs(p.y)))*smoothstep(2.6,4.,r)*exp(-r*.127);
        color=over(glow(vec3(.53,.78,1.),jet*(p.y>0.?1.:.24)),color);
    }
    return color;
}

// Integrate finite, tilted dusty layers through the line of sight so both
// the limb and the edge-on view retain real depth.
vec4 nursery(vec3 p,vec3 ray,bool closeup){
    mat3 frame=basis(pole);
    p=p*frame;
    ray=ray*frame;
    if(length(p)>1.32)return vec4(0);
    float jitter=solar_hash(vec3(gl_FragCoord.xy,1.));
    vec4 sum=vec4(0);
    const float gaps[7]=float[7](13.,32.,42.,50.,64.,74.,91.);
    // In close-up resolve the thin settling layer at the midplane.
    // Restrict the integration interval so narrow gaps stay sharp.
    float mid=closeup?-p.z/ray.z:0.;
    float span=closeup?.24:1.;
    for(int i=0;i<48;i++){
        vec3 q=p+ray*(mid+span*((float(i)+jitter)/24.-1.));
        float r=length(q.xy);
        float h=closeup?.004+.018*r:.015+.065*r;
        float fog=bell(q.z/h)*(1.-smoothstep(.8,1.,r));
        float jet=bell(r/(.008+.046*abs(q.z)))*exp(-abs(q.z)*3.);
        if(fog+jet<.004)continue;
        float orbit=TAU*clock_time.x*sqrt(1.3/pow(max(r*110.,2.),3.))/365.25;
        vec2 spiral=turn(.31*log(.01+r)+orbit)*q.xy;
        float grain=mist(vec3(spiral*14.,q.z*32.));
        float bands=1.;
        for(int j=0;j<7;j++)bands*=1.-.84*bell((r*110.-gaps[j])/(j==1?3.4:1.95));
        float density=fog*bands*(.17+.82*grain)*(.82+.18*cos(220.*r));
        vec3 dust=mix(vec3(.46,.17,.084),vec3(1.,.78,.45),grain+.25-r*.47);
        if(closeup){
            float fines=mist(vec3(spiral*93.,q.z*76.));
            float wisps=sin(413.*r+grain*5.+fines*2.7);
            density*=bands*(.66+.75*fines)*(.93+.21*wisps);
            dust*=.81+.44*fines;
        }
        vec4 layer=glow(dust,density*.105*span/h);
        sum=over(sum,over(glow(vec3(.36,.71,1.),jet*.29*span),layer));
    }
    return sum;
}
