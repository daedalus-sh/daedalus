// A small QR writer: bytes, level M, versions 1 to 6 (up to 106 characters). Returns rows of 0 and 1.
const SPEC = [[10, 1, 16], [16, 1, 28], [26, 1, 44], [18, 2, 32], [24, 2, 43], [16, 4, 27]]; // error bytes, blocks, data bytes per block
const EXP = [], LOG = [];
for (let i = 0, x = 1; i < 255; i++) { EXP[i] = x; LOG[x] = i; x <<= 1; if (x > 255) x ^= 285; }
const mul = (a, b) => (a && b ? EXP[(LOG[a] + LOG[b]) % 255] : 0);
const check = (data, n) => {
  let g = [1];
  for (let i = 0; i < n; i++) { const q = [...g, 0]; g.forEach((v, k) => (q[k + 1] ^= mul(v, EXP[i]))); g = q; }
  const r = [...data, ...Array(n).fill(0)];
  for (let i = 0; i < data.length; i++) { const f = r[i]; if (f) g.forEach((v, k) => (r[i + k] ^= mul(v, f))); }
  return r.slice(data.length);
};
const bch = (v, g, n) => { let r = v << n; const top = 31 - Math.clz32(g); for (let i = 31 - Math.clz32(r); i >= top; i = 31 - Math.clz32(r)) r ^= g << (i - top); return (v << n) | r; };

export const qr = (text) => {
  const bytes = [...new TextEncoder().encode(text)], v = SPEC.findIndex(([, b, d]) => b * d >= bytes.length + 2) + 1;
  if (!v) throw Error("too long");
  const [ec, blocks, per] = SPEC[v - 1], cap = blocks * per, size = 17 + 4 * v;
  let bits = "0100" + bytes.length.toString(2).padStart(8, "0") + bytes.map((b) => b.toString(2).padStart(8, "0")).join("");
  bits += "0".repeat(Math.min(4, cap * 8 - bits.length)); bits += "0".repeat((8 - (bits.length % 8)) % 8);
  const data = bits.match(/.{8}/g).map((b) => parseInt(b, 2));
  for (let i = 0; data.length < cap; i++) data.push(i % 2 ? 17 : 236);
  const D = Array.from({ length: blocks }, (_, i) => data.slice(i * per, (i + 1) * per)), E = D.map((d) => check(d, ec)), stream = [];
  for (let i = 0; i < per; i++) D.forEach((d) => stream.push(d[i]));
  for (let i = 0; i < ec; i++) E.forEach((d) => stream.push(d[i]));
  const flow = stream.map((b) => b.toString(2).padStart(8, "0")).join("");
  const m = Array.from({ length: size }, () => Array(size).fill(null)), set = (x, y, b) => { if (x >= 0 && y >= 0 && x < size && y < size) m[y][x] = b; };
  for (const [cx, cy] of [[3, 3], [size - 4, 3], [3, size - 4]]) for (let y = -4; y <= 4; y++) for (let x = -4; x <= 4; x++) { const r = Math.max(Math.abs(x), Math.abs(y)); set(cx + x, cy + y, r !== 2 && r !== 4 ? 1 : 0); }
  if (v > 1) for (let y = -2; y <= 2; y++) for (let x = -2; x <= 2; x++) set(size - 7 + x, size - 7 + y, Math.max(Math.abs(x), Math.abs(y)) !== 1 ? 1 : 0);
  for (let i = 8; i < size - 8; i++) { m[6][i] ??= +!(i % 2); m[i][6] ??= +!(i % 2); }
  const format = (mask) => { const f = bch(mask, 0x537, 10) ^ 0x5412; for (let i = 0; i < 15; i++) { const b = (f >> i) & 1; if (i < 6) m[i][8] = b; else if (i < 8) m[i + 1][8] = b; else m[size - 15 + i][8] = b; if (i < 8) m[8][size - 1 - i] = b; else if (i === 8) m[8][7] = b; else m[8][14 - i] = b; } m[size - 8][8] = 1; };
  format(0);
  const free = [];
  for (let x = size - 1, up = 1; x > 0; x -= 2, up ^= 1) { if (x === 6) x--; for (let k = 0; k < size; k++) { const y = up ? size - 1 - k : k; for (const q of [x, x - 1]) if (m[y][q] === null) free.push([q, y]); } }
  const MASK = [(x, y) => (x + y) % 2, (x, y) => y % 2, (x) => x % 3, (x, y) => (x + y) % 3, (x, y) => (Math.floor(y / 2) + Math.floor(x / 3)) % 2, (x, y) => ((x * y) % 2) + ((x * y) % 3), (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2];
  const score = () => {
    let s = 0, dark = 0;
    for (const g of [m, m[0].map((_, i) => m.map((r) => r[i]))]) for (const r of g) { const t = r.join(""); for (const q of t.match(/0{5,}|1{5,}/g) ?? []) s += q.length - 2; for (let i = 0; i < size - 10; i++) if (/^(10111010000|00001011101)/.test(t.slice(i, i + 11))) s += 40; }
    for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) { dark += m[y][x]; if (x && y && m[y][x] === m[y - 1][x] && m[y][x] === m[y][x - 1] && m[y][x] === m[y - 1][x - 1]) s += 3; }
    return s + Math.floor(Math.abs((dark * 20) / (size * size) - 10)) * 10;
  };
  const lay = (k) => { free.forEach(([x, y], i) => (m[y][x] = +(flow[i] ?? 0) ^ +!MASK[k](x, y))); format(k); };
  let best = 0, low = 1 / 0;
  for (let k = 0; k < 8; k++) { lay(k); const s = score(); if (s < low) { low = s; best = k; } }
  lay(best);
  return m;
};
