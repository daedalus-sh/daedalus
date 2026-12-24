// The story as one camera gliding over finished pictures. Every sheet shows the same picture plane
// (light.js draws them all), so moving the camera is only moving and scaling an image: the browser
// does that without drawing anything, and there is nothing to wait for.
const pose = (x, y, z) => ({ a: [x, y], z }); // a: where the middle of the world sits on the screen, z: how close
// file, what part of the plane it covers: left, bottom, width, height
const WIDE = {
  sheets: [[-0.53, -0.22, 1.03, 0.5], [-0.79, -0.25, 1.51, 0.46], [-1, -0.25, 1.59, 0.52], [-0.97, -0.29, 1.51, 0.57], [-0.58, -0.25, 1.13, 0.52]],
  poses: [pose(0.6, 0.67, 1), pose(0.69, 0.42, 1.55), pose(0.2, 0.36, 1.05), pose(1.45, 0.72, 1.35), pose(0.6, 0.57, 0.86), pose(0.33, 0.36, 1.1)], end: pose(0.6, 0.74, 1.15),
};
const TALL = {
  sheets: [[-0.23, -0.56, 0.49, 1.13], [-0.42, -0.58, 0.73, 1.07], [-0.54, -0.58, 0.8, 1.2], [-0.52, -0.6, 0.79, 1.2], [-0.23, -0.62, 0.47, 1.19]],
  poses: [pose(0.52, 0.66, 1.08), pose(0.5, 0.42, 1.3), pose(0.3, 0.36, 1), pose(1.4, 0.68, 1.1), pose(0.5, 0.55, 0.85), pose(0.5, 0.36, 0.95)], end: pose(0.5, 0.68, 1),
};
const SHEET = [0, 0, 1, 2, 3, 4], END = 2; // the sheet each pose is seen on
const clamp = (v) => Math.min(1, Math.max(0, v)), ease = (q) => q * q * (3 - 2 * q);

export const wide = ([w, h]) => w > h;
/** How much of the plane one CSS pixel covers, at z = 1. The live picture uses the same, so the two lie exactly on each other. */
export const unit = ([w, h]) => (w > h ? Math.min(0.405 / h, 0.891 / w) : 0.397 / w);
export const heroPose = (css) => (wide(css) ? WIDE : TALL).poses[0];

export class Film {
  constructor(stage, first) {
    this.stage = stage; this.first = first; this.x = 0; this.imgs = {}; this.ready = {}; this.lift = 0;
  }
  get set() { return wide(this.css) ? WIDE : TALL; }
  size(css) {
    this.css = css;
    const n = wide(css) ? "wide" : "tall";
    if (n !== this.name) {
      this.name = n;
      for (const i of this.stage.querySelectorAll(".sheet")) if (i !== this.first) i.remove();
      this.imgs = { 0: this.first }; this.ready = { 0: true };
      if (this.loading) this.load();
    }
    // Sized for the closest look, so that the camera only ever makes a sheet smaller.
    const u = unit(css) / 1.6;
    for (const k in this.imgs) this.imgs[k].style.width = `${this.set.sheets[k][2] / u}px`;
    this.draw(this.x);
  }
  load() {
    this.loading = true;
    const n = this.name;
    for (let k = 1; k < 5; k++) {
      if (this.imgs[k]) continue;
      const i = (this.imgs[k] = new Image());
      i.alt = ""; i.className = "sheet"; i.decoding = "async"; i.style.opacity = 0; i.src = `/landing/${n}-${k}.webp`;
      i.decode().then(() => { if (this.name !== n) return; this.stage.insertBefore(i, this.stage.querySelector("canvas")); this.ready[k] = true; this.size(this.css); }, () => {});
    }
  }
  camera(x) { // x counts poses: 0 the opening, 1 to 5 the steps, 6 the end of the page
    const { poses, end } = this.set;
    if (x >= 6) return end;
    const k = Math.min(4, Math.floor(x)), e = ease(clamp(x - k)), p = poses[k], q = poses[k + 1];
    return { a: p.a.map((v, i) => v + (q.a[i] - v) * e), z: p.z * (q.z / p.z) ** e };
  }
  place(cam) { const u = unit(this.css) / cam.z, [w, h] = this.css; return { u, left: -cam.a[0] * w * u, top: cam.a[1] * h * u }; }
  draw(x) {
    // A sheet that has not arrived yet is waited for at the step before it.
    if (x >= 6) { if (!this.ready[END]) x = 0; } else for (let k = 1; k <= Math.ceil(x); k++) if (!this.ready[SHEET[k]]) { x = k - 1; break; }
    this.x = x;
    const at = this.place(this.camera(x)), k = Math.min(4, Math.floor(x)), f = clamp((x - k - 0.12) / 0.5);
    const under = x >= 6 ? END : SHEET[k], over = x >= 6 ? END : SHEET[k + 1], mix = under === over ? 0 : ease(f);
    for (const i in this.imgs) {
      if (!this.ready[i]) continue;
      const n = +i, [l, b, , h] = this.set.sheets[n], s = this.imgs[i].style, o = n === over && under !== over ? mix : n === under && mix < 1 ? 1 : 0;
      s.opacity = o; s.zIndex = n === over ? 1 : 0;
      s.transform = `translate3d(${(l - at.left) / at.u}px,${(at.top - b - h) / at.u + this.lift}px,0) scale(${unit(this.css) / 1.6 / at.u})`;
    }
  }
  /** Where something drawn for the opening has to go so that it stays on the paper. */
  carry(x) {
    const a = this.place(this.set.poses[0]), b = this.place(this.camera(x));
    return `translate3d(${(a.left - b.left) / b.u}px,${(b.top - a.top) / b.u}px,0) scale(${a.u / b.u})`;
  }
}
