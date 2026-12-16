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
  float l=log(zoom)/log(4.);
  float s=32./pow(4.,floor(l));
  float t=smoothstep(0.,1.,fract(l));
  float minor=mix(gridLine(p,s),gridLine(p,s*.25),t);
  float major=mix(gridLine(p,s*4.),gridLine(p,s),t);
  vec3 c=vec3(5,6,8)+minor*vec3(13,15,20)+major*vec3(10,12,16);
  for(int i=0;i<count;++i){
    vec2 d=(p-fields[i].xy)/190.;
    c+=mix(vec3(2,20,28),vec3(16,8,32),fields[i].z)*exp(-dot(d,d))*(.15+minor);
  }
  color=vec4(c*(1.-.4*dot(delta/size,delta/size))/255.,1.);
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
  float width=(chosen?1.1:.85)+lit*1.1;
  float alpha=1.-smoothstep(width-aa,width+aa,d);
  if((flags&1u)!=0u) alpha*=mix(.12,1.,step(.4,fract(t*params.z/10.)));
  if((flags&8u)!=0u) alpha*=.35;
  vec3 base=chosen?accent:vec3(.26,.31,.39);
  vec3 bright=accent*lit+vec3(.65)*pow(min(comet,1.),4.);
  if((flags&16u)!=0u){
    alpha*=clamp(lit*8.,0.,1.);
  }
  color=vec4(glow?bright*2.+(chosen?accent*.38:vec3(0)):base+bright,alpha);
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

const palette = `
const vec3 cyan=vec3(110,231,255)/255.;
const vec3 violet=vec3(196,181,253)/255.;
const vec3 amber=vec3(251,191,36)/255.;
const vec3 red=vec3(251,113,133)/255.;
const vec3 green=vec3(52,211,153)/255.;
const vec3 peer[6]=vec3[6](cyan,green,amber,violet,red,vec3(.65,.75,1.));
`;
export const nodeFragment =
  palette +
  `
flat in uint flags;
flat in uvec2 info;
flat in vec4 anim;
flat in vec2 halfSize;
in vec2 p;
out vec4 color;
float sdf(vec2 point,vec2 halfExtent,float radius){
  vec2 q=abs(point)-halfExtent+radius;
  return length(max(q,0.))+min(max(q.x,q.y),0.)-radius;
}
void main(){
  uint state=flags&15u, app=(flags>>4)&15u;
  bool ai=app==2u||app==3u;
  bool selected=(flags&256u)!=0u, hovered=(flags&512u)!=0u;
  float lod=smoothstep(.23,.35,zoom);
  float d=sdf(p,halfSize,clamp(8.*zoom,1.,16.));
  float aa=max(.25,.55*fwidth(d));
  float mask=1.-smoothstep(-aa,aa,d);
  float border=1.-smoothstep(-aa,aa,abs(d+.55)-.55);
  vec3 signal=state==6u?red:state==3u?amber:state==5u?green:state==4u&&ai?violet:cyan;
  float intensity=state==4u?.5:state==3u||state==6u?.52:state==5u?max(0.,1.-anim.y/.6):0.;
  vec2 q=p+halfSize;
  // Walk the nearest side in clockwise order, starting at the top left.
  float arc=halfSize.y-abs(p.y)<halfSize.x-abs(p.x)?
    (p.y<0.?q.x:4.*halfSize.x+2.*halfSize.y-q.x):
    (p.x>0.?2.*halfSize.x+q.y:4.*(halfSize.x+halfSize.y)-q.y);
  arc/=4.*(halfSize.x+halfSize.y);
  if(state==4u) intensity+=anim.x>0.?step(arc,anim.x)*.55:exp(-fract(clock*.56-arc)*6.);
  if(state==3u) intensity+=.18*sin(clock*4.);
  vec3 rim=(selected?vec3(230,236,245):hovered?vec3(59,68,89):vec3(31,36,48))/255.;
  vec3 lit=signal*intensity;
  vec3 face=vec3(11,13,18)/255.+vec3(.019)*clamp(1.-q.y/(halfSize.y*2.),0.,1.);
  face+=vec3(.05)*(1.-smoothstep(0.,1.5,abs(q.y-1.)));
  face+=vec3(.07)*(1.-lod)+signal*intensity*.08;
  vec3 ink=mix(face,rim+lit,border);
  vec3 energy=(lit+(selected?vec3(.19):vec3(0)))*border;
  if(info.y!=0u) {
    float ring=1.-smoothstep(.35,.35+aa,abs(d-2.5));
    ink=mix(ink,peer[(info.y-1u)%6u],ring);mask=max(mask,ring);
  }
  // A recessed socket with a luminous inner pin, plus the inline run key.
  if(lod>0.){
    bool left=p.x<0.;
    float hot=left?anim.z:anim.w;
    float radius=clamp(5.*zoom,3.,8.)+abs(hot)*1.5;
    float port=length(vec2(abs(p.x)-halfSize.x,p.y))-radius;
    if(!left||(info.x&65535u)>0u){
      float socket=(1.-smoothstep(-aa,aa,port))*lod;
      vec3 tint=hot<0.?red:hot>0.?cyan:vec3(.48,.55,.66);
      vec3 pin=mix(vec3(.035,.045,.06),tint,smoothstep(-1.6,-.7,port));
      pin+=tint*(1.-smoothstep(-radius*.62,-radius*.24,port));
      ink=mix(ink,pin,socket);
      energy+=abs(hot)*socket*tint;
      mask=max(mask,socket);
    }
    vec2 run=(p-vec2(halfSize.x,-halfSize.y))/zoom+vec2(23,-22);
    float key=sdf(run,vec2(11.),4.)*zoom;
    float tri=max(-run.x-3.,abs(run.y)-2.8+.6*run.x)*zoom;
    ink+=lod*(vec3(.04)*(1.-smoothstep(-aa,aa,key))+vec3(hovered?.85:.52)*(1.-smoothstep(-aa,aa,tri)));
    float rule=abs(q.y-73.*zoom);
    if(abs(p.x)<halfSize.x-14.*zoom) ink+=vec3(.072)*lod*(1.-smoothstep(.1,.1+aa,rule));
  }
  vec2 beacon=(q-vec2(19.,90.)*zoom);
  float dotMask=1.-smoothstep(-aa,aa,length(beacon)-max(2.,3.*zoom));
  vec3 led=state==0u||state==7u?vec3(.37,.41,.48):signal;
  ink=mix(ink,led,dotMask);
  energy+=dotMask*led*intensity;
  if((flags&4096u)!=0u) ink*=.55;
  color=vec4(glow?energy:ink,mask);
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
  color=vec4(min(c,vec3(.85))+.15*over/(.15+over)+(noise-.5)/255.,1.);
}`;
