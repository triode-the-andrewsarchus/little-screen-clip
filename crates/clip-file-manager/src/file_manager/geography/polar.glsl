// Magnetic coordinates in the rotating surface frame. Giant-planet
// ultraviolet and infrared emission is translated into visible color.
uniform bool u_auroras = true;
const vec3 earthPole=vec3(.0506,-.1553,.98657);
vec3 aurora(int id,vec3 pole,vec3 n,vec3 sunlight,float height){
    if(!u_auroras)return vec3(0.);
    float lat=dot(n,pole);
    float colat=acos(clamp(abs(lat),0.,1.));
    if(colat>.67)return vec3(0.);
    vec3 east=normalize(cross(pole,vec3(1,0,0)));
    vec3 north=cross(east,pole);
    float phi=atan(dot(n,east),dot(n,north));
    float clockAngle=atan(dot(sunlight,east),dot(sunlight,north));
    float local=phi-clockAngle;
    float night=1.-smoothstep(-.32,.16,dot(n,sunlight));
    float arc=id==399 ? .36 : id==699 ? .24 : .283;
    arc+=.033*cos(local+2.9)+.021*sin(3.*phi+clockAngle)+.009*sin(11.*phi-2.*local);
    float twist=phi+.016*sin(8.*phi+local)+.025*height;
    float folds=sin(31.*twist+3.*local)+.48*sin(57.*twist-4.*local);
    float d=(colat-arc-.005*folds)/.023;
    float veil=.58*exp(-d*d)+.18*exp(-.12*d*d)+.21*exp(-4.*(d-1.7)*(d-1.7));
    float intensity=veil*(.72+.19*folds)*(.68+.32*cos(2.*local+phi));
    if(id==399)return intensity*night*mix(vec3(.07,.56,.26),vec3(.34,.052,.115),height);
    if(id>=799)intensity*=.65*smoothstep(.05,.95,cos(2.*local+.6*sign(lat)));
    vec3 tint=id==599 ? vec3(.18,.59,1.) : vec3(.31,.38,.86);
    return intensity*(.35+.65*night)*mix(tint,vec3(.51,.12,.76),height);
}
