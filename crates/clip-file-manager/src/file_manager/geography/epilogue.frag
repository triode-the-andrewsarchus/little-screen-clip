#version 330 core
// Film plates behind the poem. One screen unit is the shorter viewport edge.
in vec2 v_ndc;
out vec4 frag;
uniform int stanza;
uniform vec2 viewport;
uniform float seconds, light;
uniform sampler2D u_neighbors, u_density, background, jupiter;
uniform bool has_atlas, mapped, has_model, has_marble;
uniform sampler2D marble;
const float PI=3.14159265359, TAU=2.*PI;
const int DARK=16,JET=4;
const mat3 axes=mat3(1.);
const bool lens=true;
const vec2 fov=vec2(1.);
const vec3 ray=vec3(0,0,-1), ice=vec3(.48,.86,1.), gold=vec3(1.,.63,.32);
vec3 v_origin, v_model, pole;
vec2 clock_time;
vec2 u_solar_clock;
float pixel;
#include <disk>
#include <spiral>
#include <celestial>
#include <stardust>
#include <giants>
#include <atmosphere>
#include <stellar_disks>

vec3 heavens(vec2 p){
    float gas=cloud(3.2*p);
    float clouds=cloud(p*6.+vec2(1.9,-1.6)*gas);
    float lane=.17*sin(5.*p.x+gas)+.24*p.x+.43*clouds-p.y-.19;
    float dust=cloud(p*21.+4.*clouds);
    vec3 haze=mix(vec3(.042,.23,.4),vec3(.44,.104,.32),gas);
    float stars=sparks(p*21.,pixel*21.)+.68*sparks(56.*p,pixel*56.);
    return vec3(.006,.013,.044)+ice*stars+haze*dust*(.47+bell(lane*4.)+1.7*bell(lane*18.));
}

vec3 andromeda(vec2 p,float t){
    vec2 q=turn(-.49-.15*sin(t))*p/.94;
    float tilt=.38+.16*cos(t);
    vec3 sight=normalize(vec3(0.,1.,-tilt));
    v_origin=vec3(q.x,0,0)+vec3(0.,-sight.z,sight.y)*q.y-1.7*sight;
    v_model=vec3(5.,1./pixel,0.);
    vec2 disk=q/vec2(1.,-sight.z);
    float r=length(disk);
    vec3 c;
    if(has_atlas){
        c=spiral(sight,hash(gl_FragCoord.xy));
    }else{
        float arms=cos(2.*atan(disk.y,disk.x)+5.8*log(.13+r)+1.9*cloud(disk*4.));
        c=ice*exp(-2.1*r)*(1.15+arms*.85)*cloud(disk*8.+.7*arms);
    }
    // Resolve the old stellar population and the bright, patchy young
    // rings separately. The underlying volume supplies the extinction.
    vec3 density=vec3(exp(-3.*r),c.g*.64,0.);
    if(has_atlas && r<1.)
        density=textureLod(u_neighbors,(.5+.5*disk)/vec2(3.,2.),0.).rgb;
    float clumps=cloud(disk*69.+2.13*cloud(disk*21.));
    float dust=density.b*(.36+2.64*clumps);
    float young=density.g*(.37+1.91*clumps);
    vec3 hot=fieldStars(disk,106.,pixel*1.21)+.81*fieldStars(disk,213.,pixel*1.34);
    vec3 old=fieldStars(disk,164.,pixel*1.48);
    float mask=1.-smoothstep(.74,1.,r);
    c+=mask*(ice*young*(.45+hot*4.6)+density.r*old*2.71);
    c+=mask*vec3(.98,.25,.36)*young*.87*smoothstep(.615,.79,clumps);
    c*=exp(-vec3(.73,.94,1.19)*dust);
    return c*(.78+.64*clumps)+gold*(.61*bell(r*6.)+.43*bell(length(q)*19.));
}

float terrain(vec3 p){
    float sum=0., amp=.51;
    for(int j=0;j<8;j++){
        sum+=amp*solar_noise(p);
        p=p.yzx*2.09+4.7;
        amp*=.51;
    }
    return sum;
}
vec3 biosphere(vec3 n,vec3 sun,float t){
    vec3 v=vec3(turn(t*.51)*n.xz,n.y);
    float height=terrain(v*3.9+11.4)-.50;
    float wet=mist(v*6.+9.);
    float heat=1.-abs(v.z)-.98*max(0.,height)+.39*(wet-.5);
    vec3 rock=mix(vec3(.77,.54,.28),vec3(.093,.34,.21),smoothstep(.32,.61,wet));
    rock=mix(rock,vec3(.37,.29,.23),smoothstep(.106,.17,height));
    rock=mix(rock,vec3(.91,.94,1.),1.-smoothstep(.04,.139,heat));
    vec3 ocean=mix(vec3(.016,.113,.27),vec3(.07,.61,.69),exp(31.*min(0.,height)));
    float glint=pow(max(dot(n,normalize(sun-ray)),0.),95.);
    ocean+=vec3(.98,.93,.75)*.82*glint;
    vec3 color=mix(ocean,rock,smoothstep(-.004,.002,height));
    color=mix(color,vec3(.91,.97,1.),1.-smoothstep(-.05,.026,heat));
    v.xy=turn(.09*sin(9.*v.z)+t*.12)*v.xy;
    float vapor=terrain(v*12.+mist(v*5.)*1.3);
    float clouds=smoothstep(.49,.70,vapor);
    if(has_marble){
        // Only bright neutral cloud tops survive this mask. Rotate them
        // independently of the surface and exclude the terrestrial ice caps.
        vec2 uv=vec2(fract(.86+atan(v.y,v.x)/TAU),.5-asin(v.z)/PI);
        vec3 sampleRGB=textureLod(marble,uv,0.).rgb;
        float white=min(sampleRGB.r,min(sampleRGB.g,sampleRGB.b));
        float mask=smoothstep(.38,.915,white)*(1.-smoothstep(.72,.87,abs(v.z)));
        clouds=max(clouds*.53,mask*(.68+.55*terrain(v*116.)));
    }
    return mix(color,vec3(.97,.98,1.),clouds*.96)*(.036+sqrt(max(0.,dot(n,sun))));
}
vec3 worlds(vec3 sky,vec2 p,float t){
    vec2 q=turn(.29+.08*sin(t))*p/.414;
    vec3 sun=normalize(vec3(-1.,.79,.39));
    for(int i=0;i<2;i++){
        vec2 off=i==0?vec2(-.99,.70):vec2(-1.28,.44);
        vec2 m=(q-off)/(i==0?.102:.043);
        if(length(m)<1.){
            vec3 n=vec3(m,sqrt(1.-dot(m,m)));
            sky=vec3(.81,.78,.69)*(.04+max(0.,dot(n,sun)))*(.57+.65*mist(n*10.));
        }
    }
    float r=length(q);
    float a=length(q*vec2(1.,5.6));
    float ring=smoothstep(1.22,1.33,a)*(1.-smoothstep(1.99,2.09,a));
    ring*=.21+.21*sq(sin(a*93.))+.27*latticeNoise(vec2(a*62.,0.));
    ring*=1.-.97*bell((a-1.81)*35.);
    vec3 ringPoint=vec3(q,-q.y*5.51);
    float behind=max(0.,-dot(ringPoint,sun));
    ring*=.12+.88*smoothstep(.956,1.03,length(ringPoint+behind*sun));
    Air air=earth_air();
    float km=air.km.x*pixel/.414;
    if(r<=1.){
        vec3 n=vec3(q,sqrt(1.-r*r));
        vec3 surface=biosphere(n,sun,t);
        sky=through_air(air,ray,vec3(q,0),-2.,-n.z,sun,vec4(surface,1.),km).rgb;
        if(q.y>0.)ring=0.;
    }else if(r<1.025){
        sky=air_limb(air,ray,vec3(q,0),-2.,sun,vec4(sky,1.),km,1.).rgb;
    }
    return mix(sky,vec3(.78,.85,.94),ring);
}

// The mission mesh is drawn in the following pass. A line engraving keeps
// the antenna and instrument booms visible without the mission download.
float wire(vec2 p,vec2 a,vec2 b){
    vec2 v=b-a;
    return bell(length(p-a-v*clamp(dot(p-a,v)/dot(v,v),0.,1.))/(.0014+pixel));
}
vec3 engraving(vec2 p,float t){
    vec2 q=turn(-.45+.16*sin(t))*p;
    float dish=length((q-vec2(0,.013))*vec2(1.,2.21));
    float body=length(q*vec2(1.,1.63));
    float c=.42*bell((dish-.27)*220.)+.37*bell(body*12.);
    for(int i=-1;i<=1;i++)c+=wire(q,vec2(.21*i,.05),vec2(0,.31));
    c+=wire(q,vec2(.34,-.06),vec2(-.43,-.06));
    for(int i=0;i<15;i++){
        float x=-.035*i;
        c+=wire(q,vec2(x,-.06),vec2(x-.035,-.092));
        c+=wire(q,vec2(x,-.092),vec2(x-.035,-.06));
    }
    c+=wire(q,vec2(.0,-.061),vec2(.09,-.68))+wire(q,vec2(.0,-.061),vec2(-.53,-.28));
    return ice*c+gold*.63*(1.-smoothstep(.26,.27,dish))*(.6+.34*cos(q.x*214.));
}
vec3 jovian(vec3 sky,vec2 p){
    vec2 q=turn(-.139)*(p-vec2(-.075,-.022))/.816;
    q.y/=.935;
    if(dot(q,q)>=1.)return sky;
    vec3 n=vec3(q,sqrt(1.-dot(q,q)));
    // Stay in the Great Red Spot frame while the jets shear around it.
    vec2 eq=turn(radians(u_weather[0].x+u_weather[0].y-19.))*n.zx;
    vec3 local=transpose(giant_basis(599))*vec3(eq,n.y);
    vec3 sun=normalize(vec3(.59,.34,.81));
    vec3 c=giant_clouds(jupiter,mapped,599,local,sun,pixel/.816);
    return c*(.063+1.04*sqrt(max(0.,dot(n,sun))))*(.74+.26*n.z);
}
vec3 scene(vec2 p,float t){
    vec2 drift=vec2(sin(t)*.083,cos(t*.83)*.069);
    vec3 sky=stanza==4?heavens(p+.31*drift+float(stanza)*3.65):deepSky(p+.31*drift,float(stanza),pixel);
    if(stanza==1)return sky+andromeda(p+vec2(.15,-.19)+drift,t);
    if(stanza==2)return worlds(sky,p-vec2(.159,-.104)+drift,t);
    if(stanza==3)return sky+(has_model?vec3(0.):engraving(p+drift,t));
    if(stanza==5)return jovian(sky,p);
    pole=normalize(vec3(.27+.12*sin(t),.9,.208+.096*cos(t)));
    vec2 q=p+drift;
    if(stanza==4){
        clock_time=vec2(seconds*.4,seconds);
        vec4 bh=black_hole(ray,ray,vec3(q/.109,0),.109,3);
        return bh.rgb*(.89+.23*cloud(29.*q))+sky*(1.-bh.a);
    }
    clock_time=vec2(seconds*2600.,seconds);
    pole=normalize(vec3(-.38+.19*sin(t),.9,.64+.16*cos(t)));
    q+=vec2(.13,.114);
    vec4 disk=nursery(vec3(q/.82,0),ray,true);
    float r=length(q);
    return disk.rgb*1.17+sky*(1.-disk.a)+gold*(1.41*bell(r*73.)+.84*bell(r*12.));
}
void main(){
    u_solar_clock=vec2(0.,seconds);
    pixel=1./min(viewport.x,viewport.y);
    vec2 p=.5*v_ndc*viewport*pixel;
    vec3 c=scene(p,seconds*.097);
    // Split tone the shadows, leave room for the lettering in the middle.
    float shade=smoothstep(.059,.286,abs(p.y));
    vec3 ink=c*(1.18+.16*ice)/(1.+.39*c);
    ink*=1.-.28*dot(v_ndc,v_ndc);
    frag=vec4(light*ink*(.21+.47*shade),1.);
}
