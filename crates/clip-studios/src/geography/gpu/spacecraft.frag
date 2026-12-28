#version 330 core
uniform float u_illustration;
uniform sampler2D u_shadow;
in vec3 v_shadow;
in vec3 v_normal;
in vec2 v_uv;
flat in vec4 v_material;
uniform sampler2D u_atlas;
uniform float u_columns;
out vec4 frag;
uniform int u_pass;
uniform float u_floor;
in vec3 v_ray;
flat in vec3 v_eye;
flat in vec3 v_sun;

float hash21(vec2 p){
    vec3 q=fract(p.xyx*vec3(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}

float soilNoise(vec2 p){
    vec2 i=floor(p), f=fract(p);
    f=f*f*(3.-2.*f);
    return mix(mix(hash21(i),hash21(i+vec2(1,0)),f.x),
               mix(hash21(i+vec2(0,1)),hash21(i+1.),f.x),f.y);
}

// Shallow bowls with a sunlit inner wall and a raised outer lip. The flat
// touchdown patch and all of the smaller impacts are illustrative.
float bowls(vec2 p,float pixel){
    float fade=1.-smoothstep(.012,.13,pixel);
    if(fade<=0.)return 0.;
    vec2 cell=floor(p);
    vec2 delta=fract(p)-.5-.37*(vec2(hash21(cell),hash21(cell+8.))-.5);
    float radius=.032+.185*pow(hash21(cell-27.),2.);
    fade*=smoothstep(.22,.91,hash21(cell+16.));
    vec2 d=delta/radius;
    float r=length(d);
    float slope=dot(d,v_sun.xz);
    float rim=(r-1.)/.12;
    float facing=1.6*smoothstep(.88,1.15,r)-smoothstep(.1,.85,r);
    return fade*(1.-smoothstep(1.06,1.29,r))*
        (slope*facing+.21*exp(-rim*rim)-.17*(1.-smoothstep(.58,1.,r)));
}

// Small scattered stones and their short down-sun shadows.
float stones(vec2 p, float pixel){
    float fade=1.-smoothstep(.08,.32,pixel);
    if(fade<=0.)return 0.;
    vec2 cell=floor(p);
    fade*=smoothstep(.72,.92,hash21(cell+8.));
    vec2 d=fract(p)-.5-.65*(vec2(hash21(cell),hash21(cell+31.))-.5);
    vec2 along=normalize(v_sun.xz);
    vec2 stone=vec2(dot(d,along),dot(d,vec2(-along.y,along.x)));
    float r=.024+.092*pow(hash21(cell-3.),4.);
    float dark=length((stone+vec2(1.36*r,0.))*vec2(.47,1.15));
    float lit=1.-smoothstep(r,r+pixel,length(stone));
    return fade*mix(-.32*(1.-smoothstep(r,r+pixel,dark)),.34*stone.x/r,lit);
}

vec3 tranquility(){
    vec3 ray=normalize(v_ray);
    // A low, uneven mare horizon against the airless daytime sky.
    vec2 az=ray.xz;
    float ridge=.009*(soilNoise(az*24.)-.5)+.003*(soilNoise(az*96.)-.5);
    float edge=max(fwidth(ray.y),.00001);
    float ground=1.-smoothstep(ridge-edge,ridge+edge,ray.y+.003);
    vec2 p=v_eye.xz+az*(v_eye.y-u_floor)/max(.003,-ray.y);
    float pixel=max(length(dFdx(p)),length(dFdy(p)));
    if(ground<=0.)return vec3(0.);
    float detail=(soilNoise(p*.18)-.5)*(1.-smoothstep(1.,4.,pixel));
    vec2 ridgeUV=vec2(az.x+.69*az.y,ray.y*5.);
    detail+=smoothstep(.02,.62,pixel)*(.74*soilNoise(ridgeUV*18.)+.26*soilNoise(ridgeUV*82.)-.5);
    float scale=.83;
    for(int j=0;j<7;j++){
        float weight=1.-smoothstep(.18,.86,scale*pixel);
        if(weight<=0.)break;
        detail+=weight*(soilNoise(scale*p)-.5);
        scale*=2.64;
    }
    vec2 q=mat2(.8,.6,-.6,.8)*p;
    float impacts=bowls(p*.56+8.,pixel*.56)*smoothstep(.8,1.85,length(p))
                 +.74*bowls(q*2.7-9.,pixel*2.7)
                 +.58*bowls(p*12.+17.,pixel*12.);
    float contact=length(abs(p)-vec2(.72,0.));
    contact=min(contact,length(abs(p)-vec2(0.,.72)));
    float occlusion=1.-.48*exp(-contact*contact*65.)-.23*exp(-dot(p,p)*2.);
    float brightness=.47+.127*detail+.4*impacts*smoothstep(.085,.26,contact);
    brightness+=stones(q*7.,pixel*7.)+.65*stones(p*21.,pixel*21.);
    brightness+=.07*pow(max(0.,dot(-ray,v_sun)),7.);
    brightness+=.045*(hash21(gl_FragCoord.xy)-.5);
    return ground*occlusion*vec3(1.,.976,.946)*clamp(brightness,.035,.94);
}

void main(){
    if(u_pass==4)return;
    if(u_pass==1){
        frag=vec4(tranquility(),1.);
        return;
    }
    if(u_pass==2){
        frag=vec4(.003,.004,.008,.88);
        return;
    }
    vec3 albedo=v_material.rgb;
    if(v_material.w>=0.){
        vec2 tile=vec2(mod(v_material.w,u_columns),floor(v_material.w/u_columns));
        vec2 uv=(tile+clamp(fract(v_uv),.001,.999))/u_columns;
        albedo*=textureGrad(u_atlas,uv,dFdx(v_uv)/u_columns,dFdy(v_uv)/u_columns).rgb;
    }
    // Fixed inspection lighting keeps the shaded side and thin booms visible.
    vec3 n=v_normal*inversesqrt(max(1.e-8,dot(v_normal,v_normal)));
    if(u_pass==3){
        vec3 eye=normalize(-v_ray);
        if(dot(n,eye)<0.)n=-n;
        float lit=max(0.,dot(n,v_sun));
        float spec=pow(max(0.,dot(reflect(-v_sun,n),eye)),28.);
        vec3 bounce=vec3(.26,.27,.30)+.18*max(0.,-n.y);
        vec3 color=albedo*(bounce+vec3(1.03,1.,.94)*sqrt(lit))+.29*spec;
        frag=vec4(color,1.);
        return;
    }
    if(n.z<0.)n=-n;
    if(u_illustration>0.){
        float mu=max(0.,dot(n,v_sun));
        float bias=.00032+.00047*sqrt(max(0.,1.-mu*mu))/max(.035,mu);
        float beam=step(v_shadow.z-bias,texture(u_shadow,v_shadow.xy).r);
        float glint=pow(max(0.,dot(n,normalize(v_sun+vec3(0,0,1)))),64.);
        vec3 fill=vec3(.061,.092,.136)*(.37+albedo)+.082*pow(1.-n.z,3.);
        vec3 key=vec3(1.,.884,.69)*(albedo*sqrt(mu)*1.16+.53*glint);
        vec3 c=fill+beam*key;
        frag=vec4(u_illustration*c/(1.+.59*c),1.);
        return;
    }
    vec3 key=normalize(vec3(-.65,.75,.62));
    float spec=pow(max(0.,dot(n,normalize(key+vec3(0.,0.,1.)))),48.);
    float rim=pow(1.-clamp(n.z,0.,1.),3.);
    vec3 fill=vec3(.32,.38,.49)*max(0.,dot(n,normalize(vec3(.8,-.2,.35))));
    vec3 light=vec3(.36,.38,.43)+vec3(.88,.83,.75)*max(0.,dot(n,key))+fill;
    vec3 color=albedo*light + (.06+.24*albedo)*spec+vec3(.115,.16,.21)*rim;
    // Roll off bright foil and white insulation without clipping highlight detail.
    vec3 excess=max(color-.76,vec3(0.));
    frag=vec4(min(color,vec3(.76))+.24*(1.-exp(-excess/.24)),1.);
}
