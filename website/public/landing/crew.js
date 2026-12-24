// Who draws what. One machine keeps the list (the first one here); the rest ask it for work, send
// back light, and show their own part of the picture. Nobody waits for anybody: work that does not
// come back is handed out again.
import { plan, cellAt, alike } from "/landing/light.js";

export const ENOUGH = 128; // light paths through every pixel, for each lamp, when the picture is finished
const LATE = 5000, FAR = 50, EDGE = 14; // FAR: the band runs on out of sight. EDGE: surely out of sight, counted in arcs
let ids = Math.floor(Math.random() * 30000);
const newId = () => (ids = (ids + 1) % 65535);
const mean = (a) => { let s = 0; for (const v of a) s += v; return s / a.length; };

/* ---- the list ---- */
class Boss {
  constructor() { this.layers = []; this.out = new Map(); this.wins = new Map(); this.job = 1; this.began = 0; this.took = 0; }
  // every window needs one layer for each lamp that is lit, as that lamp stands now
  want(wins, lit, vers) {
    const next = [];
    for (const [who, win] of wins) for (let lamp = 0; lamp < lit; lamp++) {
      const had = this.layers.find((l) => l.win.id === win.id && l.lamp === lamp && l.v === vers[lamp]);
      if (had) { next.push(had); continue; }
      const p = plan(win);
      next.push({ win, who, lamp, v: vers[lamp], bands: p.bands, texels: p.bw * p.rows, got: new Uint16Array(p.cells), at: 0, given: 0, done: 0, all: p.cells * ENOUGH, back: [] });
    }
    if (next.some((l) => !this.layers.includes(l))) { this.began = performance.now(); this.took = 0; }
    this.layers = next;
    this.wins = new Map(wins.map(([, w]) => [w.id, w]));
  }
  get busy() { return this.layers.some((l) => l.done < l.all); }
  get part() { let a = 0, b = 0; for (const l of this.layers) { a += Math.min(l.done, l.all); b += l.all; } return b ? a / b : 1; }
  again() { this.layers = []; this.out.clear(); this.took = 0; }
  // work for one machine, up to so many light paths
  pull(who, slot, paths, far = 40) {
    const jobs = [];
    while (paths > 0 && jobs.length < 200) {
      let best, low = 2;
      for (const l of this.layers) {
        const mine = l.who === who;
        if ((l.given >= l.all && !l.back.length) || (!mine && far <= 0)) continue;
        const s = l.given / l.all - (l.lamp === slot ? 0.002 : 0) - (mine ? 0.001 : 0) - (l.back.length ? 1 : 0);
        if (s < low) { low = s; best = l; }
      }
      if (!best) break;
      let j = best.back.pop();
      if (!j) {
        const cells = best.got.length, k = best.at++ % cells, c = (k % best.bands) * 64 + Math.floor(k / best.bands), i0 = best.got[c];
        const n = Math.min(ENOUGH - i0, Math.max(1, Math.min(i0, 32, Math.ceil(paths / best.texels))));
        if (n <= 0) continue;
        best.got[c] += n; best.given += n;
        j = { win: best.win.id, lamp: best.lamp, v: best.v, c, i0: i0 + (best.v % 50) * 512, n };
      }
      j = { ...j, id: this.job++ };
      this.out.set(j.id, { j, who, t: performance.now(), layer: best });
      if (best.who !== who) far--;
      jobs.push(j); paths -= j.n * best.texels;
    }
    return jobs;
  }
  did(id) {
    const o = this.out.get(id);
    if (!o) return null;
    this.out.delete(id); o.layer.done += o.j.n;
    if (!this.busy && !this.took) this.took = performance.now() - this.began;
    return o.layer;
  }
  lose(who) { // give back what a machine had taken, or whatever is late
    const now = performance.now();
    for (const [id, o] of this.out) if (who ? o.who === who : now - o.t > LATE) { this.out.delete(id); o.layer.back.push(o.j); }
  }
}

/* ---- this machine ---- */
export class Crew {
  constructor(gpu, { css, scale, pose, ppi, name, suns, onchange }) {
    Object.assign(this, { gpu, css, scale, ppi, name, onchange, pose });
    this.boss = new Boss(); this.me = "0"; this.slot = this.lamp = 0; this.peers = new Map(); this.lit = 1; this.mood = "hero";
    this.suns = suns.map((s) => [...s]); this.vers = [0, 0, 0]; this.heldSun = [0, 0, 0];
    this.now = { a: [...pose.a], z: pose.z, ext: pose.ext.map((e) => [...e]) };
    this.queue = []; this.asked = 0; this.log = []; this.cost = 1 / 2500; this.wins = new Map(); this.paused = false; this.total = 0;
    this.room = 10; // milliseconds of drawing in one turn
    this.view(0);
  }
  get host() { return !this.upstream; }

  /* where this window looks. A pose: a is the spot on the screen where the middle of the world sits,
     z how close, ext how far the band has grown */
  size() { return [Math.max(8, Math.round(this.css[0] * this.scale)), Math.max(8, Math.round(this.css[1] * this.scale))]; }
  get unit() { return (0.00045 * Math.max(0.8, Math.min(2.4, 900 / Math.min(this.css[1], this.css[0] * 1.02)))) / this.now.z; }
  look() {
    if (this.fixed) { const [x, y, u] = this.fixed, w = this.css[0] * u, h = this.css[1] * u; return [x - w / 2, y - h / 2, w, h]; }
    const u = this.unit, [w, h] = this.css, [ax, ay] = this.now.a;
    return [-ax * w * u, (ay - 1) * h * u, w * u, h * u];
  }
  view(prior) {
    if (!this.host) return;
    const [w, h] = this.size(), win = { id: newId(), w, h, view: this.look(), ext: this.now.ext.map((e) => [...e]) };
    if (!this.win || !prior || !alike(win, this.win)) this.mine(win, prior);
    for (const p of this.peers.values()) this.place(p);
    this.wanted();
  }
  mine(win, prior) {
    const c = plan(win).cells, was = this.seen, had = (a) => new Uint16Array(c).fill(prior && a ? Math.min(prior, Math.round(mean(a))) : 0);
    this.win = win; this.wins.set(win.id, win);
    this.seen = [0, 1, 2, 3].map((k) => had(was?.[k])); // three lamps and the sky
    this.gpu.open(win, !!prior); this.dirty = true;
    for (const k of this.wins.keys()) if (this.wins.size > 12 && k !== win.id) this.wins.delete(k);
  }
  get covers() { return this.boss.layers.every((l) => l.who !== "0" || l.at >= l.got.length); }
  // the pose to be in, reached over a second and a half
  go(pose) { this.pose = pose; this.from = { a: [...this.now.a], z: this.now.z }; this.left_ = performance.now(); this.moving = true; }
  reach() { // the band grows towards every machine that joined
    const ext = this.pose.ext.map((e) => [...e]), u = this.look(), cx = u[0] + u[2] / 2, cy = u[1] + u[3] / 2;
    for (const p of this.peers.values()) if (p.win) {
      const v = p.win.view, x = v[0] + v[2] / 2 - cx, y = v[1] + v[3] / 2 - cy;
      if (Math.abs(y) / u[3] > Math.abs(x) / u[2]) { ext[1] = [-FAR, FAR]; if (y > 0) ext[0] = [-FAR, FAR]; }
      else if (x > 0) ext[0][1] = FAR; else ext[0][0] = -FAR;
    }
    return ext;
  }
  step(t, snap) {
    if (!this.host) { // somebody else moves this window; follow smoothly
      const v = this.win.view; this.eye = this.eye && !snap ? this.eye.map((e, i) => (Math.abs(v[i] - e) < v[2] * 2e-4 ? v[i] : e + (v[i] - e) * 0.22)) : [...v];
      return;
    }
    const dt = Math.min(1, (t - (this.then ?? t)) / 1000); this.then = t;
    let turned = false, grown = false;
    if (this.moving) {
      const q = snap ? 1 : Math.min(1, Math.max(0, (performance.now() - this.left_) / 1500)), e = q * q * q * (q * (6 * q - 15) + 10), { a, z } = this.pose, f = this.from;
      this.now.a = f.a.map((v, i) => v + (a[i] - v) * e); this.now.z = f.z * (z / f.z) ** e;
      this.moving = q < 1; turned = true;
    }
    const to = this.fixed ? this.now.ext : this.reach();
    to.forEach((row, r) => row.forEach((goal, i) => {
      let v = this.now.ext[r][i];
      if (v === goal) return;
      grown = true;
      if (snap) v = goal;
      else {
        if (Math.abs(v - 4) > EDGE && Math.abs(goal - 4) < EDGE) v = 4 + Math.sign(v - 4) * EDGE; // come back from out of sight
        const s = dt * (Math.abs(goal) === FAR ? 6.5 : 11) * Math.min(1, 0.25 + Math.abs(goal - v) / 3);
        v = Math.abs(goal - v) <= s ? goal : v + Math.sign(goal - v) * s;
        if (Math.abs(goal) === FAR && Math.abs(v - 4) > EDGE) v = goal;
      }
      this.now.ext[r][i] = v;
    }));
    this.grew ||= grown; this.turned ||= turned;
    // On the way there, open a new view only when every part of the last one has been drawn once: a slow machine takes fewer steps, never shows holes.
    const busy = this.moving || grown, age = t - (this.opened ?? 0);
    if ((this.turned || this.grew) && (!busy || (age > 90 && (this.covers || age > 900)))) { this.opened = t; const p = this.grew ? 1 : 6; this.grew = this.turned = false; this.view(p); }
    this.eye = this.look();
  }

  /* lamps. Every machine holds one */
  aim(sun) { if (this.host) this.shine(this.lamp, sun); else { this.suns[this.lamp] = sun; this.upstream.send({ t: "lamp", sun }); } }
  shine(k, sun) {
    if (this.suns[k].every((v, i) => Math.abs(v - sun[i]) < 0.25)) return;
    this.suns[k] = sun; this.vers[k]++; this.dim(k);
    if (this.host && k < this.lit) { for (const p of this.peers.values()) p.link.send({ t: "sun", k, sun, v: this.vers[k] }); this.wanted(true); }
  }
  dim(k) { const s = this.seen[k]; for (let i = 0; i < s.length; i++) s[i] = Math.min(s[i], 1); } // what that lamp drew counts for little now
  get fresh() { return Math.min(...this.seen[this.lamp]) > 1; } // has every part of the picture seen the lamp where it is?

  // Where another screen sits. Screens are matched by real size, so the band is as thick on both.
  place(p) {
    if (!p.css) return;
    const me = this.look(), u = this.fixed?.[2] ?? this.unit, s = (u * this.ppi) / p.ppi, gap = p.local ? 0 : 0.45 * u * this.ppi, cx = me[0] + me[2] / 2, cy = me[1] + me[3] / 2;
    const w = p.css[0] * s, h = p.css[1] * s;
    let x, y;
    if (p.at && this.at) { x = me[0] + (p.at[0] - this.at[0]) * u; y = me[1] + me[3] - (p.at[1] - this.at[1]) * u - h; }
    else {
      x = p.side === "left" ? me[0] - gap - w : p.side === "right" ? me[0] + me[2] + gap : cx - w / 2;
      y = p.side === "below" ? me[1] - gap - h : cy - h / 2;
    }
    x += p.nudge[0] * s; y -= p.nudge[1] * s;
    const pw = Math.max(8, Math.round(p.css[0] * p.scale)), ph = Math.max(8, Math.round(p.css[1] * p.scale)), px = w / pw;
    const win = { id: newId(), w: pw, h: ph, view: [Math.round(x / px) * px, Math.round(y / px) * px, w, h], ext: this.now.ext.map((e) => [...e]) };
    if (p.win && alike(win, p.win)) return;
    const prior = !p.win ? 0 : JSON.stringify(p.win.ext) === JSON.stringify(win.ext) ? 6 : 1;
    p.win = win; this.wins.set(win.id, win);
    p.link.send({ t: "win", win: bare(win), prior });
  }
  wanted(quiet) { this.boss.want([["0", this.win], ...[...this.peers.values()].filter((p) => p.win).map((p) => [p.id, p.win])], Math.min(3, this.lit), this.vers); if (!quiet) this.tell(); }
  light(n, mood) { if (!this.host || (n === this.lit && mood === this.mood)) return; const up = n > this.lit; this.lit = n; this.mood = mood; if (up) this.wanted(); else this.tell(); }
  again() { this.boss.again(); for (const p of this.peers.values()) { p.win = null; } this.win = null; this.view(0); }

  /* the others */
  join(link, id) {
    const p = { id, link, nudge: [0, 0], side: "right", rate: 0, name: "Another computer" };
    link.receive = (m) => this.host && this.peers.get(id) === p && this.heard(p, m);
    link.gone = () => this.leave(id);
    this.peers.set(id, p);
  }
  leave(id) {
    const p = this.peers.get(id);
    if (!p) return;
    this.peers.delete(id); this.boss.lose(id); this.left = p; p.link.close();
    this.wanted(); this.onchange?.();
  }
  heard(p, m) {
    p.last = performance.now();
    if (m instanceof ArrayBuffer) { // light from another machine: ours, or for one more screen
      const h = new Uint32Array(m, 0, 4), l = this.boss.did(h[0]);
      if (!l) return;
      if (l.who === "0") this.take(m); else this.peers.get(l.who)?.link.send(m);
    } else if (m.t === "hi" || m.t === "size") {
      Object.assign(p, { css: m.css, ppi: m.ppi, scale: m.scale, at: m.at, local: !!m.at });
      if (m.t === "hi") {
        p.name = m.at ? "Second window" : String(m.name).slice(0, 24);
        const used = [...this.peers.values()].map((q) => q.slot);
        p.slot = [1, 2].find((s) => !used.includes(s)) ?? 2;
        this.left = null;
        p.link.send({ t: "you", id: p.id, slot: p.slot, suns: this.suns, vers: this.vers });
        this.joined = Math.max(this.joined ?? 1, p.slot + 1);
        this.lit = Math.max(this.lit, this.joined);
      }
      this.place(p); this.wanted(); this.onchange?.();
    } else if (m.t === "pull") p.link.send({ t: "jobs", jobs: this.boss.pull(p.id, p.slot, Math.min(m.paths, 2e8), m.far) });
    else if (m.t === "did") for (const id of m.ids) this.boss.did(id);
    else if (m.t === "rate") p.rate = m.rate;
    else if (m.t === "lamp") { if (p.slot) this.shine(p.slot, m.sun); }
    else if (m.t === "nudge") { p.nudge[0] += m.d[0]; p.nudge[1] += m.d[1]; this.place(p); this.wanted(); }
    else if (m.t === "at") { p.at = m.at; this.place(p); this.wanted(); }
  }
  side(id, side) { const p = this.peers.get(id); if (p) { p.side = side; p.nudge = [0, 0]; this.place(p); this.wanted(); this.onchange?.(); } }
  tell() { // what everybody should know
    if (!this.host || !this.peers.size) return;
    const m = { t: "all", lit: this.lit, mood: this.mood, crew: this.list(), part: this.boss.part, wins: [...this.boss.wins.values()].map(bare) };
    for (const p of this.peers.values()) p.link.send(m);
  }
  list() { return this.host ? [{ id: "0", name: this.name, slot: this.lamp, rate: this.rate }, ...[...this.peers.values()].filter((p) => p.css).map(({ id, name, slot, rate, side, local }) => ({ id, name, slot, rate, side, local }))] : (this.crew ?? []); }

  /* being one of the others */
  follow(link, at) {
    this.upstream = link; this.boss = null; this.queue = []; this.at = at;
    link.receive = (m) => {
      this.word = performance.now();
      if (m instanceof ArrayBuffer) return this.take(m);
      if (m.t === "you") { this.me = m.id; this.slot = this.lamp = m.slot; this.suns = m.suns; this.vers = m.vers; }
      else if (m.t === "win") { this.mine(m.win, this.placed ? m.prior : 0); if (!this.placed) this.eye = null; this.placed = true; this.asked = 0; this.onchange?.(); }
      else if (m.t === "sun") { if (m.k !== this.lamp) this.suns[m.k] = m.sun; else this.mySun = m.sun; this.vers[m.k] = m.v; this.dim(m.k); }
      else if (m.t === "jobs") { this.queue.push(...m.jobs); this.asked = 0; if (!m.jobs.length) this.rest = performance.now() + 60; }
      else if (m.t === "all") { this.crew = m.crew; this.part = m.part; this.lit = m.lit; this.mood = m.mood; for (const w of m.wins) if (!this.wins.has(w.id)) this.wins.set(w.id, w); this.onchange?.(); }
    };
    link.gone = () => this.alone();
    this.hello("hi");
  }
  hello(t) { this.upstream?.send({ t, name: this.name, css: this.css, ppi: this.ppi, scale: this.scale, at: this.at }); }
  alone() { // the first machine left: keep the picture and finish it here
    if (this.host) return;
    const was = this.upstream; this.upstream = null; was.close();
    this.left = { name: this.crew?.[0]?.name ?? "The other computer" };
    if (!this.placed) return this.onchange?.();
    const v = this.win.view;
    this.boss = new Boss(); this.me = "0"; this.slot = 0; this.queue = []; this.crew = null;
    this.fixed = [v[0] + v[2] / 2, v[1] + v[3] / 2, v[2] / this.css[0]]; this.now.ext = this.win.ext;
    this.boss.want([["0", this.win]], Math.min(3, this.lit), this.vers);
    for (const l of this.boss.layers) for (let c = 0; c < l.got.length; c++) { l.got[c] = Math.min(ENOUGH, this.seen[l.lamp][c]); l.given += l.got[c]; l.done += l.got[c]; }
    this.onchange?.();
  }

  /* light arriving */
  weigh(lamp, c, n) { const s = this.seen, w = [0, 0, 0, n / (s[3][c] + n)]; w[lamp] = n / (s[lamp][c] + n); s[lamp][c] += n; s[3][c] += n; return w; }
  take(m) {
    const h = new Uint32Array(m, 0, 4), win = h[1] >>> 16, lamp = h[1] & 255, c = h[2] >>> 16, n = h[2] & 65535;
    if (win !== this.win.id || lamp > 2 || ((h[1] >>> 8) & 255) !== (this.vers[lamp] & 255)) return;
    const p = plan(this.win), cell = cellAt(p, c), d = new Uint16Array(m, 16);
    if (c >= p.cells || d.length !== p.bw * cell.rows * 2) return;
    this.gpu.add(cell, this.weigh(lamp, c, n), d); this.dirty = true;
  }
  async pause(until, took) { this.running = true; this.hold = false; const t = performance.now(); await until; this.running = false; took(performance.now() - t); }
  get paths() { return this.seen.map((s, k) => (k < this.lit || k === 3 ? mean(s) : 200)); }

  /* one turn of work, kept to about ten milliseconds */
  async work() {
    if (this.running || this.hold || this.paused || this.gpu.lost) return;
    const room = this.room / this.cost; // light paths that fit
    let jobs = [];
    if (this.host) jobs = this.boss.pull("0", this.lamp, room, [...this.peers.values()].some((p) => p.link.full) ? 0 : 40);
    else {
      let left = room, far = 0;
      this.queue = this.queue.filter((j) => this.wins.has(j.win) && j.v === this.vers[j.lamp]);
      while (this.queue.length && left > 0 && jobs.length < 200 && far < 40) { const j = this.queue.shift(); jobs.push(j); if (j.win !== this.win?.id) far++; const p = plan(this.wins.get(j.win)); left -= j.n * p.bw * p.rows; }
      if (this.queue.length < 12 && !this.asked && performance.now() > (this.rest ?? 0)) { this.asked = 1; this.upstream.send({ t: "pull", paths: Math.ceil(room * 4), far: this.upstream.full ? 0 : 60 }); }
    }
    if (!jobs.length) return;
    this.running = true;
    const t = performance.now(), mine = this.win, run = [];
    let paths = 0;
    for (const j of jobs) {
      const win = this.wins.get(j.win), p = plan(win), c = cellAt(p, j.c), own = win.id === mine.id, many = j.n * p.bw * c.rows;
      paths += many;
      run.push({ win: own ? mine : win, lamp: j.lamp, sun: this.sunOf(j.lamp), c, i0: j.i0, n: j.n, w: own ? this.weigh(j.lamp, j.c, j.n) : null, j, paths: many });
    }
    try { await this.gpu.run(run); } catch { this.running = false; return; }
    const ms = Math.max(0.3, performance.now() - t);
    this.cost = Math.max(this.cost / 1.6, Math.min(this.cost * 3, 0.7 * this.cost + 0.3 * (ms / paths)));
    this.ms = ms; this.log.push([performance.now(), paths]); this.total += paths; this.running = false; this.dirty = true;
    const did = [];
    for (const r of run) {
      if (r.w) { did.push(r.j.id); continue; }
      const m = new ArrayBuffer(16 + r.data.byteLength), h = new Uint32Array(m, 0, 4);
      h.set([r.j.id, ((r.j.win << 16) | ((r.j.v & 255) << 8) | r.lamp) >>> 0, ((r.j.c << 16) | r.n) >>> 0, r.paths]); new Uint16Array(m, 16).set(r.data);
      if (this.host) { const l = this.boss?.did(r.j.id); if (l) this.peers.get(l.who)?.link.send(m); } else this.upstream?.send(m);
    }
    if (did.length) { if (this.host) did.forEach((id) => this.boss.did(id)); else this.upstream.send({ t: "did", ids: did }); }
  }
  sunOf(k) { return !this.host && k === this.lamp ? (this.mySun ?? this.suns[k]) : this.suns[k]; } // a guest draws its lamp where the list says it is
  get rate() { const now = performance.now(); this.log = this.log.filter(([t]) => now - t < 1200); if (!this.log.length) return 0; return this.log.reduce((a, [, p]) => a + p, 0) / 1.2; }
  second() { // the slow heartbeat
    const now = performance.now(), on = now - (this.beat ?? now) < 2500; this.beat = now; // after a sleep of our own, silence says nothing
    if (this.host) {
      this.boss.lose(); this.tell();
      if (on) for (const p of [...this.peers.values()]) if (now - (p.last ?? now) > 4000) this.leave(p.id);
    } else { this.upstream.send({ t: "rate", rate: this.rate }); if (on && now - (this.word ?? now) > 6000) this.alone(); }
  }
}
const bare = ({ id, w, h, view, ext }) => ({ id, w, h, view, ext });
