#version 330 core
// The last chart. Procedural animals and pearls over the survey sky.
in vec2 v_ndc;
out vec4 frag;
uniform sampler2D web;
uniform int stanza;
uniform vec2 viewport;
uniform float depth, seconds, light;
const float PI=3.14159265;
const vec3 gold=vec3(1.,.65,.34), ice=vec3(.52,.97,1.), rose=vec3(1.,.28,.21);

#include <disk>
#include <celestial>
#include <stardust>

// The closing portrait uses one sphere in turtle coordinates for the foot
// placement, projected limb, shadow receiver and ray depth test.
const float portraitSize=.32;
const vec2 portraitCenter=vec2(-.065*portraitSize,.205-1.019*portraitSize);
const float orbRadius=1.59/portraitSize, orbDrop=orbRadius+.309;
const vec3 portraitEye=normalize(vec3(0.,.344,.939));
const vec2 orbCenter=vec2(0.,-orbDrop*portraitEye.z);
float orbSurface(vec2 local){
    vec2 d=local-orbCenter;
    float h=orbRadius*orbRadius-dot(d,d);
    return h>0.?sqrt(h)-orbDrop*portraitEye.y:-3.;
}
float contactShadow(vec2 feet){
    vec2 delta=abs(feet)-vec2(.92,.765);
    vec2 axis=vec2(.923,.385);
    float contact=length(vec2(dot(delta,axis)*3.9,dot(delta,axis.yx*vec2(-1,1))*8.));
    return 1.-.78*bell(contact);
}

// Related to the chart inside the first pearl, with a different orientation,
// density field and diffraction colours for each neighbouring universe.
vec3 pearl(vec3 bg,vec2 q,float k,float opacity,float pixel){
    float r=length(q);
    if(r>1.67)return bg;
    vec3 hue=mix(vec3(.21,.66,1.),vec3(.96,.34,.61),k);
    vec3 edge=mix(ice,gold,.5+.48*sin(3.*q.x+9.*k+q.y));
    float w=clamp(pixel,stanza==7?.004:.018,.18);
    vec3 glow=hue*(.43*bell((r-1.)*5.)+.12*bell((r-1.)*2.));
    // Keep the halo close to this much larger limb so it does not
    // wash out the title above the turtle.
    if(stanza==7)glow*=bell(max(0.,r-1.)*10.);
    float angle=6.28*k;
    vec2 v=mat2(cos(angle),sin(angle),-sin(angle),cos(angle))*q;
    vec2 chart=vec2(textureSize(web,0));
    vec2 uv=.5+.43*v*(1.+.17*r*r)*min(chart.x,chart.y)/chart;
    vec3 webbing=textureLod(web,clamp(uv,0.,1.),max(0.,log2(pixel*chart.y*.48))).rgb;
    float dust=cloud(v*3.+13.*k);
    vec3 c=hue*(.58*sq(dust)+.27*pow(min(r,1.),5.))+webbing*1.7;
    c+=edge*(.64*bell((r-(stanza==7?.996:.98))/w)*min(1.,.018/w)+sparks(v*9.+4.*k,9.*pixel));
    return bg+opacity*(1.-smoothstep(1.31,1.67,r))*(glow+(c-bg)*(1.-smoothstep(1.-w,1.+w,r)));
}
// The 150 centres are a fixed logarithmic spiral with angular scatter.
// A pearl's glow fits inside .39 times its distance from the vanishing
// point, so a fragment need only visit the neighbouring radial interval.
// No recycling, crossfade or per-frame population changes.
vec3 multiverse(vec2 q,float level,float px){
    // More distant than the pearls, and receding about the same point.
    vec3 c=.57*deepSky(q*exp2(.006*level),1.31,px);
    float remote=exp2(-.008*level);
    for(int i=0;i<3;i++){
        float k=float(i);
        float r=(1.07+.43*k)*remote;
        float angle=2.91+2.46*k;
        vec2 center=vec2(cos(angle),sin(angle))*(r+.303+.066*k);
        c=pearl(c,(q-center)/r,.85-.34*k,.29,px/r);
    }
    float origin=16.+1.27*level;
    float radial=log2(max(.000001,length(q))/.58)/.105+origin;
    int first=max(0,int(ceil(radial-5.)));
    int last=min(149,int(floor(radial+7.)));
    for(int i=last;i>=first;i--){
        float id=float(i);
        float d=.58*exp2(.105*(id-origin));
        float angle=2.399963*id+.91*hash(vec2(id,5.));
        float r=d*(.062+.164*sq(hash(vec2(id,13.))));
        if(2.*r<px)continue;
        vec2 v=q-d*vec2(cos(angle),sin(angle));
        if(dot(v,v)>2.79*r*r)continue;
        c=pearl(c,v/r,hash(vec2(id,47.)),.57+.31*hash(vec2(id,31.)),px/r);
    }
    return c;
}
vec3 night(vec2 p,float px){
    vec2 q=p-vec2(0.,.205);
    float farZ=max(depth-1.,0.);
    vec3 c=stanza==0?multiverse(q,farZ,px):vec3(.004,.008,.026);
    for(int i=0;i<4;i++){
        float t=farZ*(i<2?.093:.32);
        float k=floor(t)+float(i%2);
        float z=t-k;
        vec2 r=q*exp2(z)+vec2(hash(vec2(k,5.)),hash(vec2(k,6.)))*13.;
        if(i>=2)r=r*1.66+9.;
        float dust=cloud(r*3.+cloud(r*4.));
        float veil=bell(6.*(.25*sin(4.*r.x+r.y)+dust*.61-.42));
        vec3 tone=mix(vec3(.06,.31,.45),vec3(.37,.10,.47),cloud(r*2.+8.));
        float density=sq(dust)*(.23+veil)*(.5+.5*cos(PI*z));
        c=mix(c,tone,density*(stanza==0?.21:.83));
    }
    if(stanza==7){
        vec2 local=(p-portraitCenter)/portraitSize;
        vec2 sphere=(local-orbCenter)/orbRadius;
        c=pearl(c,sphere,.27,1.,px/(portraitSize*orbRadius));
        if(dot(sphere,sphere)<1.){
            float z=orbSurface(local)*portraitEye.z-local.y*portraitEye.y;
            c*=contactShadow(vec2(local.x,z));
            c*=1.-.66*bell(length(vec2(local.x,1.53*z))*1.34);
        }
    }
    return c;
}

// Sculpt the animal in its own local space. Distances drive *both* ray
// intersections and normals: the seams, raised lids and webbing cast a
// silhouette even when the turtle is viewed almost edge-on.
const int SHELL=0, HEAD=1, TAIL=2, LEGS=3;
float join(float a,float b,float w){
    return min(a,b)-.25*w*sq(max(1.-abs(a-b)/w,0.));
}
float oval(vec3 p,vec3 size){
    vec3 q=p/size;
    float r=length(q);
    return r*(r-1.)/max(length(q/size),.001);
}
float tube(vec3 p,vec3 a,vec3 b,float ra,float rb){
    vec3 v=b-a;
    float t=clamp(dot(p-a,v)/dot(v,v),0.,1.);
    return length(p-a-t*v)-mix(ra,rb,t);
}

// Central hexagons meet paired costals along a zigzag. Get the distance
// to the nearest suture in shell units, including the short end plates.
vec3 plate(vec3 q){
    float x=asin(clamp(q.x/length(q),-.9999,.9999))*1.65;
    float angle=atan(abs(q.z),max(.001,q.y));
    float crown=.60-.46*abs(fract(x+.5)-.5);
    float edge=abs(angle-crown)*.57;
    float row=angle<crown?0.:1.;
    if(row==1. && abs(x)>1.97)row=0.;
    float u=x+.5*row;
    if(abs(u)<2.5)edge=min(edge,(.5-abs(fract(u+.5)-.5))*.47);
    edge=min(edge,abs(angle-1.23)*.56);
    if(angle>1.23) {
        row=2.;
        u=atan(q.x,abs(q.z))*3.82;
        edge=min(edge,(.5-abs(fract(u+.5)-.5))*.22);
    }
    return vec3(edge,hash(vec2(floor(u+.5),row)),row);
}
vec3 dome(vec3 p){
    return vec3(p.x,(p.y+.118)/.654,p.z/(.756-.046*p.x));
}
float age;
float margin(vec3 p){
    float a=atan(p.x,abs(p.z)/.78)*12.;
    float r=length(vec2(p.x,p.z/(.77-.045*p.x)));
    float flare=smoothstep(.93,1.07,r);
    float ripple=cos(2.*a+.3*sin(a));
    float y=p.y+.004-(.053+.021*ripple)*flare+.009*ripple*smoothstep(.92,1.,r);
    float lip=1.043-.018*p.x+.008*ripple;
    float band=abs(y)-(.052-.035*flare);
    return -join(-band,-max(r-lip,.892-r),.029);
}
// The nuchal scute arches over a recessed throat. Deform the lip and
// adjacent costals together so the seam follows the opening.
vec3 rimSpace(vec3 p){
    float collar=smoothstep(.69,.958,p.x)*(1.-smoothstep(.105,.356,abs(p.z)));
    p.xy+=collar*vec2(.074,-.101);
    return p;
}
float shell(vec3 bodyPoint){
    vec3 p=rimSpace(bodyPoint);
    vec3 q=dome(p);
    float raw=length(q)-1.;
    float d=raw*.63;
    if(abs(raw)<.094 && p.y>0.){
        float edge=plate(q).x;
        // Convex scute crowns, inset channels and nested growth rings.
        d+=.021*bell(edge/.019)-.011*smoothstep(.012,.124,edge);
        d+=(.0008+.00074*age)*cos((89.+201.*age)*edge)*exp(-edge*9.);
    }
    d=max(d,.005-p.y);
    if(p.y>.18)return min(d,p.y-.12);
    // The plastron is narrow at both pairs of limb sockets. Only the
    // central bridge joins it to the carapace, leaving room to paddle.
    float rim=margin(p);
    p=bodyPoint;
    float waist=smoothstep(.22,.69,abs(p.x));
    float body=oval(p-vec3(0,-.097,0),vec3(.904,.178,.692-.281*waist));
    float bottom=oval(p-vec3(.049,-.244,0),vec3(.976,.055,.634-.23*waist));
    return min(min(d,rim),join(body,bottom,.024));
}
vec3 skull;
float blink;
vec3 socket(vec3 h){
    h.z=abs(h.z);
    vec3 p=h-vec3(.126,.055,.131);
    return vec3(.82*p.x-.572*p.z,p.y,.572*p.x+.82*p.z);
}
float mouth(vec3 h){
    return h.y+.043-.035*h.x+.26*sq(h.x-.267)-.007*bell((h.x-.26)/.04);
}
const vec3 nostril=vec3(.322,.04,.033);
float face(vec3 p){
    vec3 h=p-skull;
    h.z=abs(h.z);
    vec3 n=skull-vec3(.087,.018,0.);
    vec3 throat=vec3(.993,-.074,0.);
    float base=tube(p,vec3(.733,-.11,0),throat,.131,.105);
    float neck=join(base,tube(p,throat,n,.105,.101),.034);
    neck+=.005*sin(94.*p.x+21.*p.y+3.*sin(21.*p.x))*
        smoothstep(.81,1.,p.x);
    float top=oval(h,vec3(.242,.146,.154));
    float taper=smoothstep(.107,.348,h.x);
    float snout=oval(h-vec3(.169,.002,0),vec3(.176,.096-.049*taper,.134-.078*taper));
    snout=join(snout,oval(h-vec3(.30,.027,0),vec3(.049,.029,.045)),.017);
    float jaw=oval(h-vec3(.086,-.056,0),vec3(.199,.067,.129));
    float d=join(neck,join(join(top,snout,.046),jaw,.022),.055);
    if(h.x<-.03 || d>.08)return d;
    vec3 e=socket(h);
    d=join(d,length(e-vec3(0,0,-.026))-.073,.026);
    float lid=length(e.xy*vec2(.84,1.16))-.050;
    float ring=length(vec2(lid,e.z-.025))-.011;
    float globe=length(e-vec3(0,0,.015))-.053;
    float slit=abs(e.y+.003)-(.039-.037*blink)+7.*sq(e.x);
    d=join(d,ring,.012);
    d=min(d,max(globe,slit));
    d=min(d,max(globe-.003,-slit+.002));
    d+=.008*bell(mouth(h)/.005)*smoothstep(.063,.14,h.x);
    float nose=length(h-nostril);
    return max(d,.012-nose);
}

// A swept taper from shoulder to bent elbow to wrist. Flatten the palm
// and spread five fingers in a fan; front and rear feet have different poses.
vec3 elbow,wrist,palm;
float side,dir;
const int DUET=8;
// A bout lasts four seconds. The courting turtle reaches, vibrates its
// foreclaws in two bursts, then withdraws before its partner responds.
float reach,flutter,wave;
float display(float t){
    return smoothstep(.55,1.23,t)*(1.-smoothstep(3.05,3.75,t));
}
float burst(float t){
    return smoothstep(1.12,1.38,t)*(1.-smoothstep(2.93,3.08,t))*
           (1.-.94*bell((t-2.06)/.16));
}
// Transform between neighbours in the common horizontal plane. Matching
// the projection here keeps the pads in place even when headings oppose.
const float ratio=2.45, rise=1.08;
bool grounded;
mat2 below;
vec2 shift;
float heading(float id){
    return id>0. && id<99. && hash(vec2(id,37.))<.5?-1.:1.;
}
float bearing(float id){
    if(id==0. || id==99.)return 0.;
    return radians(10.)*(2.*hash(vec2(id,81.))-1.);
}
mat2 orientation(float id){
    float a=bearing(id), h=heading(id);
    return mat2(cos(a)*h,sin(a),-sin(a)*h,cos(a));
}
vec2 alignment(float id){
    return transpose(orientation(id+1.))*vec2(.065*(heading(id+1.)-heading(id)/ratio),0.);
}
float support(vec2 foot){
    vec2 xz=foot*vec2(dir,side);
    if(stanza==7){
        return sqrt(orbRadius*orbRadius-dot(xz,xz))-orbDrop;
    }
    vec2 s=below*xz/ratio+shift;
    s.y/=.756-.046*s.x;
    float y=sqrt(max(.001,1.-dot(s,s)));
    return ratio*(.654*y-.111)-(ratio-1.)*rise/.964;
}
mat3 paw;
vec3 hand(vec3 p){
    return (p-palm)*paw;
}
float limb(vec3 p){
    p.xz*=vec2(dir,side);
    float arm=tube(p,vec3(.553,-.138,.395),elbow,.112,.094);
    float fore=tube(p,elbow,wrist,.094,.063);
    float d=join(arm,fore,.068);
    d+=.0043*sin(89.*length(p-elbow)+3.*sin(p.y*23.))*bell(length(p-elbow)*4.);
    vec3 f=hand(p);
    if(grounded){
        // Roll the underside of the palm and each toe onto the local dome.
        float pad=mix(.045,.015,smoothstep(-.036,.158,f.x));
        f.y=p.y-support(p.xz)-pad;
    }else f.y+=mix(.28,.05,wave)*f.x;
    float foot=oval(f+vec3(.05,0,0),vec3(.127,.043,.104));
    d=join(d,foot,.052);
    if(f.x<-.01 || abs(f.y)>.145 || abs(f.z)>.26)return d;
    float spread=.041+(.22-.065*wave)*f.x;
    float i=clamp(round(f.z/spread),-2.,2.);
    float end=.188-.016*i*i;
    f.z-=i*spread;
    if(!grounded)f.y+=mix(1.85,.57,wave)*sq(max(f.x-.070,0.));
    float digit=tube(f,vec3(.014,0,0),vec3(end,0,0),.027,.014);
    float scallop=.118-.044*sq(2.*f.z/spread)-.008*i*i;
    float membrane=max(abs(f.y+.009)-.005,max(f.x-scallop,abs(f.z+i*spread)-2.*spread));
    digit=join(digit,membrane,.007);
    float reachTip=end+.058+.017*dir+.076*wave;
    float nail=tube(f,vec3(end,0,0),vec3(reachTip,-.011,-.009*i*wave),.014,.001);
    return min(join(d,digit,.011),nail);
}
float surface(vec3 p,int part){
    if(part==SHELL)return shell(p);
    if(part==HEAD)return face(p);
    if(part==LEGS)return limb(p);
    return tube(p,vec3(-.76,-.035,0),vec3(-1.27,-.139,.075),.105,.002);
}

vec3 origin,eye,point,normal;
float nearest,seed,px;
int hit;
void pose(int region,float phase){
    dir=region<5?1.:-1.;
    side=(region%2==1)?1.:-1.;
    float sweep=.081*sin(phase+side*1.63+dir);
    elbow=vec3(.69-.066*dir,-.19,.645);
    wrist=vec3(.79+sweep,-.275+.65*sweep,.926-.066*dir);
    wave=dir>0.?reach:0.;
    if(grounded){
        wrist=vec3(.754,0.,.696);
        wrist.y=support(wrist.xz)+.062;
        paw=mat3(vec3(.923,0,.385),vec3(0,1,0),vec3(-.385,0,.923));
        palm=wrist+.111*paw[0];
        return;
    }
    // The flattened hand flanks the other head. Pivot in the horizontal
    // plane and tremble inward with the long claws, keeping the elbow low.
    float beat=sin(31.*seconds+side*.48)*flutter;
    elbow=mix(elbow,vec3(.993,-.169,.568),wave);
    wrist=mix(wrist,vec3(1.507+.039*beat,.044,.342-.053*beat),wave);
    vec3 forward=normalize(mix(vec3(.837,0,.547),vec3(1.,.30,-.235-.177*beat),wave));
    vec3 up=normalize(mix(vec3(0,1,0),vec3(0,.09,1),wave));
    vec3 fan=normalize(cross(forward,up));
    paw=mat3(forward,cross(fan,forward),fan);
    palm=wrist+mix(vec3(.093,-.046,.079),.122*forward+vec3(0,.012,0),wave);
}
// Each body region has a tight bounding box and a separate distance
// field so rays over the shell never need to evaluate feet or eyes.
void trace(int region,float phase){
    int part=region<3?region:LEGS;
    vec3 center,ext;
    if(part==SHELL){
        center=vec3(0,.13,0);
        ext=vec3(1.12,.45,.91);
    }else if(part==HEAD){
        center=vec3(1.144,.042,0);
        ext=vec3(.557,.398,.22);
    }else if(part==TAIL){
        center=vec3(-1.,-.085,0);
        ext=vec3(.31,.17,.18);
    }else{
        pose(region,phase);
        center=vec3(.852*dir,-.212,.829*side);
        ext=vec3(.47,.333,.492);
        if(grounded){
            center=vec3(.83*dir,-.528,.68*side);
            ext=vec3(.496,.573,.435);
        }
        if(stanza==DUET && dir>0.){
            center=vec3(1.216,0.,.552*side);
            ext=vec3(.82,.51,.65);
        }
    }
    // Exactly side-on rays are parallel to the x slabs.
    vec3 inv=1./vec3(abs(eye.x)<1.e-7?1.e-7:eye.x,eye.yz);
    vec3 a=(center-origin)*inv,b=ext*abs(inv);
    vec3 lo=a-b,hi=a+b;
    float t=min(min(hi.x,hi.y),hi.z);
    float end=max(nearest,max(max(lo.x,lo.y),lo.z));
    if(t<=end)return;
    float eps=clamp(.29*px,.00038,.004);
    for(int k=0;k<48;k++){
        vec3 p=origin+t*eye;
        float d=surface(p,part);
        if(d<eps){
            // The supporting dome can hide the far toes at grazing angles.
            if(part==LEGS && stanza==0 && side<0.){
                vec3 ahead=p+.48*eye;
                if(ahead.y<support(ahead.xz*vec2(dir,side)))return;
            }
            nearest=t;
            hit=region;
            return;
        }
        t-=.78*d;
        if(t<=end)return;
    }
}

// One jittered candidate per cell. Link only short pairs, and let some
// nodes stand alone. The graph stays attached to this animal as it swims.
vec2 starAt(vec2 cell){
    return cell+.09+.82*vec2(hash(cell+3.),hash(cell+17.));
}
vec3 filigree(vec2 q,float footprint){
    q+=seed*83.;
    vec3 stars=vec3(0.);
    float line=2.;
    float w=.009+footprint*.52;
    for(int i=0;i<9;i++){
        vec2 cell=floor(q)+vec2(i%3-1,i/3-1);
        vec2 a=starAt(cell);
        float k=hash(cell+7.);
        vec2 v=q-a;
        float r=length(v);
        float pin=bell(r/(.025+w))*.042/(.025+w);
        stars+=mix(ice,gold,k)*(pin*(.48+1.75*k*k)+.22*bell(r/.121));
        if(k<.21)continue;
        for(int j=0;j<2;j++){
            vec2 delta=j==0?vec2(1.,0.):vec2(round(2.*hash(cell+9.)-1.),1.);
            vec2 b=starAt(cell+delta)-a;
            if(dot(b,b)>1.59 || hash(cell+delta+7.)<.15)continue;
            line=min(line,length(v-b*clamp(dot(v,b)/dot(b,b),0.,1.)));
        }
    }
    return stars+ice*.42*bell(line/w)*(.012/w);
}
vec3 carapace(){
    vec3 p=rimSpace(point);
    if(point.y<-.004 && margin(p)>.004){
        p=point;
        if(p.y>-.208){
            float folds=cloud(p.xy*45.+seed);
            float stripe=bell((p.y+.126+.017*sin(8.*p.x)+.029*folds)/.012);
            return vec3(.026,.044,.094)+ice*.12*folds+rose*.6*stripe;
        }
        float ridge=abs(fract(p.x*3.6)-.5);
        float seams=bell((p.y+.251+.019*sin(14.*p.x))/.007);
        float grain=cloud(p.xy*34.)+.27*cloud(p.xy*110.);
        return mix(vec3(.16,.047,.092),gold,.12+.31*grain+.33*bell(ridge/.04)+.28*seams);
    }
    vec3 q=dome(p);
    vec3 plateInfo=plate(q);
    float edge=plateInfo.x;
    vec2 v=vec2(asin(clamp(normalize(q).x,-1.,1.)),atan(q.z,q.y));
    vec2 gasUV=vec2(p.x,p.y-.43*p.z)+seed*7.;
    float swirl=cloud(gasUV*3.);
    float gas=cloud(gasUV*6.+2.2*swirl);
    float pearl=.5+.5*cos(7.*gas+3.*p.x+5.*p.y+seed*4.);
    vec3 tint=mix(vec3(.035,.81,.82),vec3(.72,.31,.97),pearl);
    tint=mix(tint,vec3(1.,.37,.55),.56*smoothstep(.64,.96,seed));
    vec3 c=mix(vec3(.01,.025,.108),tint,smoothstep(.30,.82,gas));
    c+=vec3(.85,.83,.71)*smoothstep(.61,.83,gas);
    c*=.59+.33*plateInfo.y;
    float wear=age*smoothstep(.08,.86,gas+.23*cloud(gasUV*22.));
    c=mix(c,c*.67+vec3(.32,.21,.113),wear);
    float rings=cos((89.+201.*age)*edge+swirl*1.6);
    c+=mix(tint,gold,age)*(.055+.095*age)*rings*exp(-6.*edge-53.*px);
    c+=filigree(v*vec2(7.4,5.1),px*8.);
    c+=ice*sparks(gasUV*16.,px*16.)+vec3(.92,.95,1.)*sparks(gasUV*42.,px*42.);
    // The margins have a scalloped vermilion border and paired ocelli.
    if(plateInfo.z>1.5 || margin(p)<.004){
        float a=atan(p.x,abs(p.z)/.78)*12.;
        float x=fract(a/PI+.5)-.5;
        float y=(p.y-.066)*10.+.24*smoothstep(.972,1.049,length(p.xz/vec2(1.,.77)));
        float marks=length(vec2(2.8*x,y));
        c*=.31;
        c+=rose*(.91*bell((marks-.79)*5.)+.35*bell(x*5.));
        c+=gold*(.65*bell((marks-.49)*10.)+.5*bell((abs(x)-.47)*26.));
        if(margin(p)<.004){
            edge=(.5-abs(x))*.19;
            c+=ice*.35*bell((length(p.xz/vec2(1.,.77))-1.031)*175.);
        }
    }
    vec3 thread=mix(ice,gold,.28+.51*plateInfo.y);
    c*=.32+.68*smoothstep(.003,.028,edge);
    c+=thread*(.63*bell((edge-.018)/(.003+px))+.20*bell(edge/.032))*.006/(.006+.32*px);
    return c;
}
vec3 skin(int part){
    vec3 p=point;
    vec2 v=p.xy+vec2(.36,-.49)*p.z;
    float spots=cloud(12.*v+seed);
    float grain=cloud(74.*v+seed);
    float axis=part==LEGS?length(vec3(abs(p.x),p.y,abs(p.z))-elbow):p.x;
    float furrow=sin(axis*134.+9.*spots+3.*grain+15.*p.y);
    float detail=exp(-47.*px);
    vec3 rough=vec3(furrow,grain*5.-2.5,sin(11.*grain));
    vec3 fold=rough-dot(normal,rough)*normal;
    vec3 c=vec3(.012,.042,.126)+mix(vec3(.42,.08,.58),ice,spots)*sq(spots)*.56;
    if(part==HEAD){
        vec3 h=p-skull;
        vec3 e=socket(h);
        float w=abs(e.y+.003)-(.039-.037*blink)+7.*sq(e.x);
        if(w<.001 && e.z>.024 && length(e.xy)<.05){
            vec2 a=e.xy-vec2(.003,.003);
            float d=length(a);
            float fibers=.76+.24*cos(33.*atan(a.y,a.x));
            c=vec3(.008,.019,.05)+gold*fibers*bell((d-.025)/.007);
            c+=ice*.71*bell((d-.035)/.002);
            c+=vec3(1.)*1.9*bell(length(a-vec2(.008,.012))/.006);
            return c;
        }
        float lid=length(e.xy*vec2(.84,1.16));
        c+=ice*.64*bell((lid-.052)/.004);
        c+=gold*.52*bell((lid-.063)/.005)*smoothstep(.001,.026,e.y);
        vec2 cheek=h.xy*vec2(1.,1.23);
        c+=gold*(1.-smoothstep(.028,.034,length(cheek-vec2(-.007,.048))));
        c+=gold*(1.-smoothstep(.015,.021,length(cheek-vec2(-.090,.026))));
        float bend=smoothstep(.982,skull.x-.071,p.x);
        float y=p.y-mix(-.081,skull.y,bend)-.032*sin(9.*h.x)+.008*spots;
        c*=.47+.53*smoothstep(.885,1.083,p.x);
        vec3 stripe=mix(rose,gold,smoothstep(-.27,-.04,h.x));
        c+=stripe*(bell((y+.058)/.009)+.8*bell((y+.091)/.007))*(1.-smoothstep(.04,.19,h.x));
        c+=rose*bell((y-.027)/.009)*(1.-smoothstep(-.22,-.15,h.x));
        c*=1.-.96*bell(mouth(h)/.006)*smoothstep(.046,.14,h.x);
        c*=1.-.94*bell(length(vec3(h.xy,abs(h.z))-nostril)/.014);
    } else if(part==LEGS){
        p.xz*=vec2(dir,side);
        vec3 f=hand(p);
        float y=p.y-mix(elbow.y,wrist.y,smoothstep(.57,.96,p.z))+.012*sin(p.z*22.);
        float stripe=bell((y-.045)/.014)+.8*bell((y+.022)/.011);
        c+=rose*stripe*(1.-smoothstep(-.14,-.02,f.x));
        c+=gold*.71*bell((y+.063)/.006);
        float toe=f.z/(.041+(.22-.065*wave)*max(f.x,0.));
        c+=rose*.76*bell(10.*(toe-round(toe)))*smoothstep(-.12,.06,f.x);
        if(f.x>.178-.016*sq(clamp(round(toe),-2.,2.)))return gold;
    } else c+=rose*.72*bell((p.y-.21*p.x-.124)/.009);
    normal=normalize(normal+fold*(.21+.14*age)*detail);
    c*=1.+detail*(.45*furrow+.92*(grain-.5));
    return c+filigree(v*18.,px*18.)*.54+ice*.67*sparks(v*27.,px*27.);
}
vec3 material(int part){
    vec3 c=part==SHELL?carapace():skin(part);
    float facing=clamp(dot(normal,eye),0.,1.);
    float lit=max(0.,dot(normal,normalize(vec3(.35,.88,.32))));
    float ao=smoothstep(-.8,.35,point.z+.65*point.y);
    c*=(.53+.67*lit)*(.42+.58*ao);
    vec3 sheen=mix(vec3(.61,.43,1.),ice,.5+.48*sin(6.*facing+seed*9.));
    c+=sheen*(.65*pow(1.-facing,3.)+.11*pow(lit,9.));
    c+=gold*.17*pow(max(0.,-normal.y),5.);
    return c*(1.-.66*bell(length(point.xz)*3.2)*smoothstep(.3,.5,point.y));
}
vec3 turtle(vec3 bg,vec2 local,float index,float pixel,bool behindPartner){
    px=pixel;
    seed=hash(vec2(index,2.73));
    age=min(1.,index/99.);
    float phase=seconds*.72+seed*24.;
    // A stable heading per generation, including on reverse scroll.
    float yaw=bearing(index);
    grounded=stanza!=DUET;
    if(grounded){
        below=transpose(orientation(index+1.))*orientation(index);
        shift=alignment(index);
    }
    reach=0.;
    flutter=0.;
    if(stanza==DUET){
        float t=mod(seconds+(index==99.?0.:4.),8.);
        reach=display(t);
        flutter=burst(t);
        yaw=.177;
    }
    vec3 right=vec3(cos(yaw),0,-sin(yaw));
    eye=stanza==7?portraitEye:normalize(vec3(sin(yaw)*.964,stanza==DUET?.198:.266,cos(yaw)*.964));
    origin=right*local.x+cross(eye,right)*local.y;
    float stretch=stanza==DUET?0.:.112*(hash(vec2(index,29.))-.32)+.009*sin(phase*.56);
    skull=vec3(1.24+stretch,.128+.56*stretch+.017*sin(phase),0);
    blink=bell((fract(.17*seconds+seed)-.5)*47.);
    if(stanza==DUET){
        float receive=mod(seconds+(index==99.?4.:0.),8.);
        skull.y+=.036*display(receive);
        blink=max(blink,.89*bell((receive-1.48)/.23)+.72*bell((receive-2.61)/.16));
    }
    nearest=stanza==7?orbSurface(local):-3.;
    hit=-1;
    int regions=(local.y<(stanza==DUET?.55:.27) && local.y>-1.4)?7:3;
    for(int i=0;i<regions;i++){
        // The far foreleg passes behind the receiving animal. Its near
        // counterpart is free to cross the cheek and tap it.
        if(behindPartner && i==4)continue;
        trace(i,phase);
    }
    if(hit>=0){
        int part=min(hit,LEGS);
        if(part==LEGS)pose(hit,phase);
        point=origin+nearest*eye;
        // Only the nearest visible surface needs a normal or a material.
        const vec3 tetra[4]=vec3[4](vec3(1,-1,-1),vec3(-1,-1,1),vec3(-1,1,-1),vec3(1));
        vec3 gradient=vec3(0.);
        for(int i=0;i<4;i++){
            vec3 v=tetra[i];
            gradient+=v*surface(point+v*clamp(.24*px,.00084,.00336),part);
        }
        normal=normalize(gradient);
        vec3 color=material(part);
        if(part==SHELL && stanza==0 && index>0. && point.y>.1){
            // Project the upper animal's four footprints back onto this shell.
            vec2 top=transpose(orientation(index-1.))*orientation(index)
                         *(point.xz-alignment(index-1.))*ratio;
            color*=contactShadow(top);
        }
        return color;
    }
    if(behindPartner)return bg;
    float d=length(local*vec2(1.,1.73));
    vec3 glow=mix(ice,vec3(.71,.38,1.),seed);
    return bg+glow*.16*bell(max(d-.86,0.)*5.)*smoothstep(-.42,.18,local.y);
}
vec3 universe(vec3 bg,vec2 p,float size,float reveal,float px){
    float radius=.53*size;
    vec2 q=(p-vec2(0.,.205+(1.07-rise)*size)*smoothstep(0.,.49,reveal))/radius;
    float r=length(q);
    float a=smoothstep(0.,.95,reveal);
    bg+=a*vec3(.34,.48,.97)*(.4*bell((r-1.)*5.)+.15*bell((r-1.)*2.));
    if(r>1.+px/radius)return bg;
    // Keep the original aspect ratio inside the sphere, even after the
    // toolbar disappears or the window changes shape during the descent.
    vec2 chart=vec2(textureSize(web,0));
    vec2 fit=min(chart.x,chart.y)/chart;
    vec2 at=mix(v_ndc,q*fit*max(1.,2.*radius)*(1.+.28*r*r),a);
    vec3 c=textureLod(web,clamp(.5+.5*at,0.,1.),max(0.,log2(.5/radius))).rgb;
    c*=(1.+1.7*a)*(1.-a*smoothstep(.94,1.,max(abs(at.x),abs(at.y))));
    float field=cloud(q*2.7+2.);
    c+=a*(vec3(.19,.21,.62)*field*field+ice*sparks(q*11.,px/radius*11.));
    c+=a*mix(ice,vec3(1.,.52,.85),.5+.5*q.x)*(.4*pow(r,6.)+.85*bell((r-.98)*57.));
    return mix(c,bg,smoothstep(1.-px/radius,1.+px/radius,r));
}
void main(){
    float px=1./min(viewport.x,viewport.y);
    vec2 p=.5*v_ndc*viewport*px;
    float reveal=smoothstep(0.,1.,depth);
    float level=max(0.,depth-1.);
    float zoom=exp2((1.-reveal)*log2(length(viewport)*px/.32));
    if(depth==0.){
        frag=vec4(textureLod(web,.5+.5*v_ndc,0.).rgb,1.);
        return;
    }
    vec3 color=night(p,px);
    int rays=viewport.x*viewport.y>2304000.?1:2;
    vec3 samples[2]=vec3[2](color,color);
    bvec2 silhouette=bvec2(false);
    // The centres form a geometric series with a common vanishing point.
    // Index relative to the viewer so even turtle 100 retains full precision.
    for(int j=3;j>=-6;j--){
        float index=floor(level)+float(j);
        float size;
        vec2 local;
        float mirror=1.;
        if(stanza==DUET){
            if(j!=0 && j!=-1)continue;
            // Draw the reaching partner last so the near palm overlaps
            // the opposite cheek. Both share a single waterline.
            float t=mod(seconds,8.);
            bool left=(j==-1)==(t<4.);
            index=left?99.:1.;
            size=min(.41,.158*viewport.x*px);
            float gap=1.74-.125*display(mod(t,4.));
            float bob=.021*sin(seconds*2.1+(left?0.:1.4));
            mirror=left?1.:-1.;
            local=vec2(mirror*p.x/size+gap,p.y/size+.046-bob);
        }else if(stanza==7){
            if(j!=0)continue;
            size=portraitSize;
            local=(p-portraitCenter)/size;
        }else{
            // The camera stops at 100. Keep drawing the supporting shell
            // beyond that stop so the pile never ends in empty sky.
            if(index<0.)continue;
            size=.32*pow(ratio,index-level)*zoom;
            if(size<px*1.4)continue;
            vec2 center=vec2(-.065*size,.205-rise*size);
            mirror=heading(index);
            local=(vec2(mirror*p.x,p.y)-center)/size;
        }
        if(abs(local.x)>(stanza==DUET?2.05:1.7) || local.y< -1.41 || local.y>.77)continue;
        // Keep each subpixel's silhouette until both animals have been
        // traced. Mirror the offset with the pose, so both test the same ray.
        for(int i=0;i<rays;i++){
            float offset=(float(i)-.5*float(rays-1))*.5*px/size;
            vec2 at=local+vec2(mirror,1.)*offset;
            samples[i]=turtle(samples[i],at,index,px/size,silhouette[i]);
            silhouette[i]=stanza==DUET && hit>=0;
        }
    }
    color=rays==1?samples[0]:.5*(samples[0]+samples[1]);
    float size=.32*pow(ratio,-min(level,10.))*zoom;
    if(stanza==0 && 1.06*size>=px)color=universe(color,p,size,reveal,px);
    frag=vec4(color*light,1.);
}
