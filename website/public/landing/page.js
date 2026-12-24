{
const $ = (id) => document.getElementById(id);
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

/* ---- the floor: islands sit on one isometric grid, i to the lower right, j to the upper right ---- */
const STEP = 9 / 11; // distance between islands, as a part of a picture's width
const at = (i, j) => [(i + j) * STEP * 0.7071, (i - j) * STEP * 0.3851];
const isle = (name, i, j, k, order) => {
  const [x, y] = at(i, j);
  return `<div class="isle" data-k="${k}" style="--x:${x};--y:${y};--z:${10 + i - j};--i:${order}">
    <img class="d" src="/landing/${name}-day.webp" alt="" decoding="async"><img class="n" src="/landing/${name}-night.webp" alt="" decoding="async"></div>`;
};
const link = (a, b, k, rent) => {
  const [x1, y1] = at(...a), [x2, y2] = at(...b), o = 0.115; // the floor is a little below the picture's middle
  const d = `M${x1 + 2} ${y1 + 2 + o}L${x2 + 2} ${y2 + 2 + o}`;
  return `<path class="${rent ? "rent" : ""}" data-k="${k}" d="${d}"/><path class="pulse" data-k="${k}" d="${d}"/>`;
};
const PLACES = [
  ["box", 0, 0, "box"], ["pc", 0, 1, "pc"], ["cafe", -1, 0, "cafe"], ["friend", 1, 0, "friend"], ["library", 0, -1, "library"],
  ["park", -1, 1, "park"], ["glass", 1, 1, "g1", 1], ["glass", 1, -1, "g2", 1], ["glass", 2, 0, "g3", 1], ["glass", -1, -1, "g4", 1],
];
const LINKS = { pc: [[0, 0], [0, 1]], cafe: [[0, 0], [-1, 0]], friend: [[0, 0], [1, 0]], library: [[0, 0], [0, -1]], park: [[-1, 0], [-1, 1]], g1: [[0, 1], [1, 1]], g2: [[1, 0], [1, -1]], g3: [[1, 0], [2, 0]], g4: [[0, -1], [-1, -1]] };
const world = (keep) => {
  const p = PLACES.filter((q) => keep.includes(q[3]));
  return `<svg class="net" viewBox="0 0 4 4">${p.filter((q) => LINKS[q[3]]).map((q) => link(...LINKS[q[3]], q[3], q[4])).join("")}</svg>` + p.map((q, n) => isle(q[0], q[1], q[2], q[3], n)).join("");
};
$("heroWorld").innerHTML = world(["box", "pc", "cafe", "friend", "library", "g1", "g4"]);
$("dayWorld").innerHTML = world(PLACES.map((q) => q[3]).filter((k) => k !== "g4"));

/* ---- one day of one computer ---- */
const DAY = [
  { t: "03:12", cam: [2.05, 0, 0], dark: 1, sky: "#0a1025", on: ["box"], h: "At night, it’s one small machine.", p: "This one never sleeps. It keeps your things, answers when you call, and wakes the others when they’re needed.", v: { machines: 1, places: 1, cores: 8, mem: 32 }, gpu: "None", own: 1, rent: 0 },
  { t: "08:40", cam: [1.32, 0.3, 0.2], dark: 0, sky: "#ebe8e1", on: ["box", "cafe", "park"], h: "Open your laptop, and it’s bigger.", p: "At a café, in a park, in another country. Wherever a machine of yours wakes up, it joins the same computer.", v: { machines: 3, places: 3, cores: 28, mem: 88 }, gpu: "Laptop", own: 3, rent: 0 },
  { t: "17:55", cam: [1.28, 0.02, 0.22], dark: 0, sky: "#f1dcc9", on: ["box", "cafe", "park", "pc"], h: "Turn on the gaming PC. Now it can think.", p: "Your computer just got a graphics card. Everything you’ve built can use it, on every screen you have, until you switch it off.", v: { machines: 4, places: 3, cores: 44, mem: 152 }, gpu: "24 GB", own: 5, rent: 0 },
  { t: "19:30", cam: [1.22, 0, 0.12], dark: 1, sky: "#1a1a3d", on: ["box", "cafe", "park", "pc", "friend", "library"], h: "It was never about one house.", p: "Your parents’ PC keeps a second copy of the photos. A friend lends you theirs. Many homes, one computer, and everyone holds their own key.", v: { machines: 6, places: 5, cores: 68, mem: 216 }, gpu: "36 GB", own: 7, rent: 0 },
  { t: "21:00", cam: [1, 0, 0], dark: 1, sky: "#0d1c4d", on: ["box", "cafe", "park", "pc", "friend", "library", "g1", "g2", "g3"], h: "Then three hundred people show up.", p: "More than your machines can take. So it borrows some, as many as you allow, and nobody waits.", v: { machines: 30, places: 8, cores: 452, mem: 1752 }, gpu: "612 GB", own: 7, rent: 9, bill: "24 machines" },
  { t: "21:22", cam: [1.22, 0, 0.12], dark: 1, sky: "#0a1025", on: ["box", "cafe", "park", "pc", "friend", "library"], h: "And gives them back.", p: "Nothing moved. The address never changed. You paid for twenty-two minutes, and your computer is the size of your life again.", v: { machines: 6, places: 5, cores: 68, mem: 216 }, gpu: "36 GB", own: 7, rent: 0, bill: "22 minutes" },
];
$("say").innerHTML = DAY.map((s) => `<article><h2>${s.h}</h2><p>${s.p}</p></article>`).join("");
$("meter").innerHTML = Array.from({ length: 16 }, (_, i) => `<i class="${i > 6 ? "r" : ""}"></i>`).join("");
const pin = document.querySelector(".size .pin"), says = [...$("say").children], cells = [...$("meter").children];
const parts = [...$("dayWorld").querySelectorAll("[data-k]")];
const calm = matchMedia("(prefers-reduced-motion:reduce)").matches;
const shown = { machines: 1, places: 1, cores: 8, mem: 32 };
const count = (k, to) => {
  const from = shown[k], t0 = performance.now(), el = $("v-" + k);
  shown[k] = to;
  const step = (t) => {
    if (shown[k] !== to) return;
    const q = calm ? 1 : clamp((t - t0) / 700, 0, 1), e = 1 - (1 - q) ** 3;
    el.textContent = Math.round(from + (to - from) * e).toLocaleString("en-US");
    if (q < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
};
let now = -1;
const show = (n) => {
  if (n === now) return;
  now = n;
  const s = DAY[n];
  pin.classList.toggle("dark", !!s.dark);
  pin.style.setProperty("--sky", s.sky);
  $("dayWorld").style.transform = `scale(${s.cam[0] * (innerWidth < 861 && s.rent ? 0.84 : 1)}) translate(calc(var(--w)*${s.cam[1] - (innerWidth < 861 && s.rent ? 0.3 : 0)}), calc(var(--w)*${s.cam[2]}))`;
  says.forEach((a, i) => { a.classList.toggle("on", i === n); a.setAttribute("aria-hidden", i !== n); });
  parts.forEach((e) => e.classList.toggle("off", !s.on.includes(e.dataset.k)));
  Object.entries(s.v).forEach(([k, v]) => count(k, v));
  $("sTime").textContent = s.t;
  $("v-gpu").textContent = s.gpu;
  $("v-rent").textContent = s.bill ?? "Nothing";
  $("v-rent").classList.toggle("live", s.rent > 0);
  cells.forEach((c, i) => c.classList.toggle("on", i < 7 ? i < s.own : i - 7 < s.rent));
};
show(0);

/* ---- one app, four places ---- */
const CODE = [
  ["i", 'import { app } from "daedalus"'], ["i", ""], ["", '<b>export default</b> app(<u>"coach"</u>, d => ({'],
  [0, '  watch:    d.on(<u>"gaming-pc"</u>, readTheGame),'], [1, '  remember: d.store(<u>"every-game"</u>),'], [2, '  think:    d.model(<u>"large"</u>),'], [3, '  speak:    d.screens(<u>"phone"</u>, <u>"kitchen"</u>),'],
  ["", "}))"],
];
$("code").innerHTML = CODE.map(([k, l]) => (typeof k === "number" ? `<button data-p="${k}">${l}</button>` : `<div>${k === "i" ? `<i>${l}</i>` : l}</div>`)).join("");
const PARTS = [["pc", "Watches", "beside the game", 0, 0], ["box", "Remembers", "on the one that never sleeps", 46, 0], ["glass", "Thinks", "wherever a big card is free", 0, 52], ["park", "Speaks", "on the screen you’re holding", 46, 52]];
$("parts").innerHTML = PARTS.map(([n, a, b, x, y], i) => `<figure data-p="${i}" style="left:${x}%;top:${y}%"><img src="/landing/${n}-day.webp" alt="" loading="lazy"><figcaption>${a}<span>${b}</span></figcaption></figure>`).join("");
const pick = (n) => document.querySelectorAll("[data-p]").forEach((e) => e.classList.toggle("on", +e.dataset.p === n));
let turn = 0, held = calm;
pick(0);
setInterval(() => { if (!held) pick((turn = (turn + 1) % 4)); }, 2400);
document.querySelectorAll("[data-p]").forEach((e) => ["pointerenter", "focus", "click"].forEach((v) => e.addEventListener(v, () => { held = true; pick((turn = +e.dataset.p)); })));
$("build").addEventListener("pointerleave", () => { held = calm; });

/* ---- made with it ---- */
const CASES = [
  ["Sankofa", ["apps/sankofa.svg"], "Handwriting from the 1800s, read for historians at Harvard.", "They drop in a scanned page, and a gaming PC in somebody’s home reads it with a model made for old handwriting. They correct what it missed, and the archive becomes something they can search.", [["library", "A scan goes in", "Cambridge"], ["box", "Kept and queued", "the machine that stays on"], ["pc", "Read", "a gaming PC, between games"]]],
  ["Lintel", ["apps/lintel.svg"], "Scan a room with your phone, then furnish it in 3D.", "The phone measures the room. The gaming PC turns a photo of a chair into a chair you can place. When a step needs a bigger model than the house has, it borrows one.", [["park", "Measured", "with a phone"], ["pc", "Made into 3D", "at home"], ["glass", "Described", "with a borrowed model"]]],
  ["League of Legends and Age of Empires", ["icon-league-of-legends.svg", "icon-age-of-empires.svg"], "A coach that sees the game you’re playing.", "A small reader sits beside the game. The machine that stays on remembers every match. Claude puts the two together and tells you what to do next, while you play.", [["pc", "Watched", "beside the game"], ["box", "Remembered", "every match so far"], ["cafe", "Talked through", "by Claude, on any screen"]]],
];
$("cases").innerHTML = CASES.map(([n, ic, h, p, r]) => `<article class="case"><div><small>${ic.map((s) => `<img src="/landing/${s}" alt="">`).join("")}${n}</small><h3>${h}</h3><p>${p}</p></div>
  <div class="route"><svg viewBox="0 0 300 100" class="net" aria-hidden="true"><path d="M50 58H250" style="stroke-width:1.1"/><path class="pulse" d="M50 58H250" style="stroke-width:1.4;stroke-dasharray:4 54;animation-name:go2"/></svg>${r.map(([s, a, b]) => `<figure><img src="/landing/${s}-day.webp" alt="" loading="lazy"><figcaption>${a}<span>${b}</span></figcaption></figure>`).join("")}</div></article>`).join("");
document.head.insertAdjacentHTML("beforeend", "<style>@keyframes go2{to{stroke-dashoffset:-58}}</style>");

/* ---- one address for every AI ---- */
const THINGS = [
  ["League of Legends", 1, ["league.now", "league.match", "league.history", "league.screen"], "“Should I take the dragon or push top?”"],
  ["Age of Empires II", 0, ["aoe.now", "aoe.match", "aoe.history"], "“Why did I lose that one?”"],
  ["Books", 1, ["books.search", "books.send_to_ereader", "books.shelves"], "“Put the next one in the series on my Kindle.”"],
  ["Money", 0, ["money.accounts", "money.categorise", "money.net_worth"], "“How much did we spend on food this month?”"],
  ["Home", 0, ["home.rooms", "home.lights", "home.camera"], "“Did I leave the lights on?”"],
  ["Your own app", 0, ["yours.anything"], "“You built it on Sunday. It already knows how to use it.”"],
];
$("switches").innerHTML = THINGS.map((t, i) => `<label><em>${t[0]}</em><input type="checkbox" role="switch" id="sw${i}" ${t[1] ? "checked" : ""}></label>`).join("");
const tools = (last) => {
  const on = THINGS.filter((_, i) => $("sw" + i).checked), want = on.flatMap((t) => t[2]), box = $("chips");
  [...box.children].forEach((c) => { if (!want.includes(c.textContent)) c.remove(); });
  const have = [...box.children].map((c) => c.textContent);
  want.filter((w) => !have.includes(w)).forEach((w) => { const s = document.createElement("span"); s.textContent = w; box.append(s); });
  $("count").textContent = want.length === 1 ? "1 tool" : `${want.length} tools`;
  const say = last !== undefined && $("sw" + last).checked ? THINGS[last] : on.at(-1);
  $("ask").textContent = say ? say[3] : "Nothing is on, so it can’t touch anything.";
};
THINGS.forEach((_, i) => $("sw" + i).addEventListener("change", () => tools(i)));
tools(0);

/* ---- a week: 84 bars of two hours ---- */
const bars = Array.from({ length: 84 }, (_, i) => {
  const h = (i % 12) * 2, d = Math.floor(i / 12), wave = [6, 5, 5, 6, 14, 20, 18, 22, 25, 34, 40, 20][i % 12] + ((i * 37) % 9);
  let v = wave * (d > 4 ? 1.12 : 1);
  if (d === 3 && h >= 18 && h <= 20) v = h === 18 ? 78 : 97;
  if (d === 5 && h >= 14 && h <= 18) v = [62, 86, 70][(h - 14) / 2];
  const o = Math.min(v, 47);
  return `<i style="--o:${o.toFixed(1)};--r:${(v - o).toFixed(1).replace(/^0\.0$/, "0")}"></i>`;
}).join("");
$("week").innerHTML = bars + "<hr><s>All your machines can do</s>";

/* ---- the town ---- */
const RATIO = 125 / 30;
const far = document.querySelectorAll(".far"), near = document.querySelector(".near"), arcs = $("arcs"), lines = document.querySelectorAll(".lines h2");
const spots = [[1300, 825]];
for (let i = -4; i <= 4; i++) for (let j = -4; j <= 4; j++) { if ((i || j) && (i * 5 + j * 3 + 40) % 4 !== 1) spots.push([1300 + (i * 23 + j * 20.6) * 0.7071 * 20.8, 825 + (i * 23 - j * 20.6) * 0.3851 * 20.8]); }
spots.sort((p, q) => Math.hypot(p[0] - 1300, (p[1] - 825) * 1.8) - Math.hypot(q[0] - 1300, (q[1] - 825) * 1.8));
const gap = (s, x, y) => Math.hypot(s[0] - x, s[1] - y) + (Math.abs(s[0] - x) < 90 ? 900 : 0);
arcs.innerHTML = spots.slice(1).map(([x, y], n) => { const [a, b] = spots.slice(0, n + 1).reduce((m, s) => (gap(s, x, y) < gap(m, x, y) ? s : m)); return `<path pathLength="1" d="M${a} ${b}Q${(a + x) / 2} ${(b + y) / 2 - 60 - Math.hypot(x - a, y - b) * 0.2} ${x} ${y}"/>`; }).join("");
const arcPaths = [...arcs.children];
const ramp = (v, a, b) => clamp((v - a) / (b - a), 0, 1);

let lastY = 0;
const frame = () => {
  const vh = innerHeight, a = $("size").getBoundingClientRect(), b = $("town").getBoundingClientRect();
  show(clamp(Math.floor(((-a.top + vh * 0.35) / (a.height - vh)) * DAY.length), 0, DAY.length - 1));
  const q = clamp(-b.top / (b.height - vh), 0, 1);
  if (b.top < vh && b.bottom > 0) {
    const z = RATIO ** (1 - ramp(q, 0, 0.62) ** 0.8 * 1);
    far.forEach((e) => (e.style.transform = `scale(${z})`));
    arcs.style.transform = `scale(${z})`;
    near.style.transform = `scale(${z / RATIO})`;
    near.style.opacity = ramp(z / RATIO, 0.55, 0.85);
    far[1].style.opacity = ramp(q, 0.62, 0.84);
    arcPaths.forEach((p, n) => (p.style.strokeDashoffset = 1 - ramp(q, 0.64 + n * 0.0045, 0.69 + n * 0.0045)));
    const w = [ramp(q, -0.1, 0.0) * (1 - ramp(q, 0.26, 0.32)), ramp(q, 0.34, 0.4) * (1 - ramp(q, 0.6, 0.66)), ramp(q, 0.72, 0.8)];
    document.querySelector(".veil").style.opacity = 1 - ramp(q, 0.66, 0.86) * 0.5;
    lines.forEach((l, i) => (l.style.opacity = w[i]));
  }
  const mid = 40, darkNav = (a.top < mid && a.bottom > mid && DAY[now].dark) || b.top < mid;
  $("nav").classList.toggle("dark", !!darkNav);
  const pinned = scrollY < 40 || (a.top < mid && a.bottom > vh * 0.9) || b.top < mid;
  const paper = $("build").getBoundingClientRect(), door = $("ai").getBoundingClientRect(), white = [paper, door].some((r) => r.top < mid && r.bottom > mid);
  if (Math.abs(scrollY - lastY) > 4) { $("nav").classList.toggle("hide", !pinned && scrollY > lastY); lastY = scrollY; }
  $("nav").style.background = pinned ? "transparent" : white ? "#fbfaf7" : "#ebe8e1";
};
let queued = 0;
const ask = () => { if (!queued) queued = requestAnimationFrame(() => { queued = 0; frame(); }); };
addEventListener("scroll", ask, { passive: true });
addEventListener("resize", ask);
frame();
}
