// Smooth interplanetary dust fan. Kelsall-like density and inclination,
// with a visual scattering phase function. Distances in ecliptic AU.
vec3 zodiacal(vec3 ray, vec3 eye) {
    float distanceAU=length(eye);
    if (distanceAU<.055 || distanceAU>10.) return vec3(0.);
    float start=dot(eye,ray);
    // Bound the quadrature scale at the inner dust edge, so rays aimed
    // straight toward the Sun still sample the illuminated foreground.
    float impact=max(.08,length(cross(ray,eye)));
    if (impact>=5.2 || (distanceAU>=5.2 && start>=0.)) return vec3(0.);
    // Under t = impact*tan(theta), dt/r^2 = dtheta/impact. This
    // concentrates samples around perihelion even at grazing angles.
    float stop=acos(impact/5.2);
    float angle=max(-stop,atan(start,impact));
    float stepAngle=(stop-angle)/16.;
    vec3 closest=eye-start*ray;
    vec3 pole=vec3(.03461,-.00755,.99937);
    float dust=0.;
    for(int i=0;i<16;i++){
        float theta=angle+(float(i)+.5)*stepAngle;
        float radius=impact/cos(theta);
        vec3 p=closest+ray*(impact*tan(theta));
        float h=abs(dot(p,pole))/radius;
        float g=h<.189 ? h*h/.378 : h-.0945;
        float density=pow(max(radius,.07),-1.34)*exp(-4.14*pow(g,.94));
        float mu=-sin(theta);
        float phase=.84*pow(1.16-.8*mu,-1.5)+.28*exp(-90.*(1.+mu));
        dust+=density*phase*smoothstep(.065,.115,radius)*(1.-smoothstep(3.5,5.2,radius));
    }
    return vec3(.131,.111,.085)*(1.-exp(-.046*dust*stepAngle/impact));
}
