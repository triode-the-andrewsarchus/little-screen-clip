// Seamless surface-space relief. Jitter a lattice of impacts and project the
// nearby centers onto the sphere. Fade rims before they become subpixel.
float impacts(vec3 n, vec3 sun, vec3 offset, float scale, float pixel) {
    float weight=1.-smoothstep(.032,.23,pixel*scale);
    if(weight<=0.)return 0.;
    vec3 point=n*scale+offset, base=floor(point);
    float relief=0.;
    for(int i=0;i<8;i++) {
        vec3 cell=base+vec3(i&1,(i>>1)&1,i>>2);
        vec3 delta=cell-point+.44*(vec3(solar_hash(cell),solar_hash(cell+21.),solar_hash(cell-17.))-.5);
        if(dot(delta,delta)>.52)continue;
        float depth=dot(delta,n);
        vec3 tangent=delta-n*depth;
        float size=solar_hash(cell+5.4);
        float radius=.11+.31*size*size;
        float d=length(tangent)/radius;
        float spread=.105+pixel*scale;
        float rim=(d-1.)/spread;
        float bowl=1.-smoothstep(.56,1.04,d);
        float slope=dot(tangent,sun)/radius;
        // Inner walls face the impact center. Raised outer lips face out.
        float lighting=slope*(smoothstep(.2,.78,d)-1.62*smoothstep(.87,1.13,d));
        relief+=(.23*exp(-rim*rim)-.14*bowl+.62*lighting)
             *(1.-smoothstep(1.02,1.36,d))*(1.-smoothstep(.21,.44,abs(depth)));
    }
    return weight*relief;
}

vec3 rock_seed(float id) {
    // Keep lattice offsets small even for provisional satellite numbers.
    return 173.*fract(vec3(.7548777,.5698403,.3183099)*id);
}

float regolith(vec3 n, vec3 sun, vec3 seed, float pixel) {
    float grains=solar_noise(n*72.+seed)-.5;
    float grit=solar_noise(n*280.+seed)-.5;
    float soil=.28*grains*(1.-smoothstep(.004,.024,pixel))
              +.19*grit*(1.-smoothstep(.001,.006,pixel));
    return soil+impacts(n,sun,seed,2.9+1.8*fract(seed.x),pixel)+.77*impacts(n,sun,seed.zxy,11.,pixel)
          +.58*impacts(n,sun,seed.yzx,32.,pixel)+.41*impacts(n,sun,seed+11.,93.,pixel);
}
