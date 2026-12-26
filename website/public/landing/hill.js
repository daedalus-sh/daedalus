// The place the birds live: three dotted ridges, a sun, a tree, and later two more houses. The land
// is drawn once for a size and kept; what moves is drawn over it.
import { C, dots, bird, says } from "/landing/birds.js";

const wave = (x, a, s) => Math.sin(x * a + s) + Math.sin(x * a * 2.3 + s * 1.7) * 0.4 + Math.sin(x * a * 5.1 + s * 0.6) * 0.12;
const FACE = [[-4, -3], [-3, -3], [3, -3], [4, -3], [0, -1], [0, 0], [0, 1], [-3, 4], [-2, 5], [-1, 5], [0, 5], [1, 5], [2, 5], [3, 4]];
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

/** Water: paper with short strokes that drift. Now and then one is lit: something being passed along. */
const stroke = (g, x, y, i, n) => { g.fillStyle = i % 17 === 5 ? C.eye : C.dot; g.fillRect(Math.round(x), y, n, 1); };
const hash = (i) => { const v = Math.sin(i * 127.1 + 311.7) * 43758.5453; return v - Math.floor(v); };

export class Hill {
  constructor(canvas, { night = false, alone = false, calm = false } = {}) {
    Object.assign(this, { canvas, night, alone, calm, birds: [], t: 0, flag: 0, houses: 0, day: 0.35 });
    this.land = document.createElement("canvas");
  }
  size() {
    const b = this.canvas.getBoundingClientRect(); if (!b.width) return;
    const small = (this.small = b.width < 700), S = (this.S = small ? 2 : b.width > 1900 ? 4 : 3), W = (this.W = Math.ceil(b.width / S)), H = (this.H = Math.ceil(b.height / S));
    for (const c of [this.canvas, this.land]) { c.width = W; c.height = H; }
    const k = small ? 1.7 : 1, top = (this.top = H * (this.night ? 0.6 : small ? 0.66 : 0.63));
    this.ridge = [(x) => top + wave(x * k, 0.011, 1.2) * H * 0.035, (x) => top + H * 0.09 + wave(x * k, 0.008, 3.9) * H * 0.04, (x) => top + H * 0.2 + wave(x * k, 0.0065, 0.3) * H * 0.03];
    this.draw();
  }
  /** Where a bird stands: x as a part of the width, row 0 behind, 1 on the near ridge, 2 at the water. */
  spot(x, r = 1) { const X = this.W * x; return [X - 10, r === 0 ? this.ridge[1](X) - 17 : r === 2 && !this.alone ? this.bank(X) - 21 : this.ridge[2](X) - 18]; }
  draw() {
    const { W, H, ridge, night, small } = this, g = this.land.getContext("2d"), sx = W * 0.75;
    g.clearRect(0, 0, W, H);
    for (let x = 0; x < W; x++) {
      const ys = ridge.map((f) => f(x));
      for (let i = 0; i < 3; i++) {
        const y0 = Math.round(ys[i]), y1 = i < 2 ? Math.round(Math.max(ys[i + 1], y0)) : H, sl = ridge[i](x + 2) - ridge[i](x - 2), lit = clamp(Math.tanh((x - sx) / 50) * sl * 0.12, -0.2, 0.2), deep = H * (i === 2 ? 0.27 : 0.15);
        g.fillStyle = C.bg; g.fillRect(x, y0, 1, H - y0);
        g.fillStyle = i === 2 ? C.ink : C.dot;
        for (let y = y0; y < y1; y++) { const q = Math.max(0, 1 - (y - y0) / deep), v = (i === 2 ? 0.5 : i ? 0.52 : 0.36) * q ** 1.5 - lit * q; if (y === y0 || (v > 0 && dots(v, x, y))) g.fillRect(x, y, 1, 1); }
      }
    }
    if (small && !night) return;
    const tx = Math.round(W * (night ? 0.2 : 0.945)), ty = Math.round(ridge[1](tx)) + 3, z = small ? 0.62 : 1;
    g.fillStyle = C.ink;
    for (let y = -24 * z; y < 4; y++) { const w = y > -3 ? 4 + y : 2.2 - y * 0.04; g.fillRect(Math.round(tx - w), Math.round(ty + y), Math.round(w * 2), 1); }
    for (let y = -52 * z; y < -8 * z; y++) for (let x = -34 * z; x <= 34 * z; x++) {
      let v = 0;
      for (const [a, b, r] of [[0, -36, 14], [-15, -28, 11], [15, -29, 11], [-25, -21, 7], [25, -22, 7]]) { const d = Math.hypot(x - a * z, (y - b * z) * 1.25) / (r * z); if (d < 1) v = Math.max(v, 0.45 + (0.5 * (y - b * z)) / (r * z) + x * 0.006 * (night ? 1 : -1) * -1 + d * 0.15); }
      if (v) { const X = Math.round(tx + x), Y = Math.round(ty + y); g.fillStyle = C.bg; g.fillRect(X, Y, 1, 1); if (dots(Math.max(0.2, v), X, Y)) { g.fillStyle = C.ink; g.fillRect(X, Y, 1, 1); } }
    }
  }
  /** The river runs along the foot of the picture, past all of them. */
  bank(x) { return this.H * (this.small ? 0.935 : 0.925) + wave(x, 0.02, 2.2) * this.H * 0.006; }
  river(g) {
    const { W, H, t } = this;
    for (let x = 0; x < W; x++) { const y = Math.round(this.bank(x)); g.fillStyle = C.bg; g.fillRect(x, y, 1, H - y); g.fillStyle = C.ink; g.fillRect(x, y, 1, 1); if ((x * 7) % 5 < 2) g.fillRect(x, y + 1, 1, 1); }
    for (let i = 0, y = Math.round(H * 0.935) + 3; y < H; y += 3) for (let k = 0; k < W / 26; k++, i++) {
      const n = 3 + Math.floor(hash(i) * 9), x = ((hash(i + 500) * W + t * (0.5 + (y - H * 0.93) * 0.022)) % (W + 14)) - 14;
      if (y > this.bank(x) + 2 && y > this.bank(x + n) + 2) stroke(g, x, y, i, n);
    }
  }
  sun(g) {
    const { W, H, small, night, flag, t } = this, R = small ? 17 : 27;
    const sx = Math.round(night ? W * 0.8 : W * (small ? 0.8 - 0.1 * this.day : 0.64 + 0.24 * this.day)), sy = Math.round(night ? H * (small ? 0.09 : 0.3) : H * (small ? 0.5 : 0.36 - 0.17 * Math.sin(this.day * Math.PI)));
    this.sunAt = [sx, sy, R];
    if (night) { const m = 16; g.fillStyle = C.dot; for (let y = -m; y <= m; y++) for (let x = -m; x <= m; x++) if (x * x + y * y < m * m && (x + m * 0.5) ** 2 + (y + m * 0.25) ** 2 > m * m * 0.8 && dots(0.8, sx + x, sy + y)) g.fillRect(sx + x, sy + y, 1, 1); return; }
    const r0 = R * 0.5; g.fillStyle = flag > 0.5 ? "#efb21f" : C.eye;
    for (let y = -R; y <= R; y++) for (let x = -R; x <= R; x++) {
      const r = Math.hypot(x, y), a = Math.atan2(y, x); let v = 0;
      if (r < r0) v = 1 - (0.55 * (y + r0)) / (2 * r0);
      else if (r > r0 + 1.6 && r < R * (0.92 + 0.06 * Math.cos(a * 8))) { const f = (a / Math.PI) * 8 + 16.5, n = (f % 1) - 0.5, w = Math.floor(f) % 2 ? Math.sin(r * 0.9 + t * 0.03) * 0.12 : 0; v = Math.abs(n + w) < 0.17 * (1 - (r - r0) / R) + 0.05 ? 0.9 : 0; }
      if (v && dots(v, sx + x, sy + y)) g.fillRect(sx + x, sy + y, 1, 1);
    }
    if (flag > 0.6) { g.fillStyle = C.bg; FACE.forEach(([x, y]) => g.fillRect(sx + x, sy + y, 1, 1)); }
  }
  house(g, x, up) { // it rises out of the ridge
    const { W, small } = this, w = small ? 13 : 19, h = small ? 20 : 30, X = Math.round(W * x), y0 = Math.round(this.ridge[2](X)) + 1, full = h + w * 0.8, n = Math.round(full * up);
    for (let y = 0; y < n; y++) {
      const Y = Math.round(y0 - n + y), wide = y < w * 0.8 ? Math.round(y * 1.25) + 2 : w - 3; // the roof first, then the walls
      for (let i = -wide; i <= wide; i++) {
        const roof = y < w * 0.8, side = Math.abs(i) >= wide - (roof ? 2 : 0), win = !roof && y > w * 0.8 + 5 && y < w * 0.8 + (small ? 12 : 15) && Math.abs(i) < (small ? 4 : 6), bar = win && i === 0;
        g.fillStyle = C.bg; g.fillRect(X + i, Y, 1, 1);
        if (win && !bar) { g.fillStyle = C.eye; if (dots(0.8, X + i, Y)) g.fillRect(X + i, Y, 1, 1); }
        else if (side || dots(roof ? 0.55 : i > 0 ? 0.12 : 0.3, X + i, Y)) { g.fillStyle = C.ink; g.fillRect(X + i, Y, 1, 1); }
      }
    }
  }
  /** Move a bird towards where it should be: on foot when it is near, on the wing when it isn't. */
  move(b, dt) {
    if (b.off) { b.to = [b.x + (b.off === "left" ? -60 : 60), -60]; } else b.to = this.spot(b.at[0], b.at[1]);
    if (b.x === undefined || this.calm) { [b.x, b.y] = b.to; b.fly = false; }
    const dx = b.to[0] - b.x, dy = b.to[1] - b.y, d = Math.hypot(dx, dy);
    if (b.wait > 0) { b.wait -= dt; return; }
    if (d < 0.6) { b.x = b.to[0]; b.y = b.to[1]; b.fly = false; b.walk = false; if (b.land) { const f = b.land; b.land = null; f(); } return; }
    if (b.off || d > 46) b.fly = true;
    b.walk = !b.fly; b.flip = dx < 0;
    if (b.fly) { const v = Math.min(d, Math.max(26, Math.min(150, d * 1.7)) * dt), lift = d > 30 ? Math.min(20, d * 0.12) : 0; b.x += (dx / d) * v; b.y += (dy / d) * v - lift * dt * 1.6; if (d < 3) { b.x = b.to[0]; b.y = b.to[1]; } }
    else { const v = Math.min(Math.abs(dx), 13 * dt); b.x += Math.sign(dx) * v; const g = this.spot((b.x + 10) / this.W, b.at[1])[1]; b.y = Math.abs(dx) < 0.6 ? b.to[1] : g; }
  }
  frame(dt) {
    const { W, H } = this; if (!W) return;
    this.t += dt * 12.5; const t = this.t, g = this.canvas.getContext("2d");
    g.clearRect(0, 0, W, H);
    if (this.flag > 0) { g.fillStyle = C.sky; for (let y = 0; y < H; y++) if (Math.floor((y / (this.top + H * 0.06)) * 9) % 2) for (let x = 0; x < W; x++) if (dots(this.flag * (this.small ? 0.2 : 0.62 * clamp((x / W - 0.5) * 3, 0, 1)), x, y)) g.fillRect(x, y, 1, 1); }
    if (this.night) {
      g.fillStyle = C.dot;
      for (let i = 0; i < 70; i++) { const v = Math.sin(i * 127.1 + 9) * 43758.5, u = Math.sin(i * 311.7 + 3) * 24634.6, x = Math.floor((v - Math.floor(v)) * W), y = Math.floor((u - Math.floor(u)) * this.top * 0.95); if (Math.abs(x - W / 2) < W * 0.27 && y > H * 0.08 && y < H * 0.52) continue; if ((i * 7 + (t >> 4)) % 23) g.fillRect(x, y, 1, 1); if (i % 11 === 0) { g.fillRect(x - 1, y, 3, 1); g.fillRect(x, y - 1, 1, 3); } }
    }
    this.sun(g);
    g.drawImage(this.land, 0, 0);
    this.river(g);
    if (this.houses > 0) for (const [x, late] of this.homes) { const u = clamp(this.houses * 1.4 - late, 0, 1); if (u) this.house(g, x, u); }
    const down = [], air = [];
    for (const b of this.birds) { this.move(b, dt); if (b.off && b.y < -30) { b.gone = true; continue; } (b.fly ? air : down).push(b); }
    down.sort((a, b) => a.y - b.y);
    for (const b of [...down, ...air]) {
      if (b.hop > 0) b.hop = Math.max(0, b.hop - dt * 12);
      const quiet = !b.on && !b.fly, call = b.on && !b.fly && !b.walk && (b.sing > 0 || (!this.calm && !b.lent && (t + b.n * 61) % 260 < 26));
      if (b.sing > 0) b.sing -= dt;
      const flip = quiet || !(b.fly || b.walk) ? !!b.left : b.flip, kind = b.fly ? ((t * 0.55 + b.n) % 2 < 1 ? "up" : "down") : quiet ? "asleep" : call ? "call" : b.walk && (t >> 1) % 2 ? "step" : "awake", y = b.y - (b.hop > 0 ? Math.sin((b.hop / 8) * Math.PI) * 4 : 0);
      bird(g, kind, b.x, y, { flip, lent: b.lent });
      if (call) says(g, "call", b.x, y, flip); else if (quiet) says(g, "z", b.x, y, flip, 1 + ((t >> 4) % 3));
    }
  }
}

/** The river from above the hill: it comes down between the banks, and an uru stands on each bend. */
export class River {
  constructor(canvas, { calm = false, birds }) { Object.assign(this, { canvas, calm, birds, t: 0, sung: -9 }); }
  size() {
    const b = this.canvas.getBoundingClientRect(); if (!b.width) return;
    this.small = b.width < 700; this.S = this.small ? 2 : 3; this.W = Math.ceil(b.width / this.S); this.H = Math.ceil(b.height / this.S);
    this.canvas.width = this.W; this.canvas.height = this.H;
    const land = (this.land = document.createElement("canvas")), g = land.getContext("2d"), { W, H } = this;
    land.width = W; land.height = H;
    for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
      const [a, z] = this.edges(y), q = y / H, top = Math.round(this.sky(x));
      if (y < top) continue;
      const line = y === top || x === Math.round(a) || x === Math.round(z);
      if (x > a && x < z && !line) continue;
      const near = x <= a ? a - x : x - z, v = 0.1 + q * 0.2 + 0.24 * Math.max(0, 1 - near / (10 + q * 34)) + wave(x + y * 1.7, 0.02, 1) * 0.05;
      if (line || dots(v, x, y)) { g.fillStyle = line || dots((q - 0.22) * 2.1, x + 3, y + 5) ? C.ink : C.dot; g.fillRect(x, y, 1, 1); }
    }
    this.birds.forEach((b, i) => { // both banks in turn, each nearer than the last
      const q = 0.27 + (i / (this.birds.length - 1)) * 0.6, y = Math.round(H * q), [a, z] = this.edges(y), left = i % 2 === 0;
      b.x = Math.round(left ? a - 25 - q * 6 : z + 5 + q * 6); b.y = y - 20; b.left = !left; b.x = clamp(b.x, 2, W - 22);
    });
  }
  sky(x) { return this.H * 0.13 + wave(x, 0.012, 2) * this.H * 0.02; }
  edges(y) { const { W, H } = this, q = clamp((y / H - 0.1) / 0.9, 0, 1), c = W * (0.5 + (this.small ? 0.13 : 0.17) * Math.sin(q * 6.2 + 0.4) * (0.25 + q)), w = W * (0.012 + q ** 1.5 * (this.small ? 0.24 : 0.16)); return [c - w, c + w]; }
  /** One sings, and the others answer, the nearest first. */
  sing(i = 0) { this.sung = this.t; this.first = i; }
  frame(dt) {
    const { W, H, birds } = this; if (!W) return;
    this.t += dt; const g = this.canvas.getContext("2d"), t = this.t;
    if (!this.calm && t - this.sung > 6.5) this.sing(Math.floor(hash(Math.floor(t)) * birds.length));
    g.clearRect(0, 0, W, H); g.drawImage(this.land, 0, 0);
    for (let i = 0; i < (this.small ? 90 : 190); i++) {
      const p = (hash(i) + t * 0.035) % 1, y = Math.round(H * (0.14 + 0.86 * p ** 1.35)), [a, z] = this.edges(y), n = Math.max(1, Math.round((z - a) * (0.05 + hash(i + 90) * 0.09))), x = a + 2 + hash(i + 40) * (z - a - n - 3);
      if (z - a > 5) stroke(g, x, y, i, n);
    }
    birds.forEach((b, i) => {
      const wait = Math.abs(i - (this.first ?? 0)) * 0.3, u = t - this.sung - wait, call = u > 0 && u < 0.9;
      const y = b.y - (call && u < 0.3 ? Math.round(Math.sin((u / 0.3) * Math.PI) * 3) : 0);
      bird(g, call ? "call" : "awake", b.x, y, { flip: b.left }); if (call) says(g, "call", b.x, y, b.left);
    });
  }
}
