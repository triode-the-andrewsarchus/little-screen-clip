#version 330 core
layout(location=0) in vec3 a_position;
layout(location=1) in vec3 a_normal;
layout(location=2) in vec2 a_uv;
layout(location=3) in vec4 a_material;
uniform vec2 u_angles;
uniform vec2 u_scale;
uniform vec2 u_pan;
uniform int u_pass;
uniform float u_floor;
uniform bool u_on_map;
uniform vec3 u_site_eye;
uniform mat3 u_site_axes;
uniform vec2 u_half_fov;
out vec3 v_normal;
out vec3 v_shadow;
out vec2 v_uv;
flat out vec4 v_material;
out vec3 v_ray;
flat out vec3 v_eye;
flat out vec3 v_sun;
void main(){
    vec2 c=cos(u_angles), s=sin(u_angles);
    vec3 right=vec3(c.x,0.,-s.x);
    vec3 back=vec3(s.x*c.y,s.y,c.x*c.y);
    mat3 axes=mat3(right,cross(back,right),back);
    v_uv=a_uv;
    v_material=a_material;
    // Plane-parallel illumination in the model frame. The camera can
    // move around the probe without the shadow of the feed moving too.
    vec3 star=normalize(vec3(-.56,.72,.41));
    vec3 lateral=normalize(cross(vec3(0,1,0),star));
    vec3 projected=a_position*mat3(lateral,cross(star,lateral),-star);
    if(u_pass==4){
        gl_Position=vec4(projected,1.);
        return;
    }
    if(u_pass==0){
        v_shadow=.5+.5*projected;
        v_sun=transpose(axes)*star;
        vec3 p=transpose(axes)*a_position;
        v_normal=transpose(axes)*a_normal;
        gl_Position=vec4(p.xy*u_scale+u_pan,-p.z*.9,1.);
        return;
    }

    // A low local Sun and one perspective camera for the terrain, shadow and Eagle.
    const float distance_to_target=3.2;
    v_sun=normalize(vec3(-.56,.19,.83));
    v_eye=back*distance_to_target;
    if(u_pass==1){
        vec2 corner=vec2((gl_VertexID<<1)&2, gl_VertexID&2)*2.-1.;
        v_ray=axes*vec3((corner-u_pan)/u_scale,-distance_to_target);
        gl_Position=vec4(corner,.9999,1.);
        return;
    }
    vec3 world=a_position;
    if(u_pass==2)
        world-=v_sun*((world.y-u_floor)/v_sun.y);
    if(u_on_map){
        v_eye=u_site_eye;
        world.y-=u_floor;
        v_ray=world-v_eye;
        v_normal=a_normal;
        vec3 local=transpose(u_site_axes)*v_ray;
        gl_Position=vec4(local.xy/u_half_fov,u_pass==2 ? 0. : -.4,-local.z);
        return;
    }
    v_ray=world-v_eye;
    v_normal=a_normal;
    vec3 p=transpose(axes)*world;
    float w=distance_to_target-p.z;
    // All shadow triangles share one depth. LESS prevents overlapping triangles
    // from repeatedly darkening a patch of soil.
    gl_Position=vec4(p.xy*u_scale*distance_to_target+u_pan*w,u_pass==2 ? 0. : -.4,w);
}
