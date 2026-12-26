// What everything on this page is drawn with: one bit, ink or paper. The birds, the dots that make
// a grey, and the colours, read from the style sheet so that light and dark need nothing here.
const probe = (n) => { const i = document.createElement("i"); i.style.color = `var(${n})`; document.body.append(i); const c = getComputedStyle(i).color; i.remove(); return c; };
export const C = {};
export const paint = () => { for (const n of ["bg", "up", "ink", "dot", "line", "eye", "body", "sky"]) C[n] = probe(`--${n}`); sprites.clear(); };

// An 8 by 8 Bayer screen: how many dots of a patch are ink for a grey of v (0 to 1).
const B8 = [0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21];
export const dots = (v, x, y) => v * 64 > B8[(y & 7) * 8 + (x & 7)] + 0.5;

/* ---- the bird: b body, c crest, o eye, k beak, g chest, l speckle ---- */
const BIRD = `
........c..c.c......
......cc.cccccc.....
........ccccccccc...
......cccccbbbbbb...
.........cbbbbbbbb..
..........bbboobkk..
..........bbboobbkk.
..........bbbbbbbk..
.........bbgbbbgg...
.....bbbbbbggggggg..
...bbbbbbbbbgggggg..
..bbblbblbbbbggggg..
.bbbbbbbbbbbbgggggg.
bbbblbblbbbbbbggggg.
bbbbbbbbbbbbbbgggg..
.bbbbblbbbbbbbggg...
..bb.bbbbbbbbbgg....
.......bbbbbbgg.....
.........b..b.......
.........b..b.......
........bb.bb.......`.slice(1).split("\n");
const row = (rows, at) => rows.map((r, y) => at[y] ?? r);
const none = ".".repeat(20);
const KIND = {
  awake: BIRD,
  call: row(BIRD, { 5: "..........bbboobkkk.", 6: "..........bbboobb...", 7: "..........bbbbbbkkk." }),
  asleep: row([none, none, none, ...BIRD.slice(0, 18)], { 8: "..........bbooooob..", 9: "..........bbbbbbbkk." }),
  step: row(BIRD, { 18: "........b....b......", 19: ".......b......b.....", 20: ".......bb.....bb...." }),
  up: row(BIRD, { 3: "..bb..cccccbbbbbb...", 4: "..bbb....cbbbbbbbb..", 5: "..bbbb....bbboobkk..", 6: "...bbbb...bbboobbkk.", 7: "...bblbb..bbbbbbbk..", 8: "....bbbbbbbgbbbgg...", 18: none, 19: none, 20: none }),
  down: row(BIRD, { 14: "bbbbbbbbbbbbbbgggg..", 15: ".bbbblbbbbbbbbggg...", 16: "..bbbblbbbbbbbgg....", 17: "...bbbbbbbbbbgg.....", 18: "....bblbb...........", 19: "....bbbb............", 20: ".....bb............." }),
};
const sprites = new Map();
/** Draw a bird of a kind at x,y (its own box is 20 by 21), with a rim of paper so it stands clear of what is behind it. */
export const bird = (g, kind, x, y, { flip = false, lent = false, on = "bg" } = {}) => {
  const key = kind + flip + lent + on;
  let s = sprites.get(key);
  if (!s) {
    s = document.createElement("canvas"); s.width = 22; s.height = 23;
    const p = s.getContext("2d"), rows = KIND[kind], off = kind === "asleep", bg = C[on];
    const at = (i, j) => { const c = rows[j]?.[flip ? 19 - i : i]; return c && c !== "." ? c : null; };
    p.fillStyle = bg;
    for (let j = -1; j < 22; j++) for (let i = -1; i < 21; i++) if (at(i, j) || at(i - 1, j) || at(i + 1, j) || at(i, j - 1) || at(i, j + 1)) p.fillRect(i + 1, j + 1, 1, 1);
    for (let j = 0; j < 21; j++) for (let i = 0; i < 20; i++) {
      const c = at(i, j); if (!c) continue;
      const body = off ? C.dot : C.body;
      p.fillStyle = c === "c" ? (off ? C.dot : C.eye) : c === "o" || c === "l" ? bg : c === "k" ? (off ? C.dot : C.ink) : c === "g" || lent ? ((i + j) % 2 ? body : bg) : body;
      p.fillRect(i + 1, j + 1, 1, 1);
    }
    sprites.set(key, s);
  }
  g.drawImage(s, Math.round(x) - 1, Math.round(y) - 1);
};
/** The three lines of a call, or the z of a sleeper. */
export const says = (g, what, x, y, flip, n = 3) => {
  x = Math.round(x); y = Math.round(y);
  g.fillStyle = what === "call" ? C.eye : C.dot;
  for (let q = 0; q < n; q++) {
    if (what === "call") g.fillRect(flip ? x - 3 - q * 3 : x + 22 + q * 3, y + 4 - ((q * 3) >> 1), 1, 4 + q * 3);
    else { const X = x + (flip ? -3 - q * 4 : 19 + q * 4), Y = y + 3 - q * 5; g.fillRect(X, Y, 3, 1); g.fillRect(X + 1, Y + 1, 1, 1); g.fillRect(X, Y + 2, 3, 1); }
  }
};

/** A picture redrawn in dots. Its light parts become ink on a dark page and paper on a light one. */
export const dotted = (c, img, size = 2) => {
  const r = c.getBoundingClientRect(); if (!r.width || !img.naturalWidth) return;
  const W = (c.width = Math.floor(r.width / size)), H = (c.height = Math.floor(r.height / size)), g = c.getContext("2d", { willReadFrequently: true });
  const k = Math.max(W / img.naturalWidth, H / img.naturalHeight), w = img.naturalWidth * k, h = img.naturalHeight * k;
  g.drawImage(img, (W - w) / 2, (H - h) / 2, w, h);
  const d = g.getImageData(0, 0, W, H).data, v = new Float32Array(W * H), all = [];
  for (let i = 0; i < v.length; i++) { v[i] = d[i * 4] * 0.5 + d[i * 4 + 1] * 0.4 + d[i * 4 + 2] * 0.1; if (i % 7 === 0) all.push(v[i]); }
  all.sort((a, b) => a - b);
  const lo = all[(all.length * 0.02) | 0], paper = all[all.length >> 1] > lo + 40 ? Math.min(all[(all.length * 0.9) | 0], v[0]) : v[0];
  g.clearRect(0, 0, W, H); g.fillStyle = C.ink;
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const i = y * W + x, dark = Math.max(0, Math.min(1, (paper - v[i]) / (paper - lo || 1)));
    const edge = x && y ? Math.min(0.5, (Math.abs(v[i] - v[i - 1]) + Math.abs(v[i] - v[i - W])) / 46) : 0;
    if (dots(dark ** 0.8 * 0.82 + edge, x, y)) g.fillRect(x, y, 1, 1);
  }
};
