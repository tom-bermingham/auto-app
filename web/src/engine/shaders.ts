// Camera coordinates are CSS pixels, world and screen Y point down.
export const header = `#version 300 es
precision highp float;
precision highp int;
uniform vec2 size;
uniform vec2 camera;
uniform float zoom, dpr, clock;
uniform bool glow;
vec2 screen(vec2 p){return (p-camera)*zoom+.5*size;}
vec4 clip(vec2 p){return vec4((2.*p/size-1.)*vec2(1.,-1.),0.,1.);}
`;
export const vertexHeader =
  header +
  `
vec2 corner(){return vec2(gl_VertexID&1,(gl_VertexID>>1)&1);}
`;

export const fullscreen = `
out vec2 uv;
void main(){uv=corner()*2.; gl_Position=vec4(uv*2.-1.,0.,1.);}`;

export const grid = `
layout(std140) uniform Fields {vec4 fields[16];};
uniform int count;
out vec4 color;
float gridLine(vec2 p,float stepSize) {
  vec2 d=abs(fract(p/stepSize+.5)-.5)*stepSize/fwidth(p);
  float hair=1.-smoothstep(.1,1.1,min(d.x,d.y));
  float dotMask=1.-smoothstep(.3,1.4*dpr,length(d));
  float crossMask=hair*(1.-smoothstep(2.*dpr,4.*dpr,max(d.x,d.y)));
  return hair*.68+crossMask*.72+dotMask*.85;
}
void main() {
  vec2 delta=vec2(gl_FragCoord.x/dpr,size.y-gl_FragCoord.y/dpr)-.5*size;
  vec2 p=delta/zoom+camera;
  vec2 q=delta/size+.5;
  vec2 g=(fract(p/21.+.5)-.5)*21.*zoom;
  float dots=(1.-smoothstep(.25,1.05,length(g)))*smoothstep(.45,.95,zoom);
  vec3 base=vec3(246.,245.,242.);
  vec2 blue=q-vec2(.16,1.02);
  vec2 warm=q-vec2(.90,1.04);
  base+=vec3(-16.,-9.,-2.)*exp(-dot(blue,blue)*3.2);
  base+=vec3(3.,-7.,-11.)*exp(-dot(warm,warm)*10.);
  color=vec4((base-vec3(32.,30.,28.)*dots)/255.,1.);
}`;

export const edgeVertex = `
layout(location=0) in vec4 a;
layout(location=1) in vec4 b;
layout(location=2) in uint bits;
layout(location=3) in vec2 pulse;
layout(location=4) in vec3 tint;
out vec2 ribbon;
flat out vec3 accent;
flat out uint flags;
flat out vec3 params;
void main(){
  float t=float(gl_VertexID/2)/48., s=1.-t;
  vec2 p=a.xy*s*s*s+3.*s*t*(s*a.zw+t*b.xy)+b.zw*t*t*t;
  vec2 tangent=s*s*(a.zw-a.xy)+2.*s*t*(b.xy-a.zw)+t*t*(b.zw-b.xy);
  vec2 n=normalize(vec2(-tangent.y,tangent.x)+vec2(.000001));
  float y=(gl_VertexID%2==0?-1.:1.)*4.;
  gl_Position=clip(screen(p)+n*y);
  ribbon=vec2(t,y); accent=tint; flags=bits;
  params=vec3(pulse,zoom*(distance(a.xy,a.zw)+distance(a.zw,b.xy)+distance(b.xy,b.zw))*.75);
}`;
export const edgeFragment = `
in vec2 ribbon;
flat in vec3 accent;
flat in uint flags;
flat in vec3 params;
out vec4 color;
void main(){
  float d=abs(ribbon.y), t=ribbon.x;
  float aa=max(.35,.65*fwidth(ribbon.y));
  float dist=params.x-t;
  float comet=params.x<0.?0.:exp(-abs(dist)*(dist<0.?110.:14.))*params.y;
  bool live=(flags&4u)!=0u;
  float shimmer=live?.45+.35*sin(21.*t-clock*6.):0.;
  float lit=max(shimmer,comet);
  bool chosen=(flags&2u)!=0u;
  float width=(chosen?1.0:.65)+lit*1.1;
  float alpha=1.-smoothstep(width-aa,width+aa,d);
  if((flags&1u)!=0u) alpha*=mix(.12,1.,step(.4,fract(t*params.z/10.)));
  if((flags&8u)!=0u) alpha*=.35;
  vec3 base=chosen?accent:vec3(.44,.50,.55);
  vec3 bright=accent*lit+vec3(.65)*pow(min(comet,1.),4.);
  if((flags&16u)!=0u){
    alpha*=clamp(lit*8.,0.,1.);
  }
  color=vec4(glow?bright*2.+(chosen?accent*.38:vec3(0)):mix(base,accent,min(1.,lit)),alpha);
}`;

export const nodeVertex = `
layout(location=0) in vec4 rect;
layout(location=1) in uint bits;
layout(location=2) in vec2 timing;
layout(location=3) in uvec2 portsPeer;
layout(location=5) in vec2 hover;
flat out uint flags;
flat out uvec2 info;
flat out vec4 anim;
flat out vec2 halfSize;
out vec2 p;
void main(){
  halfSize=rect.zw*.5*zoom;
  p=(corner()*2.-1.)*(halfSize+max(14.,10.*zoom));
  gl_Position=clip(screen(rect.xy)+halfSize+p);
  anim=vec4(timing,hover); info=portsPeer; flags=bits;
}`;

export const nodeFragment = `
flat in uint flags;
flat in uvec2 info;
uniform bool canRun;
flat in vec4 anim;
flat in vec2 halfSize;
in vec2 p;
out vec4 color;
void main(){
  uint state=flags&15u, app=(flags>>4)&15u;
  bool selected=(flags&256u)!=0u, hovered=(flags&512u)!=0u;
  float lod=smoothstep(.23,.35,zoom);
  vec2 q=p/zoom+vec2(111.,54.);
  vec3 graphite=vec3(.12,.15,.18), focus=vec3(.12,.34,.62);
  vec3 ink=state==6u?vec3(.65,.23,.10):state==3u?vec3(.57,.32,.05):state==5u?vec3(.07,.44,.35):state==4u?focus:vec3(.45,.49,.53);
  float beacon=length(q-vec2(22.,85.))-3.;
  float mask=1.-smoothstep(-.75,.75,beacon*zoom);
  if(lod<1.){
    vec2 s=abs(p)-halfSize+3.;
    mask=max(mask,(1.-lod)*(1.-smoothstep(2.5,3.5,length(max(s,0.)))));
  }
  float hot=p.x<0.?anim.z:anim.w;
  if((p.x>0.||(info.x&65535u)!=0u)&&lod>0.){
    float r=length(vec2(abs(p.x)-halfSize.x,p.y))-clamp((4.+1.5*abs(hot))*zoom,3.,8.);
    float socket=(1.-smoothstep(-.65,.65,r))*lod;
    vec3 tint=hot<0.?vec3(.74,.21,.12):hot>0.||selected?focus:vec3(.37,.42,.47);
    ink=mix(ink,mix(vec3(.998),tint,smoothstep(-2.,-.9,r)),socket); mask=max(mask,socket);
  }
  if((hovered||selected||info.y!=0u)&&lod>0.){
    vec2 s=abs(p)-halfSize+16.*zoom;
    float d=length(max(s,0.))+min(0.,max(s.x,s.y))-16.*zoom;
    float line=1.-smoothstep(0.,1.3,abs(d+1.));
    if(mask<.1) {ink=selected?focus:graphite;mask=max(mask,line*lod*(selected?.55:.19));}
    vec2 run=q-vec2(199.,22.);
    float tri=max(-run.x-3.,abs(run.y)-2.8+.6*run.x);
    if(canRun&&length(run)<12.){mask=1.-smoothstep(-.7,.7,tri*zoom);ink=graphite;}
  }
  color=vec4(ink,mask);
}`;
export const labelVertex = `
layout(location=0) in vec4 rect;
layout(location=1) in vec4 region;
out vec2 uv;
void main(){
  uv=region.xy+corner()*region.zw;
  gl_Position=clip(floor(rect.xy*dpr+.5)/dpr+corner()*rect.zw);
}`;
export const labelFragment = `
uniform sampler2D atlas;
in vec2 uv;
out vec4 color;
void main(){color=texture(atlas,uv);}`;

export const overlayVertex = `
layout(location=0) in vec4 rect;
layout(location=1) in vec4 tint;
layout(location=2) in float kind;
out vec2 p;
flat out vec2 halfSize;
flat out vec4 ink;
flat out float mode;
void main(){
  halfSize=rect.zw*.5;
  p=(2.*corner()-1.)*halfSize;
  gl_Position=clip(rect.xy+p+halfSize);
  ink=tint;mode=kind;
}`;
export const overlayFragment = `
in vec2 p;
flat in vec2 halfSize;
flat in vec4 ink;
flat in float mode;
out vec4 color;
void main(){
  vec2 q=abs(p);
  color=ink;
  if(mode==1.){
    float d=min(q.x,q.y),r=length(p);
    color.a*=1.-smoothstep(.2,.9,d);
    color.a*=smoothstep(1.,2.,r)+1.-smoothstep(.3,.95,r);
  } else if(mode==2.) {
    color.a*=min(halfSize.x-q.x,halfSize.y-q.y)<1.?1.:.12;
  }
}`;

export const blur = `
uniform sampler2D src;
uniform bool up;
in vec2 uv;
out vec4 color;
void main(){
  vec2 d=.75/vec2(textureSize(src,0));
  vec3 corners=texture(src,uv+d).rgb+texture(src,uv-d).rgb+
    texture(src,uv+vec2(d.x,-d.y)).rgb+texture(src,uv+vec2(-d.x,d.y)).rgb;
  vec3 axes=up?texture(src,uv+vec2(2.*d.x,0)).rgb+texture(src,uv-vec2(2.*d.x,0)).rgb+
    texture(src,uv+vec2(0,2.*d.y)).rgb+texture(src,uv-vec2(0,2.*d.y)).rgb:4.*texture(src,uv).rgb;
  color=vec4(up?(corners*2.+axes)/12.:(corners+axes)/8.,1.);
}`;
export const composite = `
uniform sampler2D scene,bloom;
uniform float strength;
in vec2 uv;
out vec4 color;
void main(){
  vec3 c=texture(scene,uv).rgb+strength*texture(bloom,uv).rgb;
  float noise=fract(52.982*fract(dot(gl_FragCoord.xy,vec2(.06711,.005838))));
  vec3 over=max(c-.85,vec3(0.));
  color=vec4(c+(noise-.5)/255.,1.);
}`;
