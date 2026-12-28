float sq(float x){return x*x;}
float bell(float x){return exp(-x*x);}
float hash(vec2 p){
    vec3 a=fract(p.xyx*vec3(.1031,.103,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
float latticeNoise(vec2 p){
    vec2 ip=floor(p),f=fract(p);
    f=f*f*(3.-2.*f);
    return mix(mix(hash(ip),hash(ip+vec2(1,0)),f.x),
               mix(hash(ip+vec2(0,1)),hash(ip+1.),f.x),f.y);
}
float cloud(vec2 p){
    float sum=0.,amp=.54;
    for(int i=0;i<5;i++){
        sum+=amp*latticeNoise(p);
        amp*=.49;
        p=mat2(1.66,1.2,-1.2,1.66)*p+4.36;
    }
    return sum;
}
// Integrate subpixel pinpoints over a wider footprint as they recede.
float sparks(vec2 p,float footprint){
    vec2 id=floor(p);
    float k=hash(id);
    vec2 d=abs(fract(p)-.18-.64*vec2(hash(id+1.),hash(id+3.)));
    float r=.014+.028*k*k;
    float w=sqrt(sq(r)+sq(.64*footprint));
    float power=sq(r/w);
    float point=exp(-dot(d,d)/(w*w))*power;
    float rays=bell(min(d.x,d.y)/w)*bell(max(d.x,d.y)*6.);
    float bright=smoothstep(.954,.999,k);
    return (.16+.63*k+bright*2.)*point+bright*sqrt(power)*(.32*rays+.19*bell(length(d)*8.));
}

// Point spread fixed in pixels, with independent positions, luminosities
// and temperatures. Coordinates stay in the galaxy plane as the view tilts.
vec3 fieldStars(vec2 p,float scale,float footprint){
    scale=min(scale,.244/footprint);
    vec2 cell=floor(p*scale);
    vec2 center=.23+.54*vec2(hash(cell+3.4),hash(cell+13.8));
    vec2 d=(fract(p*scale)-center)/scale;
    float brightness=hash(cell+41.);
    float radius=(.47+.39*brightness)*footprint;
    float r2=dot(d,d)/(radius*radius);
    float light=.063+1.49*pow(brightness,9.);
    vec3 tint=mix(vec3(.62,.77,1.),vec3(1.,.78,.55),hash(cell+27.));
    float edge=max(abs(fract(p*scale).x-.5),abs(fract(p*scale).y-.5));
    return tint*light*(1.-smoothstep(.4,.5,edge))*(exp(-r2)+.044*exp(-.16*r2));
}
vec3 deepSky(vec2 p,float page,float pixel){
    // Different sightlines through the same Galactic survey as the chart.
    vec2 q=turn(.67*sin(2.*page))*p;
    vec2 uv=vec2(.5+.074*sin(1.3*page),.5+.17*cos(page))+q*vec2(.104,.555);
    vec3 dust;
    if(u_has_band){
        dust=galactic_detail(uv,dFdx(uv),dFdy(uv));
        dust*=1.-smoothstep(.36,.50,abs(uv.y-.5));
    }else{
        float veil=cloud(5.*q+page);
        float lane=bell(8.*(q.y+.15*veil-.08));
        dust=vec3(.43,.395,.37)*lane*cloud(27.*q+2.*veil);
    }
    vec2 plane=p+vec2(.86,3.61)*page;
    float density=dot(dust,vec3(.4,.6,.28));
    vec3 stars=fieldStars(plane,33.,pixel)+.51*fieldStars(plane,84.,pixel);
    stars+=.39*fieldStars(plane,171.,pixel);
    return vec3(.002,.004,.009)+.51*sky_contrast(dust)+stars*(.81+1.88*density);
}
