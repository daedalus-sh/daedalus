// The page itself: the story the scroll tells with a flock of birds, one for each computer, and the
// door a real second machine comes in by. Its bird flies from its own screen to this one.
import { C, paint, bird, says, dotted } from "/landing/birds.js";
import { Hill, River } from "/landing/hill.js";
import { nextDoor, host, join, code } from "/landing/links.js";

const $ = (id) => document.getElementById(id);
const calm = matchMedia("(prefers-reduced-motion:reduce)").matches, touch = matchMedia("(pointer:coarse)").matches;
const guest = location.hash.match(/^#(w=)?([A-Z2-9]{8})$/);
const html = (s) => String(s).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
const ua = navigator.userAgent, little = Math.min(screen.width, screen.height) < 600;
const NAME = /iPhone/.test(ua) ? "iPhone" : /iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 2) ? "iPad" : /Android/.test(ua) ? (little ? "Android phone" : "Android tablet") : /Macintosh/.test(ua) ? "Mac" : /CrOS/.test(ua) ? "Chromebook" : /Windows/.test(ua) ? "Windows PC" : /Linux/.test(ua) ? "Linux computer" : "computer";
const news = (s) => { $("news").textContent = s; };

/* ---- the flock: where each bird stands, on a wide screen and on a tall one ---- */
const YOURS = [
  { name: "Home server", os: "NixOS", has: "64 GB memory", runs: ["Photos", "Films", "Notes", "Home Assistant"], wide: [[0.44, 1], [0.43, 1]], tall: [[0.17, 1], [0.34, 1]] },
  { name: "MacBook Pro", os: "macOS", has: "48 GB memory", runs: ["Coding agents"], wide: [[0.56, 1], [0.485, 2]], tall: [[0.4, 1], [0.46, 2]] },
  { name: "Gaming PC", os: "Windows", has: "24 GB graphics card", runs: ["AI models"], wide: [[0.68, 1], [0.575, 1]], tall: [[0.62, 1], [0.66, 1]] },
  { name: "Old laptop", os: "Ubuntu", has: "8 GB memory", runs: ["Backups"], wide: [[0.8, 1], [0.63, 2]], tall: [[0.85, 1], [0.62, 2]] },
].map((b, i) => ({ ...b, n: i, on: i < 1, left: i === 3 }));
const THEIRS = [
  { name: "Your parents’ PC", wide: [0.12, 1], tall: [0.1, 2] }, { name: "Their tablet", wide: [0.2, 2], tall: [0.24, 2] },
  { name: "A friend’s spare PC", wide: [0.79, 1], tall: [0.84, 2], left: true }, { name: "Your friend’s laptop", wide: [0.875, 2], tall: [0.93, 1], left: true },
].map((b, i) => ({ ...b, n: i + 7, on: true, side: i < 2 ? "left" : "right" }));

const hill = new Hill($("hill"), { calm, alone: !!guest }), night = guest ? null : new Hill($("night"), { night: true, calm });
hill.homes = [[0.525, 0], [0.16, 0.2], [0.83, 0.4]];
if (night) night.birds = YOURS.slice(0, 3).map((b, i) => ({ n: i, on: false, left: i === 2, at: [0.64 + i * 0.07, 1] }));
const nest = () => night?.birds.forEach((b, i) => { b.at = [night.small ? 0.5 + i * 0.15 : 0.64 + i * 0.07, 1]; });
const URUS = ["Home server", "MacBook Pro", "Gaming PC", "Old laptop", "Phone", "Your parents’ PC", "Their tablet", "A friend’s spare PC", "A borrowed one"].map((name) => ({ name }));
const bend = guest ? null : new River($("bend"), { calm, birds: URUS });
if (bend) $("urus").innerHTML = URUS.map((b) => `<button aria-label="${b.name}"><span>${b.name}</span></button>`).join("");
const stand = () => URUS.forEach((b, i) => { const e = $("urus").children[i], S = bend.S; e.style.cssText = `left:${b.x * S}px;top:${b.y * S}px;width:${20 * S}px;height:${21 * S}px`; e.onclick = () => bend.sing(i); });
let step = -1, real = []; // real: birds of machines that joined this page
const place = (b) => (hill.small ? b.tall : b.wide);
const from = (b, side) => { const [, y] = hill.spot(0.5, 1); b.x = side === "left" ? -30 - Math.random() * 60 : hill.W + 10 + Math.random() * 90; b.y = y - 40 - Math.random() * hill.H * 0.3; return b; };
const lent = () => { // machines nobody here owns: many, behind and in front of yours
  const out = [], per = hill.small ? 7 : 17;
  for (let r = 0; r < 3; r++) for (let i = 0; i < per; i++) {
    const x = (i + 0.5 + (r % 2) * 0.4 + Math.sin(i * 7.3 + r * 2.1) * 0.16) / per;
    if (r && [...YOURS.map((b) => place(b)[1]), ...THEIRS.map(place)].some(([X, R]) => R === r && Math.abs(X - x) * hill.W < 21)) continue;
    if (x < 0.97) out.push(from({ n: 20 + out.length, on: true, lent: true, at: [x, r], left: Math.sin(i * 3.1 + r) > 0.2, wait: Math.random() * 1.1 }, x < 0.35 ? "left" : "right"));
  }
  return out;
};
const go = (s) => {
  if (s === step || !hill.W) return;
  const was = step; step = s;
  document.querySelectorAll(".say").forEach((e, i) => e.classList.toggle("on", i === s));
  const near = s >= 3 ? 1 : 0;
  YOURS.forEach((b, i) => { b.at = place(b)[near]; const on = s >= 2 || i === 0; if (on !== b.on && (was < 2) !== (s < 2)) { if (on && !calm) { b.hop = 8 + i * 5; b.sing = 0.6 + i * 0.4; } b.on = on; } });
  const have = hill.birds.filter((b) => !YOURS.includes(b) && !real.includes(b) && !b.off);
  const theirs = have.filter((b) => !b.lent), more = have.filter((b) => b.lent);
  if (near && !theirs.length) theirs.push(...THEIRS.map((b) => from({ ...b, at: place(b), off: null, gone: false }, b.side)));
  if (s === 4 && !more.length) more.push(...lent());
  if (!near) theirs.forEach((b) => { b.off = b.side; });
  if (s !== 4) more.forEach((b) => { b.off = b.at[0] < 0.35 ? "left" : "right"; b.wait = calm ? 0 : Math.random() * 0.8; });
  const left = hill.birds.filter((b) => b.off && !theirs.includes(b) && !more.includes(b));
  hill.birds = (calm ? [...more, ...theirs, ...YOURS, ...real] : [...left, ...more, ...theirs, ...YOURS, ...real]).filter((b) => !(calm && b.off));
  buttons(); rows();
};
const progress = () => { const r = $("sky").getBoundingClientRect(), room = r.height - $("stage").offsetHeight; return Math.max(0, Math.min(5, (-r.top / room) * 5)); };
const scrolled = () => { const p = progress(); hill.day = 0.35 + p * 0.11; go(p < 0.5 ? 0 : Math.min(5, Math.floor(p + 0.35))); };

/* ---- birds you can touch ---- */
let touchable = [];
const buttons = () => {
  touchable = [...YOURS, ...hill.birds.filter((b) => b.name && !b.off && !YOURS.includes(b))];
  $("hits").innerHTML = touchable.map((b) => `<button aria-label="${html(b.name)}"><span>${html(b.name)}</span></button>`).join("");
  [...$("hits").children].forEach((e, i) => (e.onclick = () => press(touchable[i])));
};
const press = (b) => {
  if (b.link) { home(b); return; }
  if (YOURS.includes(b)) return toggle(b);
  b.hop = 8; b.sing = 0.8;
};
const toggle = (b) => { b.on = !b.on; b.hop = 8; if (b.on) b.sing = 0.8; pick = YOURS.indexOf(b); rows(); };
const follow = () => {
  const S = hill.S;
  touchable.forEach((b, i) => { const e = $("hits").children[i]; if (!e) return; const s = e.style; s.display = b.fly ? "none" : ""; s.width = 20 * S + "px"; s.height = 21 * S + "px"; s.transform = `translate(${Math.round(b.x * S)}px,${Math.round(b.y * S)}px)`; });
  const [x, y, R] = hill.sunAt, s = $("sun").style; s.left = (x - R) * S + "px"; s.top = (y - R) * S + "px"; s.width = s.height = R * 2 * S + "px";
};

/* ---- the list of computers ---- */
let pick = 0;
const small = (b, w) => `<canvas width="28" height="23" style="width:${w}px" data-b="${b.n}"></canvas>`;
const rows = () => {
  if (guest) return;
  const key = document.activeElement?.id, f = YOURS[pick];
  $("count").textContent = `${YOURS.filter((b) => b.on).length} of 4 awake`;
  $("list").innerHTML = YOURS.map((b, i) => `<button class="pc" id="r${i}" aria-pressed="${i === pick}">${small(b, 56)}<span>${b.name}<small>${b.runs.join(", ")}</small></span><em class="${b.on ? "a" : ""}">${b.on ? "awake" : "asleep"}</em></button>`).join("");
  $("one").innerHTML = `${small(f, 112)}<div><h3>${f.name}</h3><small>${f.on ? "Awake now" : "Asleep. It wakes when you need it."}</small></div><dl><dt>System</dt><dd>${f.os}</dd><dt>Has</dt><dd>${f.has}</dd><dt>Runs</dt><dd>${f.runs.join(", ")}</dd></dl><button class="btn quiet" id="tog">${f.on ? "Let it sleep" : "Wake it"}</button>`;
  YOURS.forEach((b, i) => ($(`r${i}`).onclick = () => { pick = i; rows(); }));
  $("tog").onclick = () => toggle(YOURS[pick]);
  document.querySelectorAll("[data-b]").forEach((c) => { const g = c.getContext("2d"), b = YOURS[c.dataset.b]; bird(g, b.on ? "awake" : "asleep", 1, 1, { on: "up" }); if (!b.on) says(g, "z", 2, 1, false, 1); });
  if (key && /^(r\d|tog)$/.test(key)) $(key)?.focus({ preventScroll: true });
};

/* ---- one address for every AI ---- */
const THINGS = [
  ["League of Legends", 1, 4, "“Should I take the dragon or push top?”"], ["Books", 1, 3, "“Put the next one in the series on my reader.”"],
  ["Money", 0, 3, "“How much did we spend on food this month?”"], ["Age of Empires", 0, 3, "“Why did I lose that one?”"],
  ["Home", 0, 3, "“Did I leave the lights on?”"], ["Your own app", 0, 1, "“You built it on Sunday. It already knows how to use it.”"],
];
const things = $("things");
things.innerHTML = THINGS.map(([n, on, k], i) => `<button data-i="${i}" aria-pressed="${!!on}"><span>${n}</span><i aria-hidden="true"></i><small>${k} tool${k > 1 ? "s" : ""}</small></button>`).join("");
const ask = (i) => {
  const on = [...things.children].filter((b) => b.getAttribute("aria-pressed") === "true"), n = on.reduce((a, b) => a + THINGS[b.dataset.i][2], 0);
  const q = i !== undefined && things.children[i].getAttribute("aria-pressed") === "true" ? i : on.at(-1)?.dataset.i;
  $("ask").textContent = n ? `Your AI can use ${n === 1 ? "1 tool" : `${n} tools`} right now. ${THINGS[q][3]}` : "Nothing is on, so it can’t touch anything.";
};
things.addEventListener("click", (e) => { const b = e.target.closest("button"); if (!b) return; b.setAttribute("aria-pressed", b.getAttribute("aria-pressed") !== "true"); ask(b.dataset.i); });
ask(0);

/* ---- a real second machine ---- */
const INVITE = touch && little ? "Add another computer" : "Try it with your phone";
$("add").textContent = INVITE;
const X = `<button class="x" aria-label="Close"><svg width="18" height="18" viewBox="0 0 9 9" fill="none" stroke="currentColor" aria-hidden="true"><path d="M1 1l7 7M8 1L1 8"/></svg></button>`;
let state = "shut", room = null, asking = false, tray, gone = "";
const base = location.origin + location.pathname;
const title = (s) => { $("title").textContent = s; };
const door = async (s = state) => {
  state = s;
  const el = $("door"), near = touch && little ? "" : `<button class="btn quiet small" id="near">Open a second window here</button>`;
  $("add").setAttribute("aria-expanded", s !== "shut"); el.hidden = s === "shut";
  if (s === "shut") return;
  let h = "";
  if (s === "wait") h = `<h3>One moment.</h3><p>Opening a door for the other computer.</p>`;
  if (s === "trying") h = `<h3>Someone’s here.</h3><p>Looking for a direct line between the two.</p>`;
  if (s === "apart") h = `<h3>These two can’t reach each other.</h3><p>Their networks don’t allow a direct line. Put both on the same Wi-Fi and try again.</p><button class="btn small" id="more">Try again</button>${near}`;
  if (s === "away") h = `<h3>Other computers can’t join right now.</h3><p>The meeting point can’t be reached.${near ? " A window on this one works the same way." : ""}</p>${near}`;
  if (s === "open") {
    const { qr } = await import("/landing/qr.js"), url = `${base}#${room.code}`, m = qr(url), n = m.length;
    if (state !== "open") return;
    const d = m.map((r, y) => r.map((b, x) => (b ? `M${x} ${y}h1v1h-1z` : "")).join("")).join("");
    h = `<h3>${touch ? "Open this on the other one." : "Point your phone at this."}</h3><p>It joins in the browser, and its bird flies over here. There’s nothing to install.</p><svg class="qr" viewBox="0 0 ${n} ${n}" role="img" aria-label="QR code for ${html(url)}" shape-rendering="crispEdges"><path d="${d}" fill="#161616"/></svg><p class="adr">${html(url.replace(/^https?:\/\//, "").replace(/#.*/, ""))}#<b>${room.code}</b></p>${touch && navigator.share ? `<button class="btn small" id="send">Send the link</button>` : ""}${near}`;
  }
  if (s === "in") h = `<h3>${html(real.at(-1).name)} is in.</h3><p>Tap its bird to send it home, or tap it over there to call it back.</p><ul>${real.map((b) => `<li><span>${html(b.name)}</span><em>${b.away ? "on its own screen" : "here"}</em></li>`).join("")}</ul>${real.length < 2 ? `<button class="btn quiet small" id="more">Add one more</button>` : ""}`;
  if (s === "left") h = `<h3>${html(gone)} left.</h3><p>Nothing broke. The others carry on.</p><button class="btn small" id="more">Add another computer</button>`;
  el.innerHTML = X + h;
};
const over = (b) => { // the guest's bird comes in from the side of the screen
  if (!b.away) return;
  b.away = false; b.off = null; b.gone = false; b.fly = false; b.at = [(hill.small ? [0.28, 0.74] : [0.33, 0.27])[real.indexOf(b)] ?? 0.3, 2]; from(b, "right"); b.x = hill.W + 24;
  b.land = () => { b.hop = 8; b.sing = 1.4; YOURS.filter((y) => y.on).forEach((y, i) => setTimeout(() => { y.sing = 0.8; }, 700 + i * 260)); };
  if (!hill.birds.includes(b)) hill.birds.push(b);
  buttons(); if (state === "in") door();
};
const home = (b) => { if (b.away) return; b.away = true; b.off = "right"; b.sing = 0; setTimeout(() => b.link.send({ t: "back" }), calm ? 0 : 1100); buttons(); if (state === "in") door(); };
const arrive = (link) => {
  if (real.length >= 2) { link.send({ t: "full" }); return; }
  let b;
  link.receive = (m) => {
    if (!m || typeof m !== "object") return;
    if (m.t === "hi" && !b) {
      b = { n: 5 + real.length, name: String(m.name ?? "Another computer").slice(0, 24), on: true, away: true, link, at: [0.3, 2] };
      real.push(b); link.send({ t: "in", name: NAME });
      news(`${b.name} joined.`); title(real.length === 1 ? "This is one computer\u00a0now." : "Three machines. One\u00a0computer.");
      $("ran").textContent = "You just ran one: that bird came from the other screen, and it can go back."; $("add").textContent = "Who’s here"; door("in");
      if (progress() > 5 || progress() < 0.5) scrollTo({ top: 0, behavior: calm ? "auto" : "smooth" });
    }
    if (m.t === "over" && b) over(b);
  };
  link.gone = () => {
    if (!b) return;
    real = real.filter((r) => r !== b); gone = b.name; b.off = "right"; buttons();
    news(`${b.name} left.`); if (!real.length) { title("It left, and nothing\u00a0broke."); $("add").textContent = INVITE; }
    if (state !== "shut") door(real.length ? "in" : "left");
  };
  link.send({ t: "ok" });
};
const knock = async () => {
  if (room?.ok) return door("open");
  door("wait"); if (asking) return;
  asking = true;
  try {
    room = { ...(await host({ arrive, trying: () => { if (state !== "shut") door("trying"); }, failed: () => door("apart"), closed: () => { if (room) room.ok = false; if (state === "open") door("away"); } })), ok: true };
    if (state === "wait") door("open");
  } catch { if (state === "wait") door("away"); }
  asking = false;
};
const beside = () => {
  tray ??= { code: code() }; tray.ch ??= nextDoor(tray.code, true, arrive);
  const w = 420, h = Math.min(640, Math.round(outerHeight * 0.72)), free = screen.availWidth - (screenX + outerWidth);
  window.open(`${location.pathname}#w=${tray.code}`, "_blank", `popup,width=${w},height=${h},left=${free > 300 ? screenX + outerWidth + 8 : screenX + outerWidth - w - 48},top=${screenY + Math.round((outerHeight - h) * 0.6)}`);
};
$("add").addEventListener("click", () => (state !== "shut" ? door("shut") : real.length ? door("in") : knock()));
$("door").addEventListener("click", (e) => {
  const b = e.target.closest("button"); if (!b) return;
  if (b.classList.contains("x")) { door("shut"); $("add").focus({ preventScroll: true }); }
  else if (b.id === "near") beside();
  else if (b.id === "more") knock();
  else if (b.id === "send") navigator.share({ url: `${base}#${room.code}` }).catch(() => {});
});
addEventListener("keydown", (e) => { if (e.key === "Escape" && state !== "shut") { door("shut"); $("add").focus({ preventScroll: true }); } });

/* ---- being that other machine ---- */
const here = (h, p, more = "") => { const el = $("here"); el.hidden = false; el.innerHTML = `<h1>${h}</h1><p>${p}</p>${more}`; };
const SEE = `<a class="btn" href="/">See what this is</a>`;
const visit = async () => {
  const me = { n: 1, name: `This ${NAME}`, on: true, at: [0.5, 2] };
  hill.birds = [me]; here("Joining.", "Looking for the other screen.");
  touchable = [me]; $("hits").innerHTML = `<button aria-label="Your bird"></button>`;
  let link, there = "", out = false;
  const send = () => { if (!link || out || me.off) return; me.off = "right"; me.sing = 0; out = true; setTimeout(() => link.send({ t: "over" }), calm ? 0 : 1100); told(); };
  const told = () => here(out ? `It’s on the ${html(there)}\u00a0now.` : `This ${NAME} is part of it\u00a0now.`, out ? "Tap it on that screen, and it comes home." : "Tap your bird. It flies to the other screen.");
  const back = () => { out = false; me.off = null; me.gone = false; from(me, "right"); if (!hill.birds.includes(me)) hill.birds.push(me); me.land = () => { me.hop = 8; me.sing = 1; }; told(); };
  $("hits").onclick = send;
  const met = (l) => {
    link = l;
    l.receive = (m) => {
      if (m?.t === "in") { there = String(m.name ?? "other screen").slice(0, 24); told(); me.sing = 1; setTimeout(send, 1600); }
      if (m?.t === "back" && out) back();
      if (m?.t === "full") here("It’s full.", "Three machines is the most this page takes.", SEE);
    };
    l.gone = () => { link = null; if (out) back(); here("The other one\u00a0left.", "Nothing broke, and your bird is home.", SEE); };
    l.send({ t: "hi", name: NAME });
  };
  if (guest[1]) return void nextDoor(guest[2], false, met);
  try { met(await join(guest[2])); } catch (e) {
    const why = { apart: ["These two can’t reach each\u00a0other.", "Their networks don’t allow a direct line. Put both on the same Wi-Fi and open the link again."], full: ["It’s full.", "Three machines is the most this page takes."], away: ["Can’t reach the meeting\u00a0point.", "Try the link again in a minute."] }[e.message] ?? ["That code has run\u00a0out.", "Ask the other screen for a new one."];
    here(...why, SEE);
  }
};

/* ---- a sun that knows a flag ---- */
let flag = 0, typed = "";
$("sun").addEventListener("click", () => { flag = flag ? 0 : 1; if (calm) hill.flag = flag; });
addEventListener("keydown", (e) => { typed = (typed + e.key.toLowerCase()).slice(-3); if (typed === "uru" || typed === "urú") $("sun").click(); });

/* ---- keep it drawn ---- */
const pics = [...document.querySelectorAll("[data-pic]")], shown = new Map();
const pic = (c) => { const i = shown.get(c); if (i?.complete) dotted(c, i); };
const see = new Set(), io = new IntersectionObserver((es) => es.forEach((e) => {
  if (e.isIntersecting) see.add(e.target); else see.delete(e.target);
  if (e.isIntersecting && e.target.dataset.pic && !shown.has(e.target)) { const i = new Image(); shown.set(e.target, i); i.onload = () => pic(e.target); i.src = e.target.dataset.pic; }
}), { rootMargin: "200px" });
const all = () => {
  paint(); hill.size(); night?.size(); nest(); if (bend) { bend.size(); bend.frame(0); stand(); }
  const s = step; step = -1; hill.birds = hill.birds.filter((b) => !b.lent);
  if (guest) { if (hill.birds[0] && !hill.birds[0].off) hill.birds[0].x = undefined; }
  else { YOURS.concat(real, hill.birds).forEach((b) => { if (!b.off && !b.away) b.x = undefined; }); hill.birds = hill.birds.filter((b) => YOURS.includes(b) || real.includes(b)); go(s < 0 ? 0 : s); scrolled(); hill.houses = step >= 3 ? 1 : 0; }
  hill.frame(0); night?.frame(0); if (hill.W) follow(); pics.forEach(pic); rows();
};
let last = performance.now(), wide = 0, tall = 0;
const tick = (t) => {
  requestAnimationFrame(tick);
  if (t - last < 48) return; // about twenty pictures a second suits pixels, and costs little
  const dt = Math.min(0.1, (t - last) / 1000); last = t;
  if (hill.flag !== flag) hill.flag = Math.max(0, Math.min(1, hill.flag + (flag ? 1 : -1) * dt * 1.1));
  const up = step >= 3 ? 1 : 0; if (hill.houses !== up) hill.houses = Math.max(0, Math.min(1, hill.houses + (up ? 1 : -1) * dt * 0.9));
  if (see.has($("hill"))) {
    hill.frame(dt); const n = hill.birds.length; hill.birds = hill.birds.filter((b) => !b.gone);
    if (n !== hill.birds.length && !guest) buttons();
    follow();
  }
  if (bend && see.has($("bend"))) bend.frame(dt);
  if (night && see.has($("night"))) night.frame(dt);
};
if (guest) visit();
all();
[$("hill"), $("night"), $("bend"), ...pics].forEach((c) => io.observe(c));
if (!guest) addEventListener("scroll", () => { scrolled(); if (calm) { hill.houses = step >= 3 ? 1 : 0; hill.frame(0); follow(); } }, { passive: true });
new ResizeObserver(() => { const b = $("stage"); if (innerWidth !== wide || Math.abs(b.offsetHeight - tall) > 2) { if (wide) all(); wide = innerWidth; tall = b.offsetHeight; } }).observe($("stage"));
matchMedia("(prefers-color-scheme:dark)").addEventListener("change", all);
requestAnimationFrame(tick);
addEventListener("hashchange", () => { if (/^#(w=)?[A-Z2-9]{8}$/.test(location.hash)) location.reload(); });
