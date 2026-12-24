// The scene, and how it is drawn. One white band stands on paper; it grows as machines join, and
// every machine is a lamp. Light adds up, so each lamp is drawn on its own (one number per pixel)
// and coloured only when shown: r, g and b hold the lamps, a holds the sky.

/* ---- the band: arcs of a circle, end to end. [heading in degrees, radius of the arc that leaves it].
   Chosen so that it never touches itself and ends each round as deep as it began ---- */
const JOINTS = [[112, 1.1], [-100, 2.3], [122, 0.8], [-112, 1.5], [96, 2.7], [-118, 1], [106, 1.75], [-108.178, 2.1], [112, 1.05], [-104, 1.6]];
const RAD = Math.PI / 180, H = 1.9, THICK = 0.05, LEAN = 0.1, N = JOINTS.length;
const ARCS = [];
let dx = 0;
{
  let x = 0, z = 0;
  JOINTS.forEach(([h, r], i) => {
    const a = h * RAD, b = JOINTS[(i + 1) % N][0] * RAD, s = Math.sign(b - a), cx = x - Math.sin(a) * r * s, cz = z + Math.cos(a) * r * s;
    ARCS.push({ cx, cz, r, s, a, b });
    x = cx + Math.sin(b) * r * s; z = cz - Math.cos(b) * r * s;
  });
  dx = x;
}
const ROWS = [[-(ARCS[4].cx), 0], [-(ARCS[4].cx) + 5.2, -10.2]]; // the second row is the same band, come back around in front

/* ---- the camera: one picture plane, shared by every screen. A screen is a rectangle on it ---- */
const sub = (a, b) => a.map((v, i) => v - b[i]), unit = (a) => { const l = Math.hypot(...a); return a.map((v) => v / l); };
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const EL = 34 * RAD, DIST = 30, LOOK = [0, 0.5, 0], CAM = [0, LOOK[1] + DIST * Math.sin(EL), -DIST * Math.cos(EL)];
const F = unit(sub(LOOK, CAM)), R = unit(cross([0, 1, 0], F)), U = cross(F, R);
const aim = ([az, el]) => [Math.cos(el * RAD) * Math.sin(az * RAD), Math.sin(el * RAD), Math.cos(el * RAD) * Math.cos(az * RAD)];
const SPREAD = 0.042;

// The pieces of the band a rectangle can see, or be shaded by. ext: for each row, where it starts
// and ends, counted in arcs.
const near = ([u0, v0, du, dv], ext) => {
  let x0 = 1e9, x1 = -1e9, z0 = 1e9, z1 = -1e9;
  for (const u of [u0, u0 + du]) for (const v of [v0, v0 + dv]) for (const y of [0, H]) {
    const d = F.map((f, i) => f + u * R[i] + v * U[i]), t = d[1] < -0.02 ? (y - CAM[1]) / d[1] : 200;
    x0 = Math.min(x0, CAM[0] + d[0] * t); x1 = Math.max(x1, CAM[0] + d[0] * t);
    z0 = Math.min(z0, CAM[2] + d[2] * t); z1 = Math.max(z1, CAM[2] + d[2] * t);
  }
  const m = 6, A = [], B = [], P = [], in_ = (x, z, r) => x + r > x0 - m && x - r < x1 + m && z + r > z0 - 1.5 && z - r < z1 + m;
  ext.forEach(([from, to], row) => {
    if (to - from < 0.02) return;
    for (let i = Math.max(-60, Math.floor(from)); i < Math.min(60, to); i++) {
      const k = Math.floor(i / N), q = ARCS[i - k * N], x = q.cx + k * dx + ROWS[row][0], z = q.cz + ROWS[row][1];
      const at = (f) => q.a + (q.b - q.a) * f, a = at(Math.max(0, from - i)), b = at(Math.min(1, to - i)), mid = (a + b) / 2;
      const post = (t) => { if (P.length < 24) P.push(x + Math.sin(t) * q.r * q.s, z - Math.cos(t) * q.r * q.s, -Math.sin(t), Math.cos(t)); };
      if (!in_(x, z, q.r)) continue;
      if (from >= i) post(a);
      if (to <= i + 1) post(b);
      if (A.length < 160) { A.push(x, z, q.r, q.s); B.push(Math.sin(mid) * q.s, -Math.cos(mid) * q.s, Math.cos(Math.abs(b - a) / 2), 0); }
    }
  });
  return { A, B, P };
};

// Would these two windows show the same thing?
export const alike = (a, b) => a.w === b.w && a.h === b.h && a.view.every((v, i) => v === b.view[i]) && JSON.stringify((a.near ??= near(a.view, a.ext))) === JSON.stringify((b.near ??= near(b.view, b.ext)));

/* ---- a window: the pixels of one screen, dealt into 8 x 8 interleaved sheets so that work is never a visible block ---- */
const SHEET = 8, CELL = 6000, SLOTS = 24; // SLOTS: cells drawn side by side before they are folded into the picture
const BAYER = Array.from({ length: 64 }, (_, i) => {
  let x = 0, y = 0;
  for (let b = 0; b < 3; b++) { const q = (i >> (2 * b)) & 3; x |= ((q & 1) ^ (q >> 1)) << (2 - b); y |= (q & 1) << (2 - b); }
  return [x, y];
});
export const plan = (win) => {
  const bw = Math.ceil(win.w / SHEET), bh = Math.ceil(win.h / SHEET), rows = Math.max(1, Math.min(bh, 64, Math.floor(CELL / bw))), bands = Math.ceil(bh / rows);
  return { bw, bh, rows, bands, cells: bands * 64 };
};
export const cellAt = (p, i) => { const [px, py] = BAYER[i % 64], y = Math.floor(i / 64) * p.rows; return { px, py, y, rows: Math.min(p.rows, p.bh - y) }; };

/* ---- the tracer ---- */
const HEAD = `#version 300 es
precision highp float;precision highp int;
`;
// A number below nought means that nothing has been drawn there yet: the first light replaces it.
const FIRST = `vec4 first(vec4 was,vec4 w){return mix(w,vec4(1),vec4(lessThan(was,vec4(0)))*step(1e-6,w));}`;
const HIT = `
uniform vec4 A[40];uniform vec4 B[40];uniform vec4 E[6];uniform int nA,nE;
uniform vec3 camO,camR,camU,camF;uniform vec4 view;uniform vec2 size;
const float H=${H.toFixed(3)},T=${THICK.toFixed(3)},L=${LEAN.toFixed(3)};
struct Hit{float t;vec3 n;int m;};
Hit hit(vec3 ro,vec3 rd,bool any){
  Hit h;h.t=1e4;h.m=0;h.n=vec3(0,1,0);
  if(rd.y<-1e-6){float t=-ro.y/rd.y;if(t>1e-4){h.t=t;h.m=1;if(any)return h;}}
  float ta=-ro.y/rd.y,tb=(H-ro.y)/rd.y,s0=max(min(ta,tb),1e-4),s1=min(max(ta,tb),h.t);
  if(abs(rd.y)<1e-6){s0=1e-4;s1=h.t;}
  if(s0>s1+1e-4)return h;
  float dd=dot(rd.xz,rd.xz),top=(H-ro.y)/rd.y;
  for(int i=0;i<nA;i++){
    vec4 a=A[i],b=B[i];vec2 q=ro.xz-a.xy;float big=a.z+T+L*H,qd=dot(q,rd.xz),qq=dot(q,q);
    if(qd*qd-dd*(qq-big*big)<0.)continue;
    float k=-a.w*L,m=k*rd.y,aa=dd-m*m;
    for(int e=0;e<2;e++){
      float Q=a.z+(e==0?.5:-.5)*T+k*ro.y,bb=qd-Q*m,D=bb*bb-aa*(qq-Q*Q);
      if(D<0.)continue;D=sqrt(D);
      for(int j=0;j<2;j++){
        float t=(-bb+(j==0?-D:D))/aa;if(t<1e-4||t>=h.t)continue;
        float y=ro.y+t*rd.y;if(y<0.||y>H)continue;
        vec2 p=q+t*rd.xz;float rho=length(p);if(dot(p,b.xy)<b.z*rho)continue;
        h.t=t;h.m=2;if(any)return h;
        vec3 nn=normalize(vec3(p.x/rho,a.w*L,p.y/rho));h.n=dot(nn,rd)>0.?-nn:nn;
        h.n=normalize(h.n+vec3(0,smoothstep(H-.02,H,y)*.9,0));
      }
    }
    if(top>1e-4&&top<h.t){vec2 p=q+top*rd.xz;float rho=length(p);if(abs(rho-(a.z+k*H))<.5*T&&dot(p,b.xy)>=b.z*rho){h.t=top;h.m=2;h.n=vec3(0,1,0);if(any)return h;}}
  }
  for(int i=0;i<nE;i++){ // the two ends, rounded
    vec4 e=E[i];vec2 q=ro.xz-e.xy-e.zw*L*ro.y,d=rd.xz-e.zw*L*rd.y;float a=dot(d,d),b=dot(q,d),D=b*b-a*(dot(q,q)-T*T*.25);
    if(D<0.)continue;float t=(-b-sqrt(D))/a,y=ro.y+t*rd.y;
    if(t>1e-4&&t<h.t&&y>=0.&&y<=H){vec2 p=(q+t*d)*2./T;h.t=t;h.m=2;h.n=normalize(vec3(p.x,0,p.y));if(any)return h;}
  }
  return h;
}`;
const TRACE = HEAD + HIT + FIRST + `
uniform vec3 lampD;uniform ivec4 cell;uniform ivec2 sheet;uniform int i0,n,lamp,lift;uniform vec4 w;uniform highp sampler2D acc;out vec4 o;
uint seed,idx,dim;
uint pcg(uint v){uint s=v*747796405u+2891336453u;uint q=((s>>((s>>28u)+4u))^s)*277803737u;return(q>>22u)^q;}
const uint G[8]=uint[8](2654435769u,1779033703u,3144134277u,1013904242u,2773480762u,1359893119u,2600822924u,528734635u);
float rnd(){uint h=pcg(seed+dim*7919u);uint v=dim<8u?h+idx*G[dim]:pcg(h^(idx*2654435769u));dim++;return float(v>>8)*(1./16777216.);}
void basis(vec3 n,out vec3 a,out vec3 b){float s=n.z>=0.?1.:-1.,k=-1./(s+n.z),c=n.x*n.y*k;a=vec3(1.+s*n.x*n.x*k,s*c,-s*n.x);b=vec3(c,s+n.y*n.y*k,-n.y);}
vec2 path(vec2 uv){
  vec3 rd=normalize(camF+uv.x*camR+uv.y*camU),ro=camO,a,c;float thr=1.;vec2 sum=vec2(0);
  for(int b=0;b<5;b++){
    Hit h=hit(ro,rd,false);
    if(h.m==0){sum.y+=thr*(.75+.5*max(rd.y,0.))*1.1538;break;}
    vec3 p=ro+rd*h.t+h.n*1e-3;thr*=h.m==1?.8:.86;
    basis(lampD,a,c);float r=sqrt(rnd())*${SPREAD},f=6.2831853*rnd();
    vec3 l=normalize(lampD+r*(cos(f)*a+sin(f)*c));float cs=dot(l,h.n);
    if(cs>0.&&hit(p,l,true).m==0){float e=cs/lampD.y*1.25;sum.x+=thr*(b==0?e:min(e,1.4));} // a bounced ray may not carry a spark
    basis(h.n,a,c);r=rnd();f=6.2831853*rnd();float sr=sqrt(r);
    rd=normalize(sr*cos(f)*a+sr*sin(f)*c+sqrt(1.-r)*h.n);ro=p;
  }
  return sum;
}
void main(){
  ivec2 q=ivec2(gl_FragCoord.xy)+ivec2(0,cell.z-lift),P=q*${SHEET}+cell.xy;
  seed=pcg(uint(P.x)+pcg(uint(P.y)+pcg(uint(lamp))));vec2 s=vec2(0);
  for(int i=0;i<n;i++){idx=uint(i0+i);dim=0u;vec2 j=vec2(rnd(),rnd());s+=path(view.xy+(vec2(P)+j)/size*view.zw);}
  s/=float(n);vec4 was=texelFetch(acc,cell.xy*sheet+q,0);o=mix(was,vec4(s.x,s.x,s.x,s.y),first(was,w));
}`;
const QUAD = `#version 300 es
void main(){vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2);gl_Position=vec4(p*2.-1.,0,1);}`;
const MERGE = HEAD + FIRST + `uniform highp sampler2D acc,add;uniform ivec4 cell;uniform ivec2 sheet;uniform vec4 w;out vec4 o;
void main(){ivec2 g=ivec2(gl_FragCoord.xy),q=g+ivec2(0,cell.z);vec4 was=texelFetch(acc,cell.xy*sheet+q,0);vec2 v=texelFetch(add,g,0).xy;o=mix(was,vec4(v.x,v.x,v.x,v.y),first(was,w));}`;
// Move a picture to another window: what was drawn is kept where the two overlap.
const MOVE = HEAD + `uniform highp sampler2D acc;uniform ivec2 sheet,was;uniform vec2 size,old;uniform vec4 view,from;out vec4 o;
void main(){ivec2 g=ivec2(gl_FragCoord.xy),ph=g/sheet;vec2 P=vec2((g-ph*sheet)*${SHEET}+ph)+.5;
vec2 q=(view.xy+P/size*view.zw-from.xy)/from.zw*old;
if(any(lessThan(q,vec2(0)))||any(greaterThanEqual(q,old))){o=vec4(-1);return;}
ivec2 i=ivec2(q);o=texelFetch(acc,(i%${SHEET})*was+i/${SHEET},0);}`;
// What each pixel looks at: its direction and distance. The filter below never mixes two surfaces.
const FORM = HEAD + HIT + `out vec4 o;
void main(){vec2 uv=view.xy+gl_FragCoord.xy/size*view.zw;Hit h=hit(camO,normalize(camF+uv.x*camR+uv.y*camU),false);o=vec4(h.n,h.t);}`;
// Smooths what is still uncertain, and only by as much as it is uncertain: less with every path.
const CALM = HEAD + `uniform highp sampler2D acc,form;uniform ivec2 sheet;uniform vec2 size;uniform int step_;uniform vec4 soft,view;uniform vec3 camR,camU,camF;out vec4 o;
vec4 at(ivec2 p){return step_==1?texelFetch(acc,(p%${SHEET})*sheet+p/${SHEET},0):texelFetch(acc,p,0);}
vec3 far(ivec2 p,float t){vec2 uv=view.xy+(vec2(p)+.5)/size*view.zw;return normalize(camF+uv.x*camR+uv.y*camU)*t;}
void main(){ivec2 p=ivec2(gl_FragCoord.xy),top=ivec2(size)-1;vec4 c=at(p),f=texelFetch(form,p,0);
if(step_==1){vec4 lo=vec4(1e9),hi=vec4(-1);for(int i=0;i<9;i++){ivec2 q=clamp(p+ivec2(i%3,i/3)-1,ivec2(0),top);if(i==4||dot(texelFetch(form,q,0).xyz,f.xyz)<.8)continue;vec4 v=at(q);lo=min(lo,mix(v,vec4(1e9),vec4(lessThan(v,vec4(0)))));hi=max(hi,v);}
c=mix(c,clamp(c,min(lo,hi),hi),step(vec4(0),c)*step(vec4(0),hi));} // one pixel brighter than all its neighbours is a stray
vec4 all=.25*step(vec4(0),c),sum=c*all;vec4 none=vec4(lessThan(c,vec4(0)));vec3 x=far(p,f.w);
for(int j=-1;j<=1;j++)for(int i=-1;i<=1;i++){if(i==0&&j==0)continue;ivec2 q=p+ivec2(i,j)*step_;if(any(lessThan(q,ivec2(0)))||any(greaterThan(q,top)))continue;
vec4 g=texelFetch(form,q,0),v=at(q);float k=(i==0||j==0?.125:.0625)*pow(max(dot(f.xyz,g.xyz),0.),24.)*exp(-abs(dot(f.xyz,far(q,g.w)-x))*60.);
vec4 w=k*step(vec4(0),v)*mix(exp(-abs(v-c)/soft),vec4(1),none);sum+=w*v;all+=w;}
o=mix(vec4(-1),sum/max(all,1e-9),step(vec4(1e-9),all));}`;
const SHOW = HEAD + `uniform highp sampler2D acc;uniform vec2 out_;uniform vec4 view,from;uniform mat4 M;uniform vec3 paper;out vec4 o;
void main(){vec2 q=(view.xy+gl_FragCoord.xy/out_*view.zw-from.xy)/from.zw;vec4 v=any(lessThan(q,vec2(0)))||any(greaterThan(q,vec2(1)))?vec4(1):texture(acc,q);vec4 none=vec4(lessThan(v,vec4(0))),yes=1.-none;v=mix(v,vec4((1.+dot(v,yes))/(1.+dot(yes,vec4(1)))),none);
vec3 c=(M*v).rgb;c=min((1.-exp(-1.7*c))/.9219,1.)*paper;
c=mix(12.92*c,1.055*pow(max(c,1e-5),vec3(1./2.4))-.055,step(.0031308,c));
o=vec4(c+(fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715))))-.5)/255.,1);}`;

const PAPER = [0.98, 0.952, 0.902];
const half = (() => { // the 16-bit floats that travel
  const f = new Float32Array(1), u = new Uint32Array(f.buffer);
  return (v) => { f[0] = Math.min(v, 60000); const x = u[0], e = ((x >> 23) & 255) - 112; return e <= 0 ? 0 : (e << 10) | ((x >> 13) & 1023); };
})();

class Easel {
  constructor(gl, canvas) {
    this.gl = gl; this.canvas = canvas;
    const make = (f) => {
      const p = gl.createProgram();
      for (const [t, s] of [[gl.VERTEX_SHADER, QUAD], [gl.FRAGMENT_SHADER, f]]) { const h = gl.createShader(t); gl.shaderSource(h, s); gl.compileShader(h); gl.attachShader(p, h); }
      gl.linkProgram(p);
      return p;
    };
    const set = [TRACE, MERGE, MOVE, FORM, CALM, SHOW].map(make); // all sent off before any is waited for
    [this.trace, this.merge, this.move, this.form, this.calm, this.view] = set.map((p) => {
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(p) || "shader");
      const u = {};
      for (let i = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i--; ) { const n = gl.getActiveUniform(p, i).name.replace("[0]", ""); u[n] = gl.getUniformLocation(p, n); }
      gl.useProgram(p);
      if (u.camO) gl.uniform3fv(u.camO, CAM);
      if (u.camF) { gl.uniform3fv(u.camR, R); gl.uniform3fv(u.camU, U); gl.uniform3fv(u.camF, F); }
      return { p, u };
    });
    gl.disable(gl.BLEND);
    this.scratch = this.tex(1024, 64 * SLOTS); this.blank = this.tex(1, 1);
    this.input = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.input); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RG16F, 1024, 64); this.sample(gl.NEAREST);
  }
  sample(how) { const { gl } = this; for (const k of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, k, how); for (const k of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, k, gl.CLAMP_TO_EDGE); }
  tex(w, h, kind = "RGBA32F") {
    const { gl } = this, t = gl.createTexture(), f = gl.createFramebuffer();
    gl.bindTexture(gl.TEXTURE_2D, t); gl.texStorage2D(gl.TEXTURE_2D, 1, gl[kind], w, h); this.sample(kind === "RGBA16F" ? gl.LINEAR : gl.NEAREST);
    gl.bindFramebuffer(gl.FRAMEBUFFER, f); gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
    gl.clearColor(-1, -1, -1, -1); gl.clear(gl.COLOR_BUFFER_BIT);
    return { t, f, w, h };
  }
  free(...all) { for (const x of all) if (x) { this.gl.deleteTexture(x.t); this.gl.deleteFramebuffer(x.f); } }
  scene(u, win) { // the uniforms that say what stands where
    const { gl } = this, s = (win.near ??= near(win.view, win.ext));
    if (s.A.length) { gl.uniform4fv(u.A, s.A); gl.uniform4fv(u.B, s.B); }
    if (s.P.length) gl.uniform4fv(u.E, s.P);
    gl.uniform1i(u.nA, s.A.length / 4); gl.uniform1i(u.nE, s.P.length / 4);
    gl.uniform4fv(u.view, win.view); gl.uniform2f(u.size, win.w, win.h);
  }
  draw(to, w, h, y = 0) { const { gl } = this; gl.bindFramebuffer(gl.FRAMEBUFFER, to); gl.viewport(0, y, w, h); gl.drawArrays(gl.TRIANGLES, 0, 3); }
  bind(n, t) { const { gl } = this; gl.activeTexture(gl.TEXTURE0 + n); gl.bindTexture(gl.TEXTURE_2D, t); }

  open(win, keep) { // start a window, keeping what is already known of it
    const { gl } = this, p = plan(win), old = this.own, same = old && old.win.w === win.w && old.win.h === win.h;
    let { acc, spare, form, a, b } = same ? old : {};
    if (!same) { acc = this.tex(p.bw * SHEET, p.bh * SHEET); form = this.tex(win.w, win.h); a = this.tex(win.w, win.h, "RGBA16F"); b = this.tex(win.w, win.h, "RGBA16F"); }
    const still = same && old.win.view.every((v, i) => v === win.view[i]);
    if (!keep && same) { gl.bindFramebuffer(gl.FRAMEBUFFER, acc.f); gl.clearColor(-1, -1, -1, -1); gl.clear(gl.COLOR_BUFFER_BIT); }
    else if (old && keep && !still) {
      const to = same ? (spare ?? this.tex(acc.w, acc.h)) : acc, u = this.move.u;
      gl.useProgram(this.move.p); this.bind(0, old.acc.t);
      gl.uniform2i(u.sheet, p.bw, p.bh); gl.uniform2i(u.was, old.p.bw, old.p.bh); gl.uniform2f(u.size, win.w, win.h); gl.uniform2f(u.old, old.win.w, old.win.h);
      gl.uniform4fv(u.view, win.view); gl.uniform4fv(u.from, old.win.view); this.draw(to.f, to.w, to.h);
      if (same) { spare = acc; acc = to; }
    }
    if (old && !same) this.free(old.acc, old.spare, old.form, old.a, old.b);
    gl.useProgram(this.form.p); this.scene(this.form.u, win); this.draw(form.f, win.w, win.h);
    this.own = { win, p, acc, spare, form, a, b };
    this.stale = true;
  }
  // jobs: { win, lamp, sun, c (the cell), i0, n, w (how much it weighs, or null to be handed back) }
  async run(jobs) {
    const { gl } = this, u = this.trace.u, outs = [];
    gl.useProgram(this.trace.p);
    let last, light, held = [];
    const fold = () => {
      for (const [j, y] of held) {
        if (j.w) { this.keep(j.c, y); continue; }
        const b = gl.createBuffer(), bw = j.win.p.bw, len = bw * j.c.rows * 4;
        gl.bindFramebuffer(gl.FRAMEBUFFER, this.scratch.f); gl.bindBuffer(gl.PIXEL_PACK_BUFFER, b); gl.bufferData(gl.PIXEL_PACK_BUFFER, len * 4, gl.STREAM_READ);
        gl.readPixels(0, y, bw, j.c.rows, gl.RGBA, gl.FLOAT, 0); gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
        outs.push({ j, b, len });
      }
      held = [];
    };
    const same = (a, b) => a.w && b.w && a.c.px === b.c.px && a.c.py === b.c.py && a.c.y === b.c.y;
    for (const j of jobs) {
      const p = (j.win.p ??= plan(j.win)), c = j.c;
      if (j.win !== last) { last = j.win; this.scene(u, last); gl.uniform2i(u.sheet, p.bw, p.bh); }
      if (j.sun !== light || j.lamp !== held.lamp) { light = j.sun; gl.uniform1i(u.lamp, j.lamp); gl.uniform3fv(u.lampD, aim(light)); }
      if (held.length === SLOTS || held.some(([h]) => same(h, j))) fold();
      held.lamp = j.lamp;
      const y = held.length * 64;
      this.bind(0, j.w ? this.own.acc.t : this.blank.t);
      gl.uniform1i(u.lift, y); gl.uniform4i(u.cell, c.px, c.py, c.y, c.rows); gl.uniform1i(u.i0, j.i0); gl.uniform1i(u.n, j.n); gl.uniform4fv(u.w, j.w ?? [1, 1, 1, 1]);
      this.draw(this.scratch.f, p.bw, c.rows, y);
      held.push([j, y]);
    }
    fold();
    this.stale = true;
    await this.done();
    for (const { j, b, len } of outs) {
      const f = new Float32Array(len), d = new Uint16Array(len / 2);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, b); gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, f); gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null); gl.deleteBuffer(b);
      for (let i = 0; i < len / 4; i++) { d[2 * i] = half(f[4 * i]); d[2 * i + 1] = half(f[4 * i + 3]); }
      j.data = d;
    }
  }
  async done() {
    const { gl } = this, s = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
    gl.flush();
    while (gl.clientWaitSync(s, 0, 0) === gl.TIMEOUT_EXPIRED) await new Promise((ok) => setTimeout(ok, 1));
    gl.deleteSync(s);
  }
  keep(c, from = 0) { // scratch -> the picture
    const { gl, own } = this, { bw, bh } = own.p, x = c.px * bw, y = c.py * bh + c.y;
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, this.scratch.f); gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, own.acc.f);
    gl.blitFramebuffer(0, from, bw, from + c.rows, x, y, x + bw, y + c.rows, gl.COLOR_BUFFER_BIT, gl.NEAREST);
  }
  add(c, w, data) { // light from another machine
    const { gl, own } = this, u = this.merge.u;
    gl.useProgram(this.merge.p);
    this.bind(1, this.input); gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, own.p.bw, c.rows, gl.RG, gl.HALF_FLOAT, data); this.bind(0, own.acc.t);
    gl.uniform1i(u.add, 1); gl.uniform4i(u.cell, c.px, c.py, c.y, c.rows); gl.uniform2i(u.sheet, own.p.bw, own.p.bh); gl.uniform4fv(u.w, w);
    this.draw(this.scratch.f, own.p.bw, c.rows); this.keep(c); this.stale = true;
  }
  settle(paths) { // paths: how many each number has had so far, on average
    const { gl, own } = this, u = this.calm.u, { win, p } = own;
    gl.useProgram(this.calm.p); this.bind(1, own.form.t); gl.uniform1i(u.form, 1);
    gl.uniform2i(u.sheet, p.bw, p.bh); gl.uniform2f(u.size, win.w, win.h); gl.uniform4fv(u.view, win.view);
    const soft = paths.map((n) => 0.02 + 0.95 / Math.sqrt(Math.max(0.6, n)));
    let src = own.acc;
    for (const [i, s] of [1, 2, 4, 8, 16].entries()) {
      if (s === 16 && Math.min(...paths) > 24) break;
      const to = i % 2 ? own.b : own.a;
      this.bind(0, src.t); gl.uniform1i(u.step_, s); gl.uniform4fv(u.soft, soft.map((v) => v / (1 + i * 0.5))); this.draw(to.f, win.w, win.h);
      src = to;
    }
    this.clean = src; this.stale = false;
  }
  show(M, view, paths, fresh) {
    const { gl, own, canvas } = this, u = this.view.u;
    if (this.stale && fresh || !this.clean) this.settle(paths);
    gl.useProgram(this.view.p); this.bind(0, this.clean.t);
    gl.uniform4fv(u.view, view); gl.uniform4fv(u.from, own.win.view); gl.uniform2f(u.out_, canvas.width, canvas.height);
    gl.uniformMatrix4fv(u.M, false, M); gl.uniform3fv(u.paper, PAPER); this.draw(null, canvas.width, canvas.height);
  }
  get lost() { return this.gl.isContextLost(); }
}

export const open = (canvas) => {
  const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false, powerPreference: "high-performance", preserveDrawingBuffer: true });
  if (!gl?.getExtension("EXT_color_buffer_float")) return null;
  try { return new Easel(gl, canvas); } catch { return null; }
};
