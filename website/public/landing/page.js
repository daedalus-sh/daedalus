// The page itself: the words around the light, the door other machines come in by, and the story
// told by turning lamps on.
import { open, plan, cellAt } from "/landing/light.js";
import { Crew, ENOUGH } from "/landing/crew.js";
import { Film, heroPose, wide } from "/landing/film.js";
import { nextDoor, host, join, code } from "/landing/links.js";

const $ = (id) => document.getElementById(id), root = document.documentElement;
const calm = matchMedia("(prefers-reduced-motion:reduce)").matches, touch = matchMedia("(pointer:coarse)").matches;
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const query = new URLSearchParams(location.search);
const guest = location.hash.match(/^#(w=)?([A-Z2-9]{8})$/);

/* ---- this machine, as far as a page can tell ---- */
const ua = navigator.userAgent, small = Math.min(screen.width, screen.height) < 600;
const NAME = /iPhone/.test(ua) ? "iPhone" : /iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 2) ? "iPad" : /Android/.test(ua) ? (small ? "Android phone" : "Android tablet") : /Macintosh/.test(ua) ? "Mac" : /CrOS/.test(ua) ? "Chromebook" : /Windows/.test(ua) ? "Windows PC" : /Linux/.test(ua) ? "Linux computer" : "computer";
const PPI = touch ? (small ? 155 : 132) : NAME === "Mac" ? 122 : 108; // CSS pixels to an inch, so that the band is one size on every screen
const said = (n) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} billion` : n >= 9.5e6 ? `${Math.round(n / 1e6)} million` : n >= 1e6 ? `${(n / 1e6).toFixed(1)} million` : `${Math.max(1, Math.round(n / 1e3))} thousand`);
const secs = (ms) => (ms < 9950 ? (ms / 1000).toFixed(1) : Math.round(ms / 1000)) + " s";
const html = (s) => String(s).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
const COUNT = ["", "One", "Two", "Three"];

/* ---- colour: what each lamp and the sky look like. On open paper they add up to the paper's own white ---- */
const TINT = {
  1: [[0.95, 0.62, 0.36], [0, 0, 0], [0, 0, 0], [0.05, 0.36, 0.62]],
  2: [[0.88, 0.32, 0.06], [0.09, 0.42, 0.46], [0, 0, 0], [0.03, 0.26, 0.48]],
  3: [[0.5, 0.29, 0.03], [0.01, 0.37, 0.33], [0.46, 0.17, 0.25], [0.03, 0.17, 0.39]],
};
const SUNS = [[-58, 21], [62, 19], [8, 36]];

/* ---- how far the band runs in the opening (in arcs, for its two rows). film.js knows where it sits ---- */
const NO = [4, 4];
const hero = (css) => ({ ...heroPose(css), ext: [wide(css) ? [2, 6] : [2.4, 5.6], NO] });

let crew, gpu, now = TINT[1].flat(), from = now, goal = "1", turned = 0, shown = 0, settled = 0, smooth = 0, seen = false;
const paint = (t) => {
  const key = String(clamp(crew.lit, 1, 3));
  if (key !== goal) { goal = key; from = now; turned = t; }
  const q = calm || !turned ? 1 : clamp((t - turned) / 1300, 0, 1), e = q * q * (3 - 2 * q), to = TINT[goal].flat(), eye = crew.eye ?? crew.win.view;
  now = to.map((v, i) => from[i] + (v - from[i]) * e);
  // New light is shown often while the picture is young, and seldom once a frame changes little.
  const few = Math.min(...crew.paths), wait = Math.max(few < 3 ? 0 : few < 12 ? 60 : few < 60 ? 160 : 400, smooth * 5), due = crew.dirty && t - settled >= wait, fresh = due && !crew.running, look = eye.join() + now.join() + canvas.width;
  // The live picture takes over only once it is as clean as the finished one it lies on, or somebody is here to watch it being drawn.
  if (!seen && few >= (crew.peers.size || guest ? 1 : 64)) { seen = true; canvas.classList.add("on"); }
  crew.hold = due; // no new work until this frame has had its turn
  if (fresh || look !== shown) {
    gpu.show([0, 3, 6, 9].flatMap((i) => [now[i], now[i + 1], now[i + 2], 0]), eye, crew.paths, fresh);
    shown = look; if (fresh) { crew.dirty = false; settled = t; crew.pause(gpu.done(), (ms) => { smooth = ms; }); }
  }
};

/* ---- your lamp: it stands where you point ---- */
let want = [...SUNS[0]], held = [...SUNS[0]], lit = 0, tick = 0;
const lamp = (t) => { // eases towards the hand, and waits until the picture has seen the last step
  const dt = Math.min(0.1, (t - tick) / 1000); tick = t;
  const k = calm ? 1 : 1 - Math.exp(-dt / 0.13);
  held = held.map((v, i) => (Math.abs(want[i] - v) < 0.15 ? want[i] : v + (want[i] - v) * k));
  if (held.join() !== lamp.at && (crew.fresh || t - (lamp.t ?? 0) > 120)) { lamp.at = held.join(); lamp.t = t; crew.aim([...held]); }
};
let lining = false; // another machine can also drag its picture into line
const point = (e) => {
  if (!crew || e.target.closest?.(".paper,.door,.nav,button,a")) return;
  if (e.pointerType === "mouse") want = [(e.clientX / innerWidth - 0.5) * 156, 13 + 30 * (e.clientY / innerHeight) ** 1.3];
  else if (point.was && !lining) want = [clamp(want[0] + (e.clientX - point.was[0]) * 0.42, -82, 82), clamp(want[1] + (guest ? (e.clientY - point.was[1]) * 0.12 : 0), 13, 45)];
  point.was = [e.clientX, e.clientY]; lit = 1;
};
addEventListener("pointerdown", (e) => { point.was = [e.clientX, e.clientY]; });
["pointerup", "pointercancel"].forEach((v) => addEventListener(v, () => { point.was = null; }));
addEventListener("pointermove", point, { passive: true });

/* ---- start drawing ---- */
const canvas = $("light"), stage = $("stage");
const box = () => { const r = stage.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; };
const film = guest ? null : new Film(stage, $("first"));
const live = async () => {
  if (crew) return crew;
  gpu = open(canvas);
  if (!gpu) return null;
  // Ask the card how fast it is, then choose a sharpness it can finish in about fifteen seconds.
  const w = { id: 1, w: 512, h: 320, view: [-0.15, -0.1, 0.3, 0.2], ext: [[-50, 50], NO] }, p = plan(w);
  gpu.open(w, false);
  const go = async (k, n) => { const t = performance.now(); await gpu.run(Array.from({ length: k }, (_, i) => ({ win: w, lamp: 0, sun: SUNS[0], c: cellAt(p, i), i0: 0, n, w: [0, 0, 0, 0] }))); return (k * n * p.bw * p.rows) / (performance.now() - t); };
  await go(1, 1); await go(2, 1);
  let speed = await go(6, 1);
  if (speed > 8000) speed = await go(24, 4);
  const css = box(), sharp = clamp(Math.sqrt((speed * 0.65 * 15000) / (css[0] * css[1] * ENOUGH)), 0.5, Math.min(1.5, devicePixelRatio || 1));
  const scale = +(query.get("scale") ?? sharp);
  crew = new Crew(gpu, { css, scale, pose: hero(css), ppi: PPI, name: NAME, suns: SUNS, onchange: changed });
  crew.cost = 1 / speed;
  sizeCanvas(css);
  requestAnimationFrame(frame); setInterval(beat, 500);
  return crew;
};
const sizeCanvas = ([w, h]) => { const d = Math.min(2, devicePixelRatio || 1); canvas.width = Math.round(w * d); canvas.height = Math.round(h * d); };
let resized = 0;
const frame = (t) => {
  requestAnimationFrame(frame);
  if (gpu.lost) { canvas.classList.remove("on"); return; }
  // A card too slow to draw it as sharp as the finished picture leaves that one up, until there is company.
  crew.paused = document.hidden || crew.covered || (!guest && !crew.peers.size && !seen && crew.scale < 0.9 && !query.has("scale"));
  if (guest && crew.at) follow();
  if (guest && !crew.placed) return;
  if (guest && !lamp.mine) { lamp.mine = true; want = [...SUNS[crew.lamp]]; held = [...want]; }
  lamp(t); crew.step(t, calm); paint(t); crew.work();
};
addEventListener("resize", () => {
  clearTimeout(resized);
  resized = setTimeout(() => {
    const css = box();
    if (film) { film.size(css); scrolled(); }
    if (!crew) return;
    const [w, h] = crew.css;
    if (css[0] === w && Math.abs(css[1] - h) < 2) return;
    crew.css = css; sizeCanvas(css);
    if (crew.host) { if (!crew.fixed) crew.go(hero(css)); crew.view(6); } else crew.hello("size");
  }, 120);
});

/* ---- who is drawing ---- */
const news = (s) => { $("news").textContent = s; };
const dot = (s) => `<i style="--c:var(--l${s | 0})"></i>`;
let seenEnd = 0;
const beat = () => {
  crew.second();
  const list = crew.list(), sum = list.reduce((a, p) => a + p.rate, 0);
  if (!guest && !seen) return;
  if (guest) { const el = $("rate"); if (el) el.textContent = crew.host ? "" : sum > 0 ? `Drawing ${said(crew.rate)} of ${said(sum)} light paths a second.` : "The picture is finished, so nothing is running."; return; }
  const me = list[0], done = !crew.boss.busy;
  let s;
  if (done) s = `${crew.boss.took ? `Drawn in ${secs(crew.boss.took)} by ${list.length > 1 ? `${COUNT[list.length].toLowerCase()} machines` : `this ${me.name}`}. Nothing is running now.` : ""} <button id="redo">Draw it again</button>`;
  else if (list.length === 1) s = me.rate ? `<span>${dot(0)}This light is your ${me.name}, drawing ${said(me.rate)} paths a second. ${touch ? "Drag to move it." : "Move your pointer."}</span>` : "";
  else s = list.map((p, i) => `<span>${dot(p.slot)}${i ? html(p.name) : `This ${html(p.name)}`}, ${said(p.rate)}</span>`).join("") + `<span>${said(sum)} light paths a second together</span>`;
  if (!done || seenEnd !== crew.boss.took + list.length) { $("who").innerHTML = s; seenEnd = done ? crew.boss.took + list.length : 0; }
};
$("who").addEventListener("click", (e) => { if (e.target.id === "redo") crew.again(); });

/* ---- the door ---- */
const X = `<button class="x" aria-label="Close"><svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M3 3l12 12M15 3L3 15"/></svg></button>`;
const SPOT = { left: "M2.5 5.5h6v13h-6z", right: "M17.5 5.5h6v13h-6z", below: "M10 17.5h6v5h-6z" }, BIG = { left: "M11 7.5h12.5v9H11z", right: "M2.5 7.5H15v9H2.5z", below: "M4.5 3.5h17v11h-17z" };
const spots = (p) => `<div class="spot" role="group" aria-label="Where ${html(p.name)} is">${["left", "right", "below"].map((s) => `<button data-id="${html(p.id)}" data-side="${s}" aria-pressed="${p.side === s}" aria-label="${{ left: "On the left", right: "On the right", below: "In front" }[s]}"><svg width="26" height="26" viewBox="0 0 26 26" aria-hidden="true"><path d="${BIG[s]}" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="${SPOT[s]}" fill="currentColor"/></svg></button>`).join("")}</div>`;
let room = null, state = "shut", asking = false, tray;
const base = location.origin + location.pathname;
const door = async () => {
  const el = $("door"), show = state !== "shut";
  $("add").setAttribute("aria-expanded", show);
  el.hidden = !show; el.classList.toggle("high", state === "in" || state === "left"); // clear of the place where the band crosses
  if (!show) return;
  const near = touch && small ? "" : `<button class="btn quiet small" id="near">Open a second window here</button>`;
  let s = X;
  const peers = crew.list().slice(1);
  if (state === "wait") s += `<h3>One moment.</h3><p>Opening a door for the other computer.</p>`;
  if (state === "trying") s += `<h3>Someone’s here.</h3><p>Looking for a direct line between the two.</p>`;
  if (state === "apart") s += `<h3>These two can’t reach each other.</h3><p>Their networks don’t allow a direct line. Put both on the same Wi-Fi and try again.</p><button class="btn small" id="retry">Try again</button>${near}`;
  if (state === "away") s += `<h3>${near ? "Try it with a second window." : "Other computers can’t join right now."}</h3><p>${near ? "The meeting point for other computers can’t be reached right now. A window on this one works the same way: move it around and see." : "The meeting point can’t be reached. The picture carries on by itself."}</p>${near.replace(" quiet", "")}`;
  if (state === "open" && room) {
    const { qr } = await import("/landing/qr.js"), url = `${base}#${room.code}`, m = qr(url), n = m.length;
    const d = m.map((r, y) => r.map((b, x) => (b ? `M${x} ${y}h1v1h-1z` : "")).join("")).join("");
    s += `<h3>${touch ? "Open this on the other one." : "Point your phone at this."}</h3><p>It joins in the browser. There’s nothing to install.</p>
      <svg class="qr" viewBox="0 0 ${n} ${n}" role="img" aria-label="QR code for ${html(url)}" shape-rendering="crispEdges"><path d="${d}" fill="#1a1a1c"/></svg>
      <p class="adr">${html(url.replace(/^https?:\/\//, "").replace(/#.*/, ""))}#<b>${room.code}</b></p>${touch && navigator.share ? `<button class="btn small" id="send">Send the link</button>` : ""}${near}`;
  }
  if (state === "in") {
    const p = peers.at(-1);
    s += `<h3>${peers.length ? (peers.length === 1 ? `${html(p.name)} is in.` : `${COUNT[peers.length + 1]} machines, one picture.`) : "Nobody else is here."}</h3>
      <p>${peers.some((q) => !q.local) ? "Say where it sits. “Line it up” on the other screen does the last inch." : peers.length ? "Move the other window around. It looks out on the same place." : ""}</p>
      <ul class="crew">${peers.map((q) => `<li><span>${dot(q.slot)}${html(q.name)}</span>${q.local ? "" : spots(q)}</li>`).join("")}</ul>
      <button class="btn small" id="again">Draw it again together</button>${peers.length < 2 ? `<button class="btn quiet small" id="more">Add one more</button>` : ""}`;
  }
  if (state === "left") s += `<h3>${html(crew.left?.name ?? "It")} left.</h3><p>Its light stays, and this ${NAME} took its work back.</p><button class="btn small" id="more">Add another computer</button>`;
  const held = el.contains(document.activeElement) ? document.activeElement : null, key = held && (held.id || held.dataset.side);
  el.innerHTML = s;
  if (key) (el.querySelector(`#${CSS.escape(key)}`) ?? el.querySelector(`[data-side="${key}"]`) ?? el.querySelector(".x"))?.focus({ preventScroll: true });
};
const go = (s) => { state = s; door(); };
const arrive = (link, id) => { crew.join(link, id); };
const ring = async () => { // open the door
  if (!(await live())) { $("add").disabled = true; $("add").textContent = "This browser can’t draw it"; return; }
  if (state !== "shut") return go("shut");
  if (crew.peers.size) return go("in");
  knock();
};
const knock = async () => {
  if (room?.ok) return go("open");
  if (asking) return go("wait");
  asking = true; go("wait");
  try {
    room = { ...(await host({ arrive, trying: () => { if (state !== "shut") go("trying"); }, failed: () => go("apart"), closed: () => { if (room) room.ok = false; if (state === "open") go("away"); } })), ok: true };
    if (state === "wait") go("open");
  } catch { if (state === "wait") go("away"); }
  asking = false;
};
const beside = () => {
  tray ??= { code: code() }; tray.ch ??= nextDoor(tray.code, true, arrive);
  const w = Math.min(560, Math.round(screen.availWidth * 0.42)), h = Math.min(640, Math.round(outerHeight * 0.72));
  const free = screen.availWidth - (screenX + outerWidth), left = free > 300 ? screenX + outerWidth + 8 : screenX + outerWidth - w - 48, top = screenY + Math.round((outerHeight - h) * 0.6);
  window.open(`${location.pathname}${location.search}#w=${tray.code}`, "_blank", `popup,width=${w},height=${h},left=${left},top=${top}`);
};
$("add").addEventListener("click", ring);
$("door").addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  if (b.classList.contains("x")) { go("shut"); $("add").focus({ preventScroll: true }); }
  else if (b.dataset.side) crew.side(b.dataset.id, b.dataset.side);
  else if (b.id === "near") beside();
  else if (b.id === "more" || b.id === "retry") knock();
  else if (b.id === "again") crew.again();
  else if (b.id === "send") navigator.share({ url: `${base}#${room.code}` }).catch(() => {});
});
addEventListener("keydown", (e) => { if (e.key === "Escape" && state !== "shut" && !guest) { go("shut"); $("add").focus({ preventScroll: true }); } });
const spot = () => [screenX + (outerWidth - innerWidth) / 2, screenY + (outerHeight - innerHeight)];

/* ---- somebody came or went ---- */
let many = 1;
const title = (s) => { const t = $("title"); if (t.textContent === s) return; if (calm) { t.textContent = s; return; } t.classList.add("turn"); setTimeout(() => { t.textContent = s; t.classList.remove("turn"); }, 450); };
const changed = () => {
  if (guest) return arrived();
  const n = crew.list().length;
  if (n === many) { if (state === "in") door(); return; }
  if (n > many) {
    news(`${crew.list().at(-1).name} joined.`);
    title(n === 2 ? "This is one computer now." : `${COUNT[n]} machines. One\u00a0computer.`);
    $("add").textContent = "Who’s here"; $("ran").textContent = $("ran").textContent.replace("The picture above is one.", "You just ran one.");
    go("in");
  } else {
    news(`${crew.left?.name} left. The picture stays.`);
    title(n > 1 ? `${COUNT[n]} machines. One\u00a0computer.` : "It left, and nothing\u00a0broke.");
    if (n === 1) { $("add").textContent = "Add another computer"; if (state !== "shut") go("left"); } else door();
  }
  many = n;
  crew.light(crew.joined ?? 1, "");
  scrolled();
};

/* ---- the story: scrolling moves the camera. x counts poses, see film.js ---- */
const steps = [...$("steps").children], STAY = 0.62, GLIDE = 1; // how much scrolling a step holds still for, and how much the way to the next one takes
let x = 0, goalX = 0, gliding = 0;
const where = () => {
  const vh = innerHeight, r = $("size").getBoundingClientRect();
  if (r.bottom <= 0) return 6;
  if (r.top > 0) return clamp((vh * 0.92 - r.top) / (vh * 0.92), 0, 1);
  let p = clamp(-r.top / (r.height - $("steps").offsetHeight), 0, 1) * (steps.length * STAY + (steps.length - 1) * GLIDE);
  for (let k = 1; k < steps.length; k++) {
    if (p <= STAY) return k;
    if ((p -= STAY) < GLIDE) return k + p / GLIDE;
    p -= GLIDE;
  }
  return steps.length;
};
const set = () => {
  film.draw(x);
  steps.forEach((s, i) => { // one text is gone before the next one comes
    const d = film.x - (i + 1), o = i === 0 && d < 0 ? 1 : i === 4 && d > 0 ? 1 : clamp(1 - (Math.abs(d) - 0.04) / 0.3, 0, 1);
    s.style.opacity = o; s.style.visibility = o ? "visible" : "hidden"; s.style.transform = calm || o === 1 ? "none" : `translateY(${(d < 0 ? 1 : -1) * (1 - o) * 26}px)`;
  });
  canvas.style.opacity = x < 0.35 ? 1 - x / 0.35 : 0; canvas.style.transform = x && x < 0.35 ? film.carry(x) : "none";
  if (crew) { const was = crew.covered; crew.covered = x >= 0.35 && !crew.peers.size; if (was && !crew.covered) shown = 0; }
};
const glide = (t) => {
  const dt = clamp(t - gliding, 0, 50); gliding = t;
  x = Math.abs(goalX - x) < 0.0008 ? goalX : x + (goalX - x) * (1 - Math.exp(-dt / 70)); // a wheel turns in jerks; the camera doesn't
  set();
  if (x !== goalX) requestAnimationFrame(glide); else gliding = 0;
};
const scrolled = () => {
  const at = calm ? Math.round(where()) : where();
  $("who").classList.toggle("off", at > 0.05 || (state !== "shut" && innerWidth < 860));
  const lift = at < 6 ? Math.min(0, $("size").getBoundingClientRect().bottom - innerHeight) : 0; // the last picture leaves with its text
  if (lift !== film.lift) { film.lift = lift; if (!gliding) set(); }
  if (at === goalX) return;
  goalX = at;
  if (calm || (x >= 6) !== (at >= 6)) { x = at; return set(); } // the end of the page changes behind the paper
  if (!gliding) { gliding = performance.now(); requestAnimationFrame(glide); }
};

/* ---- being the other machine ---- */
const here = (h, p, foot = "") => { const el = $("here"); el.hidden = false; el.innerHTML = `<h1>${h}</h1><p>${p}</p><div class="foot">${foot}</div>`; };
const HOW = ["Drag to move your light.", "Drag until the band meets the other screen."];
$("here").addEventListener("click", (e) => { if (e.target.id !== "line") return; lining = !lining; e.target.setAttribute("aria-pressed", lining); e.target.textContent = lining ? "Done" : "Line it up"; $("how").textContent = HOW[+lining]; });
let landed = false;
const arrived = () => {
  if (crew.host) { landed = false; return here("The other one left. The picture\u00a0stays.", "What was drawn is still here, and this machine finishes the rest.", `<span></span><a class="btn small" href="/">See what this is</a>`); }
  if (!crew.placed || landed) return;
  landed = true;
  here(crew.at ? "Same place, second\u00a0window." : `This ${NAME} is part of it&nbsp;now.`, `<span id="rate"></span>`, `<p id="how">${crew.at ? "Move this window around." : HOW[0]}</p>${crew.at ? "" : `<button class="btn quiet small" id="line" aria-pressed="false">Line it up</button>`}`);
};
let last = "";
const follow = () => { const at = spot(), k = at.join(); if (k !== last) { last = k; crew.at = at; crew.upstream?.send({ t: "at", at }); } };
const visit = async () => {
  here("Joining.", "");
  if (!(await live())) return here("This one can’t draw.", "Its browser has no way to use the graphics card. Try another machine.", `<span></span><a class="btn small" href="/">See what this is</a>`);
  crew.boss.layers = []; crew.paused = true;
  if (guest[1]) { nextDoor(guest[2], false, (l) => crew.follow(l, spot())); return; }
  try { crew.follow(await join(guest[2])); } catch (e) {
    const why = { apart: ["These two can’t reach each other.", "Their networks don’t allow a direct line. Put both on the same Wi-Fi and open the link again."], full: ["It’s full.", "Three machines is the most one picture takes."], away: ["Can’t reach the meeting point.", "Try the link again in a minute."] }[e.message] ?? ["That code has run out.", "Ask the other screen for a new one."];
    here(why[0], why[1], `<span></span><a class="btn small" href="/">See what this is</a>`);
  }
  let hold = null, d = [0, 0], due = 0;
  stage.addEventListener("pointerdown", (e) => { hold = [e.clientX, e.clientY]; stage.setPointerCapture(e.pointerId); });
  stage.addEventListener("pointermove", (e) => {
    if (!hold || !lining || !crew.upstream) { hold = hold && [e.clientX, e.clientY]; return; }
    d = [d[0] - (e.clientX - hold[0]), d[1] - (e.clientY - hold[1])]; hold = [e.clientX, e.clientY];
    due ||= requestAnimationFrame(() => { crew.upstream?.send({ t: "nudge", d }); d = [0, 0]; due = 0; });
  });
  ["pointerup", "pointercancel"].forEach((v) => stage.addEventListener(v, () => { hold = null; }));
};

/* ---- one address for every AI ---- */
const THINGS = [
  ["League of Legends", 1, 4, "“Should I take the dragon or push top?”"], ["Books", 1, 3, "“Put the next one in the series on my reader.”"],
  ["Money", 0, 3, "“How much did we spend on food this month?”"], ["Age of Empires", 0, 3, "“Why did I lose that one?”"],
  ["Home", 0, 3, "“Did I leave the lights on?”"], ["Your own app", 0, 1, "“You built it on Sunday. It already knows how to use it.”"],
];
const things = $("things");
things.innerHTML = THINGS.map(([n, on, k], i) => `<button data-i="${i}" aria-pressed="${!!on}">${n}<sup aria-hidden="true">${k}</sup></button>`).join("");
const ask = (i) => {
  const on = [...things.children].filter((b) => b.getAttribute("aria-pressed") === "true"), n = on.reduce((a, b) => a + THINGS[b.dataset.i][2], 0);
  const q = i !== undefined && things.children[i].getAttribute("aria-pressed") === "true" ? i : on.at(-1)?.dataset.i;
  $("ask").textContent = n ? `Your AI can use ${n === 1 ? "1 tool" : `${n} tools`} right now. ${THINGS[q][3]}` : "Nothing is on, so it can’t touch anything.";
};
things.addEventListener("click", (e) => { const b = e.target.closest("button"); if (!b) return; b.setAttribute("aria-pressed", b.getAttribute("aria-pressed") !== "true"); ask(b.dataset.i); });
ask(0);

if (guest) visit();
else {
  film.size(box()); scrolled(); set();
  addEventListener("scroll", scrolled, { passive: true });
  const rest = () => {
    film.load();
    // With a pointer to follow, the opening is drawn here and answers it. A phone draws once it has company: nobody's battery is spent on a page.
    if (!touch && !calm) live();
    setInterval(() => { if (crew?.peers.size) crew.at = spot(); }, 250);
  };
  if (document.readyState === "complete") rest(); else addEventListener("load", rest);
}
if (query.has("probe")) globalThis.probe = () => crew;
addEventListener("hashchange", () => { if (/^#(w=)?[A-Z2-9]{8}$/.test(location.hash)) location.reload(); });
