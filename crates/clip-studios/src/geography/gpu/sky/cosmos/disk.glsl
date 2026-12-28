// Shared by integrated light, representative stars and catalog tracers.
// Coordinates in disk radii, in the frame rotating with the spiral pattern.
uniform float u_myr;
uniform float u_rotation;
mat2 turn(float a) {
    float c=cos(a), s=sin(a);
    return mat2(c,s,-s,c);
}

// Cepheid warp with a twisting line of nodes (Cabrera-Gadea et al.
// 2024). The two lobes differ slightly. M31's outer HI tilts separately.
float midplane(vec2 p,float r,float kind) {
    if(kind==0.){
        float u=max(0.,r-.51);
        vec2 q=turn(u_rotation+.009409*u_myr+.96*max(0.,r-.655))*p;
        return .34*u*u*(q.y+.23*q.x+.23*q.x*q.y);
    }
    if(kind==5.) return .13*smoothstep(.59,1.,r)*(p.x-.32*p.y);
    if(kind==6.) return .085*smoothstep(.55,1.,r)*(p.y+.38*p.x);
    return 0.;
}

// Rotate successive octaves to avoid rectangular cell edges in diffuse light.
float cloudHash(vec2 p){
    vec3 a=fract(p.xyx*vec3(.1031,.103,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
float cloudNoise(vec2 p) {
    vec2 i=floor(p), f=fract(p);
    f=f*f*(3.-2.*f);
    return mix(mix(cloudHash(i),cloudHash(i+vec2(1,0)),f.x),
               mix(cloudHash(i+vec2(0,1)),cloudHash(i+1.),f.x),f.y);
}

// S4G arm classifications constrain continuity, not the phase or pitch.
float ridges(vec2 p,float r,float kind,float seed) {
    float angle=atan(p.y,p.x+1e-7);
    float phase=angle+seed+log(.055+r)*(3.2+1.55*fract(seed*.7));
    vec2 u=vec2(cos(phase),sin(phase));
    float patch=cloudNoise(vec2(r*17.,u.y*3.)+u*2.7+seed);
    if(kind==30.){
        // Short segments follow local shear with no coherent two-arm wave.
        vec2 warped=turn(3.7*log(.09+r))*p;
        float a=cloudNoise(warped*6.+seed);
        float b=cloudNoise(turn(.77)*warped*21.+seed);
        float knots=cloudNoise(turn(.56)*p*13.+seed);
        return smoothstep(.30,.83,.57*a+.28*b+.15*knots)*(.18+.82*knots);
    }
    if(kind==33.) return 0.;
    if(kind==34.) return .65*patch*cloudNoise(turn(phase-angle)*p*9.+seed);
    float lanes=kind==31.?3.+floor(3.*fract(seed)):2.;
    float arm=.5+.5*cos(phase*lanes+.9*patch);
    return arm*arm*arm*(.3+.95*patch);
}
