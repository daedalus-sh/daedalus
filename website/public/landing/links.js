// How two machines meet. On one computer, two windows talk through the browser. Two computers talk
// directly (WebRTC); a small meeting point passes the introductions and nothing else.
export const MEET = "wss://meet.daedalus.toscanini.me";
const ICE = { iceServers: [{ urls: "stun:stun.cloudflare.com:3478" }] };
const LETTERS = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
export const code = () => [...crypto.getRandomValues(new Uint8Array(8))].map((b) => LETTERS[b % LETTERS.length]).join("");

/* ---- two windows, one computer ---- */
export const nextDoor = (room, host, arrive) => {
  const ch = new BroadcastChannel("daedalus-" + room), me = host ? "0" : code(), links = new Map();
  const make = (to) => {
    const l = { full: false, seen: performance.now(), send: (m) => ch.postMessage({ to, from: me, m }), close: () => { if (links.delete(to)) ch.postMessage({ to, from: me, bye: 1 }); } };
    links.set(to, l); arrive(l, to);
    return l;
  };
  ch.onmessage = ({ data: d }) => {
    if (d.to !== me) return;
    let l = links.get(d.from);
    if (d.bye) { if (l) { links.delete(d.from); l.gone?.(); } return; }
    if (d.knock && host && !l && links.size < 2) { l = make(d.from); ch.postMessage({ to: d.from, from: me, open: 1 }); }
    if (d.open && !host && !l) { clearInterval(knock); l = make("0"); }
    if (l) { l.seen = performance.now(); if (d.m !== undefined) l.receive?.(d.m); }
  };
  const hi = () => ch.postMessage({ to: "0", from: me, knock: 1 });
  const knock = host ? 0 : setInterval(hi, 300);
  if (!host) hi();
  addEventListener("pagehide", () => { for (const to of links.keys()) ch.postMessage({ to, from: me, bye: 1 }); });
  return { stop: () => { clearInterval(knock); } };
};

/* ---- two computers ---- */
const wire = (pc, dc) => {
  const l = {
    get full() { return dc.bufferedAmount > 1 << 20; },
    send: (m) => { if (dc.readyState === "open") try { dc.send(m instanceof ArrayBuffer ? m : JSON.stringify(m)); } catch { /* full or closing */ } },
    close: () => { l.over = true; pc.close(); },
  };
  let slow = 0;
  const end = () => { if (!l.over) { l.over = true; pc.close(); l.gone?.(); } };
  dc.binaryType = "arraybuffer";
  dc.onmessage = ({ data }) => { if (typeof data !== "string") return l.receive?.(data); let m; try { m = JSON.parse(data); } catch { return; } l.receive?.(m); };
  dc.onclose = end;
  pc.onconnectionstatechange = () => { clearTimeout(slow); if (pc.connectionState === "failed" || pc.connectionState === "closed") end(); else if (pc.connectionState === "disconnected") slow = setTimeout(end, 4000); };
  addEventListener("pagehide", () => dc.close());
  return l;
};
const meet = (first, on) => new Promise((ok, no) => {
  let ws; const t = setTimeout(() => { ws?.close(); no(Error("away")); }, 6000);
  try { ws = new WebSocket(MEET); } catch (e) { clearTimeout(t); return no(e); }
  ws.onopen = () => ws.send(JSON.stringify(first));
  ws.onerror = () => { clearTimeout(t); no(Error("away")); };
  ws.onclose = () => { clearTimeout(t); no(Error("away")); on({ t: "closed" }); };
  ws.onmessage = ({ data }) => { const m = JSON.parse(data); clearTimeout(t); if (m.t === "no") no(Error(m.why)); else ok({ ws, m }); on(m); };
});
const talk = (pc, say) => { pc.onicecandidate = ({ candidate }) => { if (candidate) say({ ice: candidate.toJSON() }); }; };
const listen = (pc) => { // candidates may arrive before the description they belong to
  const held = [];
  return async (d, answer) => {
    try {
      if (d.sdp) { await pc.setRemoteDescription(d.sdp); for (const c of held.splice(0)) await pc.addIceCandidate(c); if (d.sdp.type === "offer") { await pc.setLocalDescription(); answer({ sdp: pc.localDescription }); } }
      else if (d.ice) { if (pc.remoteDescription) await pc.addIceCandidate(d.ice); else held.push(d.ice); }
    } catch { /* a stale introduction */ }
  };
};

// The first machine opens a room and waits. Returns the room's code.
export const host = async ({ arrive, trying, failed, closed }) => {
  const guests = new Map();
  let ws;
  const say = (id, d) => ws?.readyState === 1 && ws.send(JSON.stringify({ t: "to", id, d }));
  const r = await meet({ t: "open" }, async (m) => {
    if (m.t === "closed") closed?.();
    if (m.t === "join") {
      const pc = new RTCPeerConnection(ICE), dc = pc.createDataChannel("light"), g = { pc, hear: listen(pc) };
      guests.set(m.id, g); talk(pc, (d) => say(m.id, d)); trying?.();
      const late = setTimeout(() => { if (dc.readyState !== "open") { pc.close(); guests.delete(m.id); failed?.(); } }, 15000);
      dc.onopen = () => { clearTimeout(late); arrive(wire(pc, dc), m.id); };
      await pc.setLocalDescription(); say(m.id, { sdp: pc.localDescription });
    }
    if (m.t === "from") guests.get(m.id)?.hear(m.d, (d) => say(m.id, d));
  });
  ws = r.ws;
  return { code: r.m.code, stop: () => ws.close() };
};
// Any other machine joins it.
export const join = (room) => new Promise((ok, no) => {
  const pc = new RTCPeerConnection(ICE), hear = listen(pc);
  let ws, late;
  const say = (d) => ws?.readyState === 1 && ws.send(JSON.stringify({ t: "to", d }));
  const early = [];
  pc.ondatachannel = ({ channel }) => { const l = wire(pc, channel), go = () => { clearTimeout(late); ok(l); setTimeout(() => ws?.close(), 1500); }; if (channel.readyState === "open") go(); else channel.onopen = go; };
  talk(pc, say);
  meet({ t: "join", code: room }, (m) => { if (m.t === "from") { if (ws) hear(m.d, say); else early.push(m.d); } }).then((r) => {
    ws = r.ws; early.forEach((d) => hear(d, say));
    late = setTimeout(() => { pc.close(); ws.close(); no(Error("apart")); }, 15000);
  }, (e) => { pc.close(); no(e); });
});
