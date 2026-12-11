/* The agent's window: one page that shows what the agent does and changes
   what the menu changes. No framework and nothing fetched: the native side
   hands it everything.

   Native → page
     window.agent.update(payload)   about once a second, while the window is open
     window.agent.navigate(section) overview | network | activity | claude |
                                    runners | gaming | providers | machine | settings
     window.agent.toast(text, tone) tone: ok | warn | bad | info

   payload: { ok, error, platform: "macos" | "windows", dashboard | null,
              tray: { version, usage: {pid, cpu_secs, memory_bytes, threads},
                      log: [new lines only] },
              prefs: { menu_bar_icon, theme: "system" | "light" | "dark" },
              app_url | null }
   dashboard: { status, telemetry, telemetry_level, traffic, games: {league, aoe},
                providers, service: Usage, log: [new lines only], log_level }

   Page → native, window.ipc.postMessage(JSON.stringify({do, ...})):
     ready · settings.set {key, value} · updates.check · claude.restart ·
     claude.update · status.show · open.logs · open.claude_log ·
     open.app {path} · open.machine · open.url {url} · copy {text} ·
     prefs.set {menu_bar_icon?, theme?} · account.log_in · account.log_out ·
     account.pair · uninstall · quit · window.drag · window.zoom (macOS) */

(() => {
  "use strict";

  // ── icons (Lucide, ISC) ──────────────────────────────────────────────────
  const ICONS = {
    overview:
      '<rect width="7" height="9" x="3" y="3" rx="1"/><rect width="7" height="5" x="14" y="3" rx="1"/><rect width="7" height="9" x="14" y="12" rx="1"/><rect width="7" height="5" x="3" y="16" rx="1"/>',
    network:
      '<path d="m21 16-4 4-4-4"/><path d="M17 20V4"/><path d="m3 8 4-4 4 4"/><path d="M7 4v16"/>',
    activity:
      '<path d="M15 12h-5"/><path d="M15 8h-5"/><path d="M19 17V5a2 2 0 0 0-2-2H4"/><path d="M8 21h12a2 2 0 0 0 2-2v-1a1 1 0 0 0-1-1H11a1 1 0 0 0-1 1v1a2 2 0 1 1-4 0V5a2 2 0 1 0-4 0v2a1 1 0 0 0 1 1h3"/>',
    claude:
      '<path d="M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z"/><path d="M20 2v4"/><path d="M22 4h-4"/><circle cx="4" cy="20" r="2"/>',
    runners:
      '<rect width="8" height="8" x="3" y="3" rx="2"/><path d="M7 11v4a2 2 0 0 0 2 2h4"/><rect width="8" height="8" x="13" y="13" rx="2"/>',
    gaming:
      '<line x1="6" x2="10" y1="11" y2="11"/><line x1="8" x2="8" y1="9" y2="13"/><line x1="15" x2="15.01" y1="12" y2="12"/><line x1="18" x2="18.01" y1="10" y2="10"/><path d="M17.32 5H6.68a4 4 0 0 0-3.978 3.59c-.006.052-.01.101-.017.152C2.604 9.416 2 14.456 2 16a3 3 0 0 0 3 3c1 0 1.5-.5 2-1l1.414-1.414A2 2 0 0 1 9.828 16h4.344a2 2 0 0 1 1.414.586L17 18c.5.5 1 1 2 1a3 3 0 0 0 3-3c0-1.545-.604-6.584-.685-7.258-.007-.05-.011-.1-.017-.151A4 4 0 0 0 17.32 5z"/>',
    providers:
      '<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>',
    machine:
      '<rect width="20" height="14" x="2" y="3" rx="2"/><line x1="8" x2="16" y1="21" y2="21"/><line x1="12" x2="12" y1="17" y2="21"/>',
    settings:
      '<path d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915"/><circle cx="12" cy="12" r="3"/>',
    cpu: '<path d="M12 20v2"/><path d="M12 2v2"/><path d="M17 20v2"/><path d="M17 2v2"/><path d="M2 12h2"/><path d="M2 17h2"/><path d="M2 7h2"/><path d="M20 12h2"/><path d="M20 17h2"/><path d="M20 7h2"/><path d="M7 20v2"/><path d="M7 2v2"/><rect x="4" y="4" width="16" height="16" rx="2"/><rect x="8" y="8" width="8" height="8" rx="1"/>',
    copy: '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
    refresh:
      '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>',
    external:
      '<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
    search: '<path d="m21 21-4.34-4.34"/><circle cx="11" cy="11" r="8"/>',
    pause: '<rect x="14" y="3" width="5" height="18" rx="1"/><rect x="5" y="3" width="5" height="18" rx="1"/>',
    play: '<path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"/>',
    up: '<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>',
    down: '<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>',
    alert: '<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>',
    x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
    check: '<path d="M20 6 9 17l-5-5"/>',
    server:
      '<rect width="20" height="8" x="2" y="2" rx="2"/><rect width="20" height="8" x="2" y="14" rx="2"/><line x1="6" x2="6.01" y1="6" y2="6"/><line x1="6" x2="6.01" y1="18" y2="18"/>',
    folder:
      '<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>',
    logout: '<path d="m16 17 5-5-5-5"/><path d="M21 12H9"/><path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/>',
    login: '<path d="m10 17 5-5-5-5"/><path d="M15 12H3"/><path d="M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4"/>',
    power: '<path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.77.04"/>',
    trash:
      '<path d="M10 11v6"/><path d="M14 11v6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
    pulse:
      '<path d="M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2"/>',
    drive:
      '<path d="M10 16h.01"/><path d="M2.212 11.577a2 2 0 0 0-.212.896V18a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-5.527a2 2 0 0 0-.212-.896L18.55 5.11A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><path d="M21.946 12.013H2.054"/><path d="M6 16h.01"/>',
    download: '<path d="M12 15V3"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/>',
  };
  const icon = (n) => `<svg class="i" viewBox="0 0 24 24" aria-hidden="true">${ICONS[n] || ""}</svg>`;

  // ── formatting ───────────────────────────────────────────────────────────
  const ESC = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
  const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ESC[c]);
  const num = (v) => typeof v === "number" && Number.isFinite(v);
  const DASH = '<span class="faint">–</span>';

  function bytes(n, digits) {
    if (!num(n)) return "–";
    const u = ["B", "KB", "MB", "GB", "TB"];
    let i = 0;
    let v = Math.abs(n);
    while (v >= 1024 && i < u.length - 1) {
      v /= 1024;
      i++;
    }
    const d = digits ?? (i === 0 ? 0 : v < 10 ? 1 : 0);
    return `${(n < 0 ? -v : v).toFixed(d)} ${u[i]}`;
  }
  const rate = (n) => (num(n) ? `${bytes(n)}/s` : "–");
  function split(s) {
    const m = /^(-?[\d.]+) (.+)$/.exec(s);
    return m ? `${m[1]}<span class="unit">${esc(m[2])}</span>` : esc(s);
  }
  const pct = (v, d = 0) => (num(v) ? `${v.toFixed(d)}%` : "–");
  const int = (v) => (num(v) ? Math.round(v).toLocaleString() : "–");

  function duration(secs) {
    if (!num(secs) || secs < 0) return "–";
    secs = Math.floor(secs);
    if (secs < 60) return `${secs} s`;
    const m = Math.floor(secs / 60);
    if (m < 60) return `${m} min`;
    const h = Math.floor(m / 60);
    if (h < 48) return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
    const d = Math.floor(h / 24);
    return h % 24 ? `${d} days ${h % 24} h` : `${d} days`;
  }
  const when = (t) => {
    const ms = typeof t === "number" ? (t > 1e12 ? t : t * 1000) : Date.parse(t ?? "");
    return Number.isFinite(ms) ? ms : null;
  };
  function ago(t) {
    const ms = when(t);
    if (ms == null) return "–";
    const s = (Date.now() - ms) / 1000;
    if (s < 5) return "just now";
    if (s < 0) return "just now";
    return `${duration(s)} ago`;
  }
  const since = (t) => {
    const ms = when(t);
    return ms == null ? "–" : duration((Date.now() - ms) / 1000);
  };
  function clock(t) {
    const ms = when(t);
    if (ms == null) return "";
    const d = new Date(ms);
    const p = (x) => String(x).padStart(2, "0");
    return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  }
  function stamp(t) {
    const ms = when(t);
    if (ms == null) return "–";
    const d = new Date(ms);
    const today = new Date().toDateString() === d.toDateString();
    const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    return today ? `Today ${time}` : `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${time}`;
  }
  const words = (s) => {
    const t = String(s ?? "").replace(/[_-]+/g, " ").trim();
    return t ? t[0].toUpperCase() + t.slice(1) : "";
  };

  // ── state ────────────────────────────────────────────────────────────────
  const POINTS = 120;
  const S = {
    p: null,
    platform: /Mac/.test(navigator.platform || navigator.userAgent) ? "macos" : "windows",
    section: "overview",
    hist: { out: [], in: [], ifOut: [], ifIn: [], cpu: [], games: [] },
    charts: {},
    hover: null,
    prev: null,
    rates: { out: null, in: null, kinds: {}, cpuSvc: null, cpuTray: null, games: 0 },
    pending: {},
    log: [],
    logFilter: { level: "all", source: "all", q: "", paused: false },
    blocks: [],
    lastLogRendered: 0,
  };
  const MAX_LOG = 2000;

  const post = (what, extra) => {
    const m = JSON.stringify(Object.assign({ do: what }, extra || {}));
    try {
      window.ipc?.postMessage(m);
    } catch (_) {
      /* no native side (preview) */
    }
  };

  // ── sections ─────────────────────────────────────────────────────────────
  const NAV = [
    { group: null, items: [["overview", "Overview"]] },
    { group: "Connection", items: [["network", "Network"], ["activity", "Activity"]] },
    {
      group: "Workloads",
      items: [["claude", "Claude"], ["runners", "Runners"], ["gaming", "Gaming"], ["providers", "Providers"]],
    },
    { group: "This machine", items: [["machine", "Machine"], ["settings", "Settings"]] },
  ];
  const ORDER = NAV.flatMap((g) => g.items.map((i) => i[0]));
  const TITLES = Object.fromEntries(NAV.flatMap((g) => g.items));

  // ── reading the payload ──────────────────────────────────────────────────
  const D = () => S.p?.dashboard || null;
  const ST = () => D()?.status || null;
  const isMac = () => S.platform === "macos";

  /** The one sentence about the link, and its tone. */
  function linkState() {
    const p = S.p;
    if (!p) return { tone: "muted", title: "Starting", sub: "Waiting for the agent service." };
    if (!p.ok)
      return { tone: "bad", title: "The agent service is not answering", sub: p.error || "No answer on the local socket." };
    const c = ST()?.controller;
    const box = c?.address ? `Box at ${c.address}` : "";
    if (!c || c.state === "unpaired")
      return isMac()
        ? { tone: "muted", title: "Not logged in", sub: "Log in to a Daedalus box to link this Mac." }
        : { tone: "muted", title: "Not paired", sub: "Pair this PC with a Daedalus box to link it." };
    switch (c.state) {
      case "connecting":
        return { tone: "warn", title: "Connecting to the box", sub: c.error || box };
      case "pending":
        return { tone: "warn", title: "Waiting for approval", sub: "Approve this machine on the box, in Settings › Machines." };
      case "revoked":
        return { tone: "bad", title: "Removed from the box", sub: "The box no longer accepts this machine." };
      case "key-changed":
        return { tone: "bad", title: "The box's key changed", sub: "This machine will not talk to it until it is paired again." };
      case "refused":
        return { tone: "bad", title: "Refused by the box", sub: c.error || box };
    }
    if (c.connected)
      return { tone: "ok", title: "Connected", sub: [box, c.since ? `for ${since(c.since)}` : ""].filter(Boolean).join(", ") };
    return { tone: "bad", title: "Disconnected", sub: c.error || box };
  }

  const TUNNEL_STALE = 180;
  function tunnelState(t) {
    if (!t) return { tone: "muted", text: "No tunnel" };
    if (t.error) return { tone: "bad", text: "Down" };
    if (num(t.last_handshake_secs) && t.last_handshake_secs < TUNNEL_STALE) return { tone: "ok", text: "Up" };
    return { tone: "warn", text: num(t.last_handshake_secs) ? "Stale" : "No handshake yet" };
  }

  const CLAUDE = {
    off: ["muted", "Off"],
    "not-installed": ["muted", "Not installed"],
    starting: ["warn", "Starting"],
    running: ["ok", "Running"],
    waiting: ["warn", "Waiting"],
    stopped: ["bad", "Stopped"],
    "no-session": ["warn", "No user session"],
    unknown: ["muted", "Unknown"],
  };
  const LEAGUE = {
    None: "Not in a game",
    Lobby: "In the lobby",
    Matchmaking: "Looking for a match",
    CheckedIntoTournament: "Checked into a tournament",
    ReadyCheck: "Match found",
    ChampSelect: "Choosing champions",
    GameStart: "Loading the game",
    InProgress: "In a game",
    Reconnect: "Reconnecting",
    WaitingForStats: "Waiting for stats",
    PreEndOfGame: "Game over",
    EndOfGame: "Game over",
  };
  const AOE = { playing: "In a game", reading: "Reading a recording", ended: "Game over" };
  const KINDS = {
    telemetry: "Machine telemetry",
    status: "Status",
    claude: "Claude",
    claude_roster: "Claude sessions",
    providers: "Providers",
    runners: "Runners",
    league: "League of Legends",
    aoe: "Age of Empires",
    screen: "Screen pictures",
    hb: "Heartbeat",
    policy_request: "Policy requests",
    policy: "Policy",
    reply: "Replies",
    other: "Other",
  };
  const GAME_KINDS = ["league", "aoe", "screen"];
  const kindName = (k) => KINDS[k] || words(k);
  const kindKey = (k) => `${k.kind}:${k.dir}`;

  // ── update: history and rates ────────────────────────────────────────────
  function push(arr, v) {
    arr.push(v);
    if (arr.length > POINTS) arr.shift();
  }

  function advance(p) {
    const now = performance.now();
    const d = p.dashboard;
    const prev = S.prev;
    const dt = prev ? (now - prev.t) / 1000 : 0;
    const per = (a, b) => (dt > 0.2 && num(a) && num(b) && a >= b ? (a - b) / dt : null);
    const tr = d?.traffic;
    const r = S.rates;
    if (prev && tr && prev.tr) {
      r.out = per(tr.sent?.bytes, prev.tr.sent?.bytes);
      r.in = per(tr.received?.bytes, prev.tr.received?.bytes);
      const kinds = {};
      const before = Object.fromEntries((prev.tr.kinds || []).map((k) => [kindKey(k), k.bytes]));
      for (const k of tr.kinds || []) {
        const v = per(k.bytes, before[kindKey(k)] ?? k.bytes);
        kinds[kindKey(k)] = v ?? 0;
      }
      r.kinds = kinds;
    } else if (!tr) {
      r.out = r.in = null;
      r.kinds = {};
    }
    const svc = d?.service;
    const tray = p.tray?.usage;
    r.cpuSvc = prev && svc && prev.svc && svc.pid === prev.svc.pid ? per(svc.cpu_secs, prev.svc.cpu_secs) : r.cpuSvc;
    r.cpuTray = prev && tray && prev.tray ? per(tray.cpu_secs, prev.tray.cpu_secs) : r.cpuTray;
    if (r.cpuSvc != null) r.cpuSvc *= 100;
    if (r.cpuTray != null) r.cpuTray *= 100;
    r.games = Object.entries(r.kinds)
      .filter(([k]) => GAME_KINDS.includes(k.split(":")[0]))
      .reduce((a, [, v]) => a + v, 0);
    // The headline rates: the last ten complete seconds of the service's
    // buckets, steadier than one second's difference.
    const hb = (tr?.history || []).slice(-3, -1);
    if (hb.length) {
      const per = (tr.bucket_secs || 5) * hb.length;
      r.out = hb.reduce((a, b) => a + b.sent, 0) / per;
      r.in = hb.reduce((a, b) => a + b.received, 0) / per;
      r.games = hb.reduce((a, b) => a + b.games, 0) / per;
    }

    const h = S.hist;
    S.prev = { t: now, tr: tr ? JSON.parse(JSON.stringify({ sent: tr.sent, received: tr.received, kinds: tr.kinds })) : null, svc, tray };
    // The first read has nothing to subtract from: it draws no point.
    if (!prev) return;
    push(h.out, r.out ?? 0);
    push(h.in, r.in ?? 0);
    const ifs = (d?.telemetry?.network || []).filter((n) => !/^(lo|lo0|loopback)/i.test(n.interface || ""));
    push(h.ifOut, ifs.reduce((a, n) => a + (n.tx_bps || 0), 0));
    push(h.ifIn, ifs.reduce((a, n) => a + (n.rx_bps || 0), 0));
    push(h.cpu, (r.cpuSvc ?? 0) + (r.cpuTray ?? 0));
    push(h.games, r.games);
  }

  function takeLog(p) {
    const add = [];
    for (const l of p.dashboard?.log || []) add.push({ src: "service", ...l });
    for (const l of p.tray?.log || []) add.push({ src: "app", ...l });
    if (!add.length) return false;
    add.sort((a, b) => (a.at < b.at ? -1 : a.at > b.at ? 1 : 0));
    const last = S.log[S.log.length - 1];
    const inOrder = !last || add[0].at >= last.at;
    S.log.push(...add);
    if (!inOrder) S.log.sort((a, b) => (a.at < b.at ? -1 : a.at > b.at ? 1 : 0));
    let dropped = 0;
    if (S.log.length > MAX_LOG) {
      dropped = S.log.length - MAX_LOG;
      S.log.splice(0, dropped);
    }
    return inOrder && !dropped ? "append" : "full";
  }

  // ── charts ───────────────────────────────────────────────────────────────
  // A line chart over time: one or two series on one axis, a smooth line
  // each (the first with a faint area under it), three gridlines labelled
  // on the left, the time along the bottom, and a crosshair with every
  // series' value under the pointer (paintHover). The page re-renders each
  // second; the hover layer is drawn again after every render, so it holds.
  function niceMax(v) {
    if (!(v > 0)) return 1;
    const e = Math.pow(10, Math.floor(Math.log10(v)));
    for (const m of [1, 2, 2.5, 5, 10]) if (v <= m * e) return m * e;
    return 10 * e;
  }
  /** A monotone cubic through the points (Fritsch-Carlson): no overshoot below zero or above a peak. */
  function smoothPath(pts) {
    const n = pts.length;
    if (n < 2) return "";
    const f = (p) => `${p[0].toFixed(1)},${p[1].toFixed(1)}`;
    if (n === 2) return `M${f(pts[0])}L${f(pts[1])}`;
    const dx = [], dy = [], m = [];
    for (let i = 0; i < n - 1; i++) {
      dx.push(pts[i + 1][0] - pts[i][0]);
      dy.push((pts[i + 1][1] - pts[i][1]) / dx[i]);
    }
    m.push(dy[0]);
    for (let i = 1; i < n - 1; i++) m.push(dy[i - 1] * dy[i] <= 0 ? 0 : (dy[i - 1] + dy[i]) / 2);
    m.push(dy[n - 2]);
    for (let i = 0; i < n - 1; i++) {
      if (dy[i] === 0) {
        m[i] = m[i + 1] = 0;
        continue;
      }
      const a = m[i] / dy[i], b = m[i + 1] / dy[i], s = a * a + b * b;
      if (s > 9) {
        const t = 3 / Math.sqrt(s);
        m[i] = t * a * dy[i];
        m[i + 1] = t * b * dy[i];
      }
    }
    let d = `M${f(pts[0])}`;
    for (let i = 0; i < n - 1; i++) {
      const h = dx[i] / 3;
      d += `C${f([pts[i][0] + h, pts[i][1] + m[i] * h])} ${f([pts[i + 1][0] - h, pts[i + 1][1] - m[i + 1] * h])} ${f(pts[i + 1])}`;
    }
    return d;
  }
  const tickTime = (secs) => new Date(secs * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const span = (secs) => (secs >= 60 ? `${Math.round(secs / 60)} min ago` : `${Math.round(secs)} s ago`);
  /**
   * id: unique on the page; times: unix seconds, one per point; series:
   * [{label, color, values}] (the first gets the area); fmt: a value's words.
   */
  function lineChart(id, times, series, fmt, opts = {}) {
    const W = 1000;
    const H = 100;
    const n = times.length;
    const have = n > 1 && series.some((s) => s.values.length === n);
    const top = have ? Math.max(0, ...series.flatMap((s) => s.values)) : 0;
    const max = niceMax(top * 1.08);
    S.charts[id] = { times, series, fmt, max };
    const x = (i) => (n > 1 ? (i / (n - 1)) * W : 0);
    const y = (v) => H - (Math.min(v, max) / max) * H;
    let svg = `<svg class="lc-svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" aria-hidden="true"><defs>`;
    series.forEach((s, k) => {
      svg += `<linearGradient id="g-${id}-${k}" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="${s.color}" stop-opacity="0.22"/><stop offset="1" stop-color="${s.color}" stop-opacity="0"/></linearGradient>`;
    });
    svg += "</defs>";
    for (const g of [0, 0.5, 1]) svg += `<line class="lc-grid${g === 1 ? " base" : ""}" x1="0" x2="${W}" y1="${g * H}" y2="${g * H}"/>`;
    if (have && top > 0) {
      series.forEach((s, k) => {
        const d = smoothPath(s.values.map((v, i) => [x(i), y(v)]));
        if (!d) return;
        if (k === 0) svg += `<path d="${d}L${W},${H}L0,${H}Z" fill="url(#g-${id}-${k})"/>`;
        svg += `<path class="lc-line" stroke="${s.color}" d="${d}"/>`;
      });
    }
    svg += "</svg>";
    const yl = have && top > 0 ? [max, max / 2].map((v, i) => `<span class="lc-y" style="top:${i * 50}%">${esc(fmt(v))}</span>`).join("") : "";
    const why = !have ? opts.empty || "Collecting the first readings" : top === 0 ? opts.flat || "Nothing in this time" : "";
    const now = times[n - 1];
    const xl = have
      ? `<div class="lc-x"><span>${esc(span(now - times[0]))}</span><span>${esc(span((now - times[0]) / 2))}</span><span>Now</span></div>`
      : "";
    return `<div class="lc${opts.short ? " short" : ""}" data-chart="${esc(id)}"><div class="lc-plot">${svg}${yl}${why ? `<div class="chart-empty">${esc(why)}</div>` : ""}<div class="lc-hover"></div></div>${xl}</div>`;
  }
  /** The crosshair and the readout under the pointer, on the chart it is over. */
  function paintHover() {
    for (const el of document.querySelectorAll(".lc-hover")) {
      const id = el.closest(".lc")?.dataset.chart;
      const c = S.charts[id];
      const h = S.hover;
      if (!c || !h || h.id !== id || c.times.length < 2 || !c.series.some((s) => s.values.some((v) => v > 0))) {
        if (el.childElementCount) el.replaceChildren();
        continue;
      }
      const n = c.times.length;
      const i = Math.max(0, Math.min(n - 1, Math.round(h.frac * (n - 1))));
      const left = (i / (n - 1)) * 100;
      const line = document.createElement("div");
      line.className = "lc-cross";
      line.style.left = `${left}%`;
      const parts = [line];
      for (const s of c.series) {
        const v = s.values[i] ?? 0;
        const d = document.createElement("div");
        d.className = "lc-dot";
        d.style.left = `${left}%`;
        d.style.top = `${100 - (Math.min(v, c.max) / c.max) * 100}%`;
        d.style.background = s.color;
        parts.push(d);
      }
      const tip = document.createElement("div");
      tip.className = "lc-tip";
      const when = document.createElement("div");
      when.className = "lc-tip-when";
      when.textContent = tickTime(c.times[i]);
      tip.append(when);
      for (const s of c.series) {
        const row = document.createElement("div");
        row.className = "lc-tip-row";
        const key = document.createElement("span");
        key.className = "lc-key";
        key.style.background = s.color;
        const val = document.createElement("b");
        val.textContent = c.fmt(s.values[i] ?? 0);
        const name = document.createElement("span");
        name.textContent = s.label;
        row.append(key, val, name);
        tip.append(row);
      }
      if (left > 60) tip.style.right = `${100 - left}%`;
      else tip.style.left = `${left}%`;
      tip.classList.toggle("flip", left > 60);
      parts.push(tip);
      el.replaceChildren(...parts);
    }
  }
  const legend = (items) =>
    `<div class="legend">${items
      .map(([label, color, value]) => `<span><span class="lc-key" style="background:${color}"></span>${esc(label)} <b class="sel" style="font-weight:550;color:var(--fg)">${esc(value)}</b></span>`)
      .join("")}</div>`;

  /** The link's traffic over the last ten minutes, from the service's own buckets (core/shared/traffic.rs). */
  function trafficSeries() {
    const tr = D()?.traffic;
    const per = tr?.bucket_secs || 5;
    // The last bucket is still filling: it would read as a drop.
    const hist = (tr?.history || []).slice(0, -1);
    return {
      times: hist.map((b) => b.start + per),
      out: hist.map((b) => b.sent / per),
      in: hist.map((b) => b.received / per),
      games: hist.map((b) => b.games / per),
    };
  }
  /** The page's own once-a-second readings, as five-second means: two minutes. */
  function localSeries(values) {
    const now = Date.now() / 1000;
    const out = [];
    for (let i = values.length % 5; i + 5 <= values.length; i += 5) out.push(values.slice(i, i + 5).reduce((a, v) => a + v, 0) / 5);
    return { times: out.map((_, i) => now - (out.length - 1 - i) * 5), values: out };
  }

  // ── building blocks ──────────────────────────────────────────────────────
  const dot = (tone, cls = "") => `<span class="dot tone-${tone} ${cls}"></span>`;
  const chip = (tone, text) =>
    tone === "plain"
      ? `<span class="chip">${esc(text)}</span>`
      : `<span class="chip toned tone-${tone}">${dot(tone)}${esc(text)}</span>`;
  const board = (title, body, note = "", bodyCls = "") =>
    `<div class="board">${title ? `<div class="board-head"><div class="board-title">${esc(title)}</div>${note ? `<div class="board-note">${note}</div>` : ""}</div>` : ""}<div class="board-body ${bodyCls}">${body}</div></div>`;
  const kv = (rows) =>
    `<div class="kv">${rows
      .filter(Boolean)
      .map(([k, v]) => `<div class="k">${esc(k)}</div><div class="v">${v ?? DASH}</div>`)
      .join("")}</div>`;
  const empty = (title, body = "", compact = false) =>
    `<div class="empty${compact ? " compact" : ""}"><div class="empty-title">${esc(title)}</div>${body ? `<div>${esc(body)}</div>` : ""}</div>`;
  const note = (tone, text, action = "") =>
    `<div class="note tone-${tone}">${icon("alert")}<div style="flex:1">${esc(text)}</div>${action}</div>`;
  const stat = (label, value, sub = "", ic = "", text = false) =>
    `<div class="stat"><div class="stat-label">${ic ? icon(ic) : ""}${esc(label)}</div><div class="stat-value${text ? " text" : ""}" title="${text ? value.replace(/<[^>]*>/g, "") : ""}">${value}</div>${sub ? `<div class="stat-sub">${sub}</div>` : `<div class="stat-sub">&nbsp;</div>`}</div>`;
  const bar = (fraction, tone = "muted") =>
    `<div class="bar tone-${tone}"><i style="width:${Math.max(0, Math.min(1, fraction || 0)) * 100}%"></i></div>`;
  const btn = (label, act, attrs = "", cls = "", ic = "") =>
    `<button class="btn ${cls}" data-act="${esc(act)}" ${attrs}>${ic ? icon(ic) : ""}${esc(label)}</button>`;
  const copyBtn = (text) =>
    `<button class="btn icon ghost trail" data-act="copy" data-text="${esc(text)}" title="Copy" aria-label="Copy">${icon("copy")}</button>`;
  const mono = (t) => `<span class="mono sel">${esc(t)}</span>`;
  const toneFor = (f) => (f >= 0.9 ? "bad" : f >= 0.75 ? "warn" : "muted");

  // ── the machine's switches ───────────────────────────────────────────────
  const SWITCHES = [
    {
      key: "awake_hold",
      name: "Keep awake",
      desc: "Stops this machine from sleeping while the agent runs.",
    },
    {
      key: "claude_remote_control",
      name: "Claude Remote Control",
      desc: "Runs Claude so it can be driven from claude.ai and the phone.",
    },
    {
      key: "santree",
      name: "Santree sessions",
      desc: "Lets santree open terminal sessions on this machine.",
      mac: true,
    },
  ];

  function switchValue(key) {
    const set = ST()?.settings;
    const real = set ? !!set[key] : !!ST()?.[key];
    const p = S.pending[key];
    if (p) {
      if (real === p.want || Date.now() > p.until) delete S.pending[key];
      else return { on: p.want, busy: true };
    }
    return { on: real, busy: false };
  }

  function switchRow(sw) {
    const st = ST();
    const set = st?.settings;
    const { on, busy } = switchValue(sw.key);
    const failed = set?.failed?.find((f) => f.key === sw.key);
    const pending = set?.pending?.find((f) => f.key === sw.key);
    const mayChange = st && set?.may_change !== false;
    let desc = `<div class="setting-desc">${esc(sw.desc)}</div>`;
    if (sw.key === "awake_hold" && st?.hold_error)
      desc = `<div class="setting-desc tone tone-bad">${esc(st.hold_error)}</div>`;
    if (failed)
      desc = `<div class="setting-desc tone tone-bad">${esc(`Not changed: ${failed.why || "the service refused it"}`)}</div>`;
    else if (pending)
      desc = `<div class="setting-desc tone tone-warn">${esc(pending.via === "box" ? "Waiting for the box to agree." : "Being applied.")}</div>`;
    else if (busy) desc = `<div class="setting-desc">Changing…</div>`;
    return `<div class="setting"><div class="setting-text"><div class="setting-name">${esc(sw.name)}</div>${desc}</div><button class="switch" role="switch" aria-checked="${on}" data-busy="${busy}" aria-label="${esc(sw.name)}" data-act="set" data-key="${sw.key}" ${mayChange ? "" : "disabled"}></button></div>`;
  }
  const switches = () =>
    SWITCHES.filter((s) => !s.mac || isMac())
      .map(switchRow)
      .join("");

  // ── sections: each returns [{id, cls, html}] ─────────────────────────────
  const B = (id, cls, html) => ({ id, cls, html });

  function noticeBlocks() {
    const st = ST();
    const out = [];
    if (!st) return out;
    if (st.restart_pending) out.push(note("warn", "An update is installed. The service restarts to finish it."));
    else if (st.update_available)
      out.push(note("info", `Version ${st.update_available} is available.`, btn("Update now", "post", 'data-do="updates.check"', "", "download")));
    if (st.rolled_back) out.push(note("bad", "The last update failed its checks and was rolled back."));
    return out.length ? [B("notices", "span-12 stack", out.join(""))] : [];
  }

  function downBlocks() {
    const p = S.p;
    return [
      B(
        "down",
        "span-12",
        `<div class="down"><div class="down-icon">${icon("alert")}</div><div class="down-title">The agent service is not answering</div><div class="down-body">This window reads everything from the service. It may be starting, updating or stopped.</div>${p?.error ? `<div class="tail">${esc(p.error)}</div>` : ""}<div class="btn-row">${btn("Open the logs", "post", 'data-do="open.logs"', "", "folder")}${btn("Show status", "post", 'data-do="status.show"', "", "pulse")}</div></div>`,
      ),
    ];
  }

  function overview() {
    if (S.p && !S.p.ok) return downBlocks();
    const st = ST();
    const d = D();
    const ls = linkState();
    const r = S.rates;
    const svc = d?.service;
    const tray = S.p?.tray?.usage;
    const mem = (svc?.memory_bytes || 0) + (tray?.memory_bytes || 0);
    const cpu = (r.cpuSvc ?? 0) + (r.cpuTray ?? 0);
    const tunnel = tunnelState(st?.controller?.tunnel);
    const blocks = [];
    blocks.push(
      B(
        "hero",
        "span-12",
        `<div class="board"><div class="hero">${dot(ls.tone, "lg")}<div class="hero-text"><div class="hero-title">${esc(ls.title)}</div><div class="hero-sub">${esc(ls.sub || "")}</div></div>${
          S.p?.app_url && st?.controller?.state === "approved"
            ? btn("Open in Daedalus", "post", 'data-do="open.machine"', "primary", "external")
            : st?.controller?.state === "unpaired" || !st?.controller
              ? isMac()
                ? btn("Log in", "post", 'data-do="account.log_in"', "primary", "login")
                : btn("Pair", "post", 'data-do="account.pair"', "primary", "login")
              : ""
        }</div></div>`,
      ),
    );
    blocks.push(...noticeBlocks());
    blocks.push(
      B(
        "stats",
        "span-12",
        `<div class="board"><div class="stats">${stat("Sending", split(rate(r.out)), d?.traffic ? `${bytes(d.traffic.sent?.bytes)} in total` : "", "up")}${stat(
          "Receiving",
          split(rate(r.in)),
          d?.traffic ? `${bytes(d.traffic.received?.bytes)} in total` : "",
          "down",
        )}${stat("Tunnel", `${esc(tunnel.text)}`, st?.controller?.tunnel?.last_handshake_secs != null ? `Handshake ${duration(st.controller.tunnel.last_handshake_secs)} ago` : "WireGuard to the box")}${stat(
          "Agent CPU",
          split(`${cpu.toFixed(1)} %`),
          "Service and this app",
          "cpu",
        )}${stat("Agent memory", split(bytes(mem)), "Service and this app")}${stat("Up", esc(duration(st?.uptime_secs)), st ? `Machine ${duration(st.os_uptime_secs)}` : "")}</div></div>`,
      ),
    );
    blocks.push(
      B(
        "traffic",
        "span-8",
        board(
          "Link traffic",
          ((t) => lineChart("ov-traffic", t.times, [{ label: "Sent", color: "var(--series-out)", values: t.out }, { label: "Received", color: "var(--series-in)", values: t.in }], rate, { empty: d?.traffic ? "Collecting the first readings" : "Nothing flows until the link is up", flat: "Nothing on the link in the last 10 minutes" }))(trafficSeries()) + `<div style="margin-top:10px">${legend([["Sent", "var(--series-out)", rate(r.out)], ["Received", "var(--series-in)", rate(r.in)]])}</div>`,
          "Last 10 minutes",
        ),
      ),
    );
    blocks.push(B("switches", "span-4", board("This machine", switches(), "", "tight")));
    blocks.push(B("work", "span-6", board("Workloads", workloadsTable(), "", "tight")));
    blocks.push(B("recent", "span-6", board("Latest activity", recentLog(), `<a class="faint" data-act="nav" data-to="activity" style="cursor:default">All activity</a>`, "tight")));
    return blocks;
  }

  function workloadsTable() {
    const st = ST();
    const d = D();
    const rows = [];
    const c = st?.claude;
    const [ct, ctext] = c ? CLAUDE[c.state] || CLAUDE.unknown : CLAUDE.off;
    rows.push(["claude", "Claude", chip(ct, ctext), c?.sessions != null ? `${c.sessions} session${c.sessions === 1 ? "" : "s"}` : ""]);
    const rn = st?.runners;
    const running = (rn?.runs || []).filter((x) => x.phase === "running" || x.phase === "preparing");
    rows.push([
      "runners",
      "Runners",
      !rn || !rn.enabled ? chip("muted", "Off") : running.length ? chip("ok", `${running.length} running`) : chip("plain", "Idle"),
      rn?.enabled ? `${rn.slots ?? 0} slot${rn.slots === 1 ? "" : "s"}` : "",
    ]);
    const g = d?.games;
    const playing = [g?.league?.running && "League", g?.aoe?.running && "Age of Empires"].filter(Boolean);
    rows.push(["gaming", "Gaming", playing.length ? chip("ok", playing.join(", ")) : chip("plain", "Not playing"), S.rates.games ? `${rate(S.rates.games)} to the box` : ""]);
    const pv = d?.providers;
    rows.push([
      "providers",
      "Providers",
      pv ? (pv.running ? chip(pv.healthy === false ? "warn" : "ok", pv.healthy === false ? "Unhealthy" : "Running") : chip("muted", "Stopped")) : chip("muted", "None"),
      pv ? `${(pv.loaded || []).length} loaded` : "",
    ]);
    return `<table><tbody>${rows
      .map(([to, name, state, extra]) => `<tr data-act="nav" data-to="${to}"><td style="width:38%">${esc(name)}</td><td>${state}</td><td class="num dim">${esc(extra)}</td></tr>`)
      .join("")}</tbody></table>`;
  }

  function logRow(l, mini) {
    const lvl = (l.level || "info").toLowerCase();
    const src = mini ? "" : `<span class="log-src">${l.src === "app" ? "app" : "service"}</span>`;
    return `<div class="log-row lvl-${esc(lvl)}"><span class="log-time">${esc(clock(l.at))}</span>${src}<span class="log-lvl">${esc(lvl)}</span><span class="log-text">${esc(l.text)}</span></div>`;
  }
  function recentLog() {
    const last = S.log.slice(-8);
    if (!last.length) return empty("Nothing logged yet", "", true);
    return `<div class="log log-mini" style="padding:4px 0 6px">${last.map((l) => logRow(l, true)).join("")}</div>`;
  }

  function network() {
    if (S.p && !S.p.ok) return downBlocks();
    const st = ST();
    const d = D();
    const tr = d?.traffic;
    const r = S.rates;
    const c = st?.controller;
    const blocks = [];
    blocks.push(
      B(
        "stats",
        "span-12",
        `<div class="board"><div class="stats">${stat("Sending", split(rate(r.out)), "", "up")}${stat("Receiving", split(rate(r.in)), "", "down")}${stat("Sent", split(bytes(tr?.sent?.bytes)), tr ? `${int(tr.sent?.lines)} messages` : "")}${stat(
          "Received",
          split(bytes(tr?.received?.bytes)),
          tr ? `${int(tr.received?.lines)} messages` : "",
        )}${stat("Connections", esc(int(tr?.connections)), "Since the service started")}</div></div>`,
      ),
    );
    blocks.push(
      B(
        "chart",
        "span-12",
        board(
          "Link traffic",
          `${((t) => lineChart("net-traffic", t.times, [{ label: "Sent", color: "var(--series-out)", values: t.out }, { label: "Received", color: "var(--series-in)", values: t.in }], rate, { empty: tr ? "Collecting the first readings" : "Nothing flows until the link is up", flat: "Nothing on the link in the last 10 minutes" }))(trafficSeries())}<div style="margin-top:10px">${legend([
            ["Sent", "var(--series-out)", rate(r.out)],
            ["Received", "var(--series-in)", rate(r.in)],
          ])}</div>`,
          "Everything on the link to the box, last 10 minutes",
        ),
      ),
    );
    const kinds = tr?.kinds || [];
    blocks.push(
      B(
        "kinds",
        "span-12",
        board(
          "What flows",
          kinds.length
            ? `<table><thead><tr><th>Kind</th><th>Direction</th><th class="num">Rate</th><th class="num">Messages</th><th class="num">Bytes</th><th class="num">Last</th></tr></thead><tbody>${kinds
                .map(
                  (k) =>
                    `<tr><td>${esc(kindName(k.kind))} <span class="faint mono" style="font-size:11px">${esc(k.kind)}</span></td><td class="dim">${k.dir === "out" ? `${icon("up")} To the box` : `${icon("down")} From the box`}</td><td class="num">${esc(rate(r.kinds[kindKey(k)]))}</td><td class="num">${int(k.lines)}</td><td class="num">${bytes(k.bytes)}</td><td class="num dim">${esc(ago(k.last_at))}</td></tr>`,
                )
                .join("")}</tbody></table>`
            : empty("Nothing has crossed the link yet", tr ? "" : "The link is not up."),
          "By message kind, since the service started",
          "tight",
        ),
      ),
    );
    const t = c?.tunnel;
    const ts = tunnelState(t);
    blocks.push(
      B(
        "link",
        "span-6",
        board(
          "Link",
          c
            ? kv([
                ["State", chip(linkState().tone, words(c.state))],
                ["Box", c.address ? mono(c.address) : DASH],
                ["Found via", c.found_via ? esc(words(c.found_via)) : DASH],
                ["Since", c.since ? esc(stamp(c.since)) : DASH],
                c.error ? ["Last error", `<span class="bad-ink sel">${esc(c.error)}</span>`] : null,
              ])
            : empty("Not linked", isMac() ? "Log in to a box from Settings." : "Pair with a box from Settings.", true),
        ),
      ),
    );
    blocks.push(
      B(
        "tunnel",
        "span-6",
        board(
          "Tunnel",
          t
            ? kv([
                ["State", chip(ts.tone, ts.text)],
                ["Endpoint", t.endpoint ? mono(t.endpoint) : DASH],
                ["Resolved", t.resolved ? mono(t.resolved) : DASH],
                ["Address", t.address ? mono(t.address) : DASH],
                ["Handshake", num(t.last_handshake_secs) ? `${esc(duration(t.last_handshake_secs))} ago` : DASH],
                ["Received / sent", `${bytes(t.rx_bytes)} / ${bytes(t.tx_bytes)}`],
                t.error ? ["Error", `<span class="bad-ink sel">${esc(t.error)}</span>`] : null,
              ])
            : empty("No tunnel", "This machine reaches the box directly.", true),
        ),
      ),
    );
    const ifs = d?.telemetry?.network || [];
    blocks.push(
      B(
        "ifs",
        "span-12",
        board(
          "Interfaces",
          ifs.length
            ? `<div style="padding:6px 14px 12px">${((o, i) => lineChart("ifs", o.times, [{ label: "Sending", color: "var(--series-out)", values: o.values }, { label: "Receiving", color: "var(--series-in)", values: i.values }], rate, { short: true }))(localSeries(S.hist.ifOut), localSeries(S.hist.ifIn))}</div>` +
                `<table><thead><tr><th>Interface</th><th class="num">Receiving</th><th class="num">Sending</th><th class="num">Received</th><th class="num">Sent</th></tr></thead><tbody>${ifs
                  .slice()
                  .sort((a, b) => (b.rx_bps || 0) + (b.tx_bps || 0) - (a.rx_bps || 0) - (a.tx_bps || 0))
                  .map(
                    (n) =>
                      `<tr><td class="mono">${esc(n.interface)}</td><td class="num">${rate(n.rx_bps)}</td><td class="num">${rate(n.tx_bps)}</td><td class="num dim">${bytes(n.rx_bytes)}</td><td class="num dim">${bytes(n.tx_bytes)}</td></tr>`,
                  )
                  .join("")}</tbody></table>`
            : empty("No interface readings", telemetryWhy(), true),
          "All traffic on this machine, not only the agent's",
          "tight",
        ),
      ),
    );
    return blocks;
  }

  function telemetryWhy() {
    const lvl = D()?.telemetry_level;
    if (lvl === "off") return "Telemetry is off for this machine.";
    if (lvl === "minimal") return "Telemetry is minimal for this machine.";
    return "The first reading has not arrived yet.";
  }

  function claude() {
    if (S.p && !S.p.ok) return downBlocks();
    const st = ST();
    const c = st?.claude;
    const [tone, text] = c ? CLAUDE[c.state] || CLAUDE.unknown : CLAUDE.off;
    const blocks = [];
    const req = st?.claude_restart_requested
      ? note("info", "A restart was asked for. It happens within a few seconds.")
      : st?.claude_update_requested
        ? note("info", "An update was asked for. Claude restarts on the new version.")
        : "";
    if (req) blocks.push(B("req", "span-12", req));
    blocks.push(
      B(
        "head",
        "span-12",
        `<div class="board"><div class="hero">${dot(tone, "lg")}<div class="hero-text"><div class="hero-title">${esc(text)}</div><div class="hero-sub">${esc(c?.detail || (c ? "" : "Claude Remote Control is off on this machine."))}</div></div><div class="btn-row">${btn("Update", "post", 'data-do="claude.update"', "", "download")}${btn("Restart", "post", 'data-do="claude.restart"', "primary", "refresh")}</div></div></div>`,
      ),
    );
    blocks.push(
      B(
        "facts",
        "span-7",
        board(
          "Details",
          c
            ? kv([
                ["Signed in", c.signed_in == null ? DASH : c.signed_in ? "Yes" : '<span class="warn-ink">No</span>'],
                ["Sessions", esc(int(c.sessions))],
                ["Running for", c.started_at ? esc(since(c.started_at)) : DASH],
                ["Claude Code", c.cli_version ? mono(c.cli_version) : DASH],
                ["Remote Control", c.server_version ? mono(c.server_version) : DASH],
                st?.policy?.claude_workdir ? ["Folder", mono(st.policy.claude_workdir)] : null,
              ])
            : empty("No report from Claude", "Turn on Claude Remote Control to run it here.", true),
        ),
      ),
    );
    blocks.push(
      B(
        "ctl",
        "span-5",
        board(
          "Control",
          switchRow(SWITCHES[1]) +
            `<div class="setting"><div class="setting-text"><div class="setting-name">Claude's log</div><div class="setting-desc">What Remote Control printed.</div></div>${btn("Open", "post", 'data-do="open.claude_log"', "", "folder")}</div>`,
          "",
          "tight",
        ),
      ),
    );
    return blocks;
  }

  const PHASE = {
    preparing: ["warn", "Preparing"],
    running: ["ok", "Running"],
    finished: ["plain", "Finished"],
    failed: ["bad", "Failed"],
    stopped: ["muted", "Stopped"],
    unknown: ["muted", "Unknown"],
  };
  const RELEASE = {
    none: "Not downloaded",
    downloading: "Downloading",
    ready: "Ready",
    failed: "Download failed",
    unknown: "Unknown",
  };

  function runners() {
    if (S.p && !S.p.ok) return downBlocks();
    const rn = ST()?.runners;
    if (!rn || !rn.enabled)
      return [
        B(
          "off",
          "span-12",
          board(
            "",
            empty("Runners are off for this machine", "GitHub Actions jobs run here once they are turned on from this machine's page in Daedalus.") +
              (S.p?.app_url ? `<div class="btn-row" style="justify-content:center;margin-bottom:14px">${btn("Open in Daedalus", "post", 'data-do="open.machine"', "", "external")}</div>` : ""),
          ),
        ),
      ];
    const runs = rn.runs || [];
    const active = runs.filter((x) => x.phase === "running" || x.phase === "preparing");
    const cpu = active.reduce((a, x) => a + (x.cpu_percent || 0), 0);
    const mem = active.reduce((a, x) => a + (x.memory_bytes || 0), 0);
    const blocks = [];
    if (rn.blocked) blocks.push(B("blocked", "span-12", note("warn", `Runners are held back: ${rn.blocked}`)));
    if (rn.release === "failed" && rn.release_message) blocks.push(B("rel", "span-12", note("bad", rn.release_message)));
    blocks.push(
      B(
        "stats",
        "span-12",
        `<div class="board"><div class="stats">${stat("Running", esc(`${active.length} of ${rn.slots ?? 0}`), "Jobs in their slots")}${stat("CPU", split(`${cpu.toFixed(0)} %`), "Of one core, all jobs", "cpu")}${stat("Memory", split(bytes(mem)), "All jobs")}${stat(
          "Runner",
          rn.version ? mono(rn.version) : DASH,
          esc(RELEASE[rn.release] || words(rn.release)),
          "",
          true,
        )}${stat("Account", rn.user ? mono(rn.user) : DASH, "Jobs run as this user", "", true)}</div></div>`,
      ),
    );
    blocks.push(
      B(
        "runs",
        "span-12",
        board(
          "Jobs",
          runs.length
            ? `<table><thead><tr><th>Job</th><th>State</th><th class="num">CPU</th><th class="num">Memory</th><th class="num">Time</th></tr></thead><tbody>${runs
                .map((x) => {
                  const [t, label] = PHASE[x.phase] || PHASE.unknown;
                  const startMs = when(x.started_at);
                  const endMs = when(x.ended_at);
                  const took = startMs ? duration(((endMs ?? Date.now()) - startMs) / 1000) : "–";
                  const live = x.phase === "running" || x.phase === "preparing";
                  const sub = [x.repo, x.step && live ? `step: ${x.step}` : "", x.message, x.exit != null && !live ? `exit ${x.exit}` : ""].filter(Boolean).join(" · ");
                  const tail = live && x.log_tail?.length ? `<div class="tail" style="margin-top:8px">${esc(x.log_tail.slice(-8).join("\n"))}</div>` : "";
                  return `<tr><td><div>${esc(x.job || x.name)}</div><div class="second">${esc(sub)}</div>${tail}</td><td class="nowrap">${chip(t, label)}</td><td class="num">${live ? pct(x.cpu_percent) : DASH}</td><td class="num">${live ? bytes(x.memory_bytes) : DASH}</td><td class="num dim">${esc(took)}<div class="second">${esc(live ? "" : ago(x.ended_at))}</div></td></tr>`;
                })
                .join("")}</tbody></table>`
            : empty("No jobs yet", "Jobs show here as GitHub hands them to this machine."),
          "",
          "tight",
        ),
      ),
    );
    return blocks;
  }

  function gameCard(id, name, mark, g, phases) {
    let tone = "muted";
    let state = "Not running";
    if (g?.error) {
      tone = "bad";
      state = g.error;
    } else if (g?.running) {
      const playing = g.phase === "InProgress" || g.phase === "playing";
      tone = playing ? "ok" : "warn";
      state = phases[g.phase] || words(g.phase) || "Running";
    } else if (g?.phase && phases[g.phase]) {
      state = phases[g.phase];
    }
    const sub = [g?.since && g.running ? `for ${since(g.since)}` : "", g?.detail || ""].filter(Boolean).join(" · ");
    return board(
      "",
      `<div class="game"><div class="game-badge">${mark}</div><div style="min-width:0;flex:1"><div class="game-name">${esc(name)}</div><div class="game-state">${dot(tone)} ${esc(state)}</div>${sub ? `<div class="game-state sel" style="margin-top:2px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(sub)}</div>` : ""}</div></div>`,
    );
  }

  function gaming() {
    if (S.p && !S.p.ok) return downBlocks();
    const g = D()?.games;
    const kinds = (D()?.traffic?.kinds || []).filter((k) => GAME_KINDS.includes(k.kind));
    const r = S.rates;
    return [
      B("league", "span-6 keep-half", gameCard("league", "League of Legends", "LoL", g?.league, LEAGUE)),
      B("aoe", "span-6 keep-half", gameCard("aoe", "Age of Empires II", "AoE", g?.aoe, AOE)),
      B(
        "stream",
        "span-12",
        board(
          "Streaming to the box",
          `<div style="padding:4px 14px 10px">${((t) => lineChart("games", t.times, [{ label: "To the box", color: "var(--series-out)", values: t.games }], rate, { flat: "Nothing streamed in the last 10 minutes" }))(trafficSeries())}</div>` +
            (kinds.length
              ? `<table><thead><tr><th>Stream</th><th class="num">Rate</th><th class="num">Messages</th><th class="num">Bytes</th><th class="num">Last</th></tr></thead><tbody>${kinds
                  .map(
                    (k) =>
                      `<tr><td>${esc(kindName(k.kind))}${k.dir === "in" ? ' <span class="faint">from the box</span>' : ""}</td><td class="num">${esc(rate(r.kinds[kindKey(k)]))}</td><td class="num">${int(k.lines)}</td><td class="num">${bytes(k.bytes)}</td><td class="num dim">${esc(ago(k.last_at))}</td></tr>`,
                  )
                  .join("")}</tbody></table>`
              : empty("No game data sent yet", "League and Age of Empires readings and screen pictures go to the box while a game runs.", true)),
          `Now ${esc(rate(r.games))}`,
          "tight",
        ),
      ),
    ];
  }

  function providers() {
    if (S.p && !S.p.ok) return downBlocks();
    const pv = D()?.providers;
    if (!pv)
      return [B("none", "span-12", board("", empty("No model server here", "Lemonade can be installed on this machine from AI › Providers in Daedalus.")))];
    const tone = pv.running ? (pv.healthy === false ? "warn" : "ok") : "muted";
    const state = pv.running ? (pv.healthy === false ? "Running, not healthy" : "Running") : pv.manual_off ? "Turned off" : "Stopped";
    const lc = pv.lifecycle;
    const blocks = [];
    if (pv.error) blocks.push(B("err", "span-12", note("bad", pv.error)));
    if (lc?.phase && lc.phase !== "idle" && lc.phase !== "done")
      blocks.push(B("lc", "span-12", note("info", `${words(lc.request || "change")}: ${words(lc.phase)}${lc.message ? `. ${lc.message}` : ""}`)));
    blocks.push(
      B(
        "head",
        "span-12",
        `<div class="board"><div class="hero">${dot(tone, "lg")}<div class="hero-text"><div class="hero-title">${esc(pv.kind === "lemonade" ? "Lemonade" : words(pv.kind))} <span class="muted" style="font-weight:450">${esc(pv.version || "")}</span></div><div class="hero-sub">${esc(state)}${pv.port ? ` on port ${esc(pv.port)}` : ""}${pv.read_at ? `, read ${esc(ago(pv.read_at))}` : ""}</div></div></div></div>`,
      ),
    );
    const loaded = pv.loaded || [];
    blocks.push(
      B(
        "loaded",
        "span-12",
        board(
          "Loaded models",
          loaded.length
            ? `<table><thead><tr><th>Model</th><th>Device</th><th class="num">Context</th><th></th></tr></thead><tbody>${loaded
                .map((m) => `<tr><td class="mono">${esc(m.id)}</td><td class="dim">${esc(m.device || "–")}</td><td class="num">${int(m.max_context)}</td><td class="num">${m.pinned ? chip("plain", "Pinned") : ""}</td></tr>`)
                .join("")}</tbody></table>`
            : empty("Nothing loaded", "Models load when something asks for them.", true),
          Array.isArray(pv.models) ? `${pv.models.length} installed` : "",
          "tight",
        ),
      ),
    );
    const dl = Array.isArray(pv.downloads) ? pv.downloads : [];
    if (dl.length)
      blocks.push(
        B(
          "dl",
          "span-12",
          board(
            "Downloads",
            `<table><tbody>${dl
              .map((x) => {
                const f = num(x.total_bytes) && x.total_bytes ? (x.done_bytes || x.downloaded_bytes || 0) / x.total_bytes : num(x.percent) ? x.percent / 100 : 0;
                return `<tr><td class="mono">${esc(x.model || x.id || x.name || "")}</td><td style="width:40%">${bar(f, "info")}</td><td class="num">${pct(f * 100)}</td></tr>`;
              })
              .join("")}</tbody></table>`,
            "",
            "tight",
          ),
        ),
      );
    blocks.push(
      B(
        "facts",
        "span-12",
        board(
          "Details",
          kv([
            ["Process", pv.pid ? mono(pv.pid) : DASH],
            ["Runs as", pv.owner ? mono(pv.owner) : DASH],
            ["Starts", pv.startup ? esc(words(pv.startup)) : DASH],
            pv.no_user_session ? ["Session", '<span class="warn-ink">No one is logged in, so it cannot start</span>'] : null,
            Array.isArray(pv.backends) && pv.backends.length ? ["Backends", esc(pv.backends.map((b) => (typeof b === "string" ? b : b.name || b.id)).join(", "))] : null,
          ]),
        ),
      ),
    );
    return blocks;
  }

  function machine() {
    if (S.p && !S.p.ok) return downBlocks();
    const st = ST();
    const t = D()?.telemetry;
    const blocks = [];
    blocks.push(
      B(
        "facts",
        "span-12",
        `<div class="board"><div class="stats">${stat("Model", esc(t?.machine?.model || t?.machine?.chip || st?.cpu || "–"), esc(t?.machine?.manufacturer || ""), "", true)}${stat("System", esc(st?.os_name || st?.os || "–"), esc([st?.os_version, st?.arch].filter(Boolean).join(" · ")), "", true)}${stat(
            "CPU",
            split(pct(t?.cpu?.usage_pct)),
            esc(t?.cpu ? `${t.cpu.cores ?? "?"} cores${num(t.cpu.temperature_c) ? `, ${Math.round(t.cpu.temperature_c)} °C` : ""}` : ""),
            "cpu",
          )}${stat(
            "Memory",
            split(bytes(t?.memory?.used_bytes)),
            t?.memory?.total_bytes ? `of ${bytes(t.memory.total_bytes)}` : st?.memory_bytes ? `of ${bytes(st.memory_bytes)}` : "",
          )}${stat("Up", esc(duration(st?.os_uptime_secs)), st?.booted_at ? `Since ${esc(stamp(st.booted_at))}` : "")}</div></div>`,
      ),
    );
    if (!t) {
      blocks.push(B("none", "span-12", board("", empty("No telemetry from this machine", telemetryWhy()))));
      return blocks;
    }
    blocks.push(
      B(
        "cpu",
        "span-6",
        board(
          "Processor",
          kv([
            ["Model", esc(t.cpu?.model || st?.cpu || "–")],
            ["Cores", esc(`${t.cpu?.cores ?? "–"} cores, ${t.cpu?.threads ?? "–"} threads`)],
            ["Frequency", num(t.cpu?.frequency_mhz) ? esc(`${(t.cpu.frequency_mhz / 1000).toFixed(2)} GHz`) : DASH],
            ["Load", Array.isArray(t.cpu?.load) ? mono(t.cpu.load.map((x) => (num(x) ? x.toFixed(2) : x)).join("  ")) : num(t.cpu?.load) ? mono(t.cpu.load.toFixed(2)) : DASH],
            ["In use", `${esc(pct(t.cpu?.usage_pct))}<div style="flex:1">${bar((t.cpu?.usage_pct || 0) / 100, toneFor((t.cpu?.usage_pct || 0) / 100))}</div>`],
          ]),
        ),
      ),
    );
    const m = t.memory || {};
    const mf = m.total_bytes ? (m.used_bytes || 0) / m.total_bytes : 0;
    blocks.push(
      B(
        "mem",
        "span-6",
        board(
          "Memory",
          kv([
            ["Used", `${esc(`${bytes(m.used_bytes)} of ${bytes(m.total_bytes)}`)}<div style="flex:1">${bar(mf, toneFor(mf))}</div>`],
            ["Available", esc(bytes(m.available_bytes))],
            m.cached_bytes != null ? ["Cached", esc(bytes(m.cached_bytes))] : null,
            m.compressed_bytes != null ? ["Compressed", esc(bytes(m.compressed_bytes))] : null,
            m.committed_bytes != null ? ["Committed", esc(`${bytes(m.committed_bytes)} of ${bytes(m.commit_limit_bytes)}`)] : null,
            m.swap_total_bytes ? ["Swap", esc(`${bytes(m.swap_used_bytes)} of ${bytes(m.swap_total_bytes)}`)] : null,
          ]),
        ),
      ),
    );
    const disks = t.disks || [];
    blocks.push(
      B(
        "disks",
        "span-12",
        board(
          "Disks",
          disks.length
            ? `<table><thead><tr><th>Volume</th><th style="width:34%">Used</th><th class="num">Free</th><th class="num">Size</th></tr></thead><tbody>${disks
                .map((x) => {
                  const f = x.total_bytes ? (x.used_bytes || 0) / x.total_bytes : 0;
                  return `<tr><td><span class="mono">${esc(x.mount)}</span><div class="second">${esc([x.name, x.fs, x.kind].filter(Boolean).join(" · "))}</div></td><td>${esc(pct(f * 100))}${bar(f, toneFor(f))}</td><td class="num">${bytes(x.free_bytes)}</td><td class="num dim">${bytes(x.total_bytes)}</td></tr>`;
                })
                .join("")}</tbody></table>`
            : empty("No disks reported", "", true),
          "",
          "tight",
        ),
      ),
    );
    const gpus = t.gpus || [];
    if (gpus.length)
      blocks.push(
        B(
          "gpus",
          "span-12",
          board(
            "Graphics",
            `<table><thead><tr><th>GPU</th><th class="num">In use</th><th class="num">Memory</th><th class="num">Temperature</th><th class="num">Power</th></tr></thead><tbody>${gpus
              .map(
                (x) =>
                  `<tr><td>${esc(x.name)}<div class="second">${esc([x.vendor, x.driver && `driver ${x.driver}`].filter(Boolean).join(" · "))}</div></td><td class="num">${pct(x.usage_pct)}</td><td class="num">${x.vram_total_bytes ? `${bytes(x.vram_used_bytes)} of ${bytes(x.vram_total_bytes)}` : "–"}</td><td class="num">${num(x.temperature_c) ? `${Math.round(x.temperature_c)} °C` : "–"}</td><td class="num">${num(x.power_w) ? `${Math.round(x.power_w)} W` : "–"}</td></tr>`,
              )
              .join("")}</tbody></table>`,
            "",
            "tight",
          ),
        ),
      );
    const temps = t.temperatures || [];
    const bat = t.battery;
    blocks.push(
      B(
        "temps",
        bat ? "span-6" : "span-12",
        board(
          "Temperatures",
          temps.length
            ? `<table><tbody>${temps
                .slice()
                .sort((a, b) => (b.celsius || 0) - (a.celsius || 0))
                .slice(0, 10)
                .map((x) => `<tr><td>${esc(x.label)}</td><td class="num ${x.celsius >= 90 ? "bad-ink" : x.celsius >= 80 ? "warn-ink" : ""}">${num(x.celsius) ? `${Math.round(x.celsius)} °C` : "–"}</td></tr>`)
                .join("")}</tbody></table>`
            : empty("No sensors reported", "", true),
          "",
          "tight",
        ),
      ),
    );
    if (bat)
      blocks.push(
        B(
          "bat",
          "span-6",
          board(
            "Battery",
            kv([
              ["Charge", `${esc(pct(bat.percent))}<div style="flex:1">${bar((bat.percent || 0) / 100, bat.percent < 15 ? "bad" : "muted")}</div>`],
              ["State", esc(bat.charging ? "Charging" : "On battery")],
              ["Health", esc(pct(bat.health_pct))],
              ["Cycles", esc(int(bat.cycles))],
              bat.condition ? ["Condition", esc(bat.condition)] : null,
              bat.low_power ? ["Low Power Mode", "On"] : null,
            ]),
          ),
        ),
      );
    const procs = (t.processes || []).slice().sort((a, b) => (b.cpu_pct || 0) - (a.cpu_pct || 0)).slice(0, 12);
    blocks.push(
      B(
        "procs",
        "span-12",
        board(
          "Busiest processes",
          procs.length
            ? `<table><thead><tr><th>Process</th><th class="num">PID</th><th class="num">CPU</th><th class="num">Memory</th></tr></thead><tbody>${procs
                .map((x) => `<tr><td>${esc(x.name)}</td><td class="num dim">${esc(x.pid)}</td><td class="num">${pct(x.cpu_pct, 1)}</td><td class="num">${bytes(x.memory_bytes)}</td></tr>`)
                .join("")}</tbody></table>`
            : empty("No processes reported", telemetryWhy(), true),
          t.process_count ? `${int(t.process_count)} running` : "",
          "tight",
        ),
      ),
    );
    const up = t.updates;
    blocks.push(
      B(
        "updates",
        "span-12",
        board(
          "System updates",
          !up
            ? empty("Not checked", "", true)
            : up.error
              ? `<div style="padding:4px 14px 10px">${note("bad", up.error)}</div>`
              : (up.reboot_pending ? `<div style="padding:4px 14px 6px">${note("warn", "A restart is needed to finish installing updates.")}</div>` : "") +
                ((up.pending || []).length
                  ? `<table><thead><tr><th>Update</th><th class="num">Size</th><th></th></tr></thead><tbody>${up.pending
                      .map((x) => `<tr><td>${esc(x.title)}${x.severity ? `<div class="second">${esc(words(x.severity))}</div>` : ""}</td><td class="num dim">${bytes(x.size_bytes)}</td><td class="num">${x.restart ? chip("plain", "Restart") : ""}</td></tr>`)
                      .join("")}</tbody></table>`
                  : empty("Up to date", "", true)),
          up?.checked_at ? `Checked ${esc(ago(up.checked_at))}` : "",
          "tight",
        ),
      ),
    );
    if ((t.errors || []).length)
      blocks.push(B("errs", "span-12", board("Readings that failed", `<div class="tail">${esc(t.errors.join("\n"))}</div>`)));
    return blocks;
  }

  function settings() {
    const st = ST();
    const p = S.p;
    const c = st?.controller;
    const set = st?.settings;
    const prefs = p?.prefs || { menu_bar_icon: true, theme: "system" };
    const blocks = [];
    blocks.push(
      B(
        "machine",
        "span-12",
        board(
          "This machine",
          p && !p.ok ? empty("The service is not answering", "These switches come back when it does.", true) : switches(),
          set?.node ? `Shared with the box` : "",
          "tight",
        ),
      ),
    );
    const themeBtn = (v, label) => `<button aria-pressed="${prefs.theme === v}" data-act="theme" data-v="${v}">${label}</button>`;
    blocks.push(
      B(
        "app",
        "span-12",
        board(
          "This app",
          `<div class="setting"><div class="setting-text"><div class="setting-name">${isMac() ? "Show in the menu bar" : "Show in the notification area"}</div><div class="setting-desc">${
            isMac() ? "When hidden, open the app again to bring this window back." : "When hidden, open the app from the Start menu to bring this window back."
          }</div></div><button class="switch" role="switch" aria-checked="${!!prefs.menu_bar_icon}" data-act="pref-icon" aria-label="Show the icon"></button></div><div class="setting"><div class="setting-text"><div class="setting-name">Appearance</div></div><div class="seg" role="group" aria-label="Appearance">${themeBtn("system", "System")}${themeBtn("light", "Light")}${themeBtn("dark", "Dark")}</div></div>`,
          "Only on this computer",
          "tight",
        ),
      ),
    );
    const acct = !p?.ok
      ? ""
      : isMac()
      ? !c || c.state === "unpaired"
        ? btn("Log in", "post", 'data-do="account.log_in"', "", "login")
        : btn("Log out", "confirm", 'data-what="logout"', "", "logout")
      : !c || c.state === "unpaired"
        ? btn("Pair with a box", "post", 'data-do="account.pair"', "", "login")
        : "";
    blocks.push(
      B(
        "conn",
        "span-12",
        board(
          "Connection",
          kv([
            ["State", chip(linkState().tone, linkState().title)],
            ["Box", c?.address ? `${mono(c.address)}${copyBtn(c.address)}` : DASH],
            ["Daedalus", p?.app_url ? `${mono(p.app_url)}<button class="btn icon ghost trail" data-act="post" data-do="open.machine" title="Open this machine's page" aria-label="Open this machine's page">${icon("external")}</button>` : DASH],
            ["Machine", set?.node ? `${mono(set.node)}${copyBtn(set.node)}` : DASH],
            ["This machine's key", set?.fingerprint ? `${mono(set.fingerprint_short || set.fingerprint)}${copyBtn(set.fingerprint)}` : DASH],
            ["The box's key", c?.controller_fingerprint ? `${mono(c.controller_fingerprint.slice(0, 23))}${copyBtn(c.controller_fingerprint)}` : DASH],
            set?.operator ? ["Operator", mono(set.operator)] : null,
            acct ? ["Account", acct] : null,
          ]),
        ),
      ),
    );
    const last = st?.last_update_result;
    blocks.push(
      B(
        "updates",
        "span-6",
        board(
          "Updates",
          kv([
            ["Version", mono(st?.version || p?.tray?.version || "–")],
            st?.version && p?.tray?.version && st.version !== p.tray.version ? ["This app", mono(p.tray.version)] : null,
            ["Last check", st?.last_update_check ? esc(ago(st.last_update_check)) : DASH],
            last ? ["Result", esc(typeof last === "string" ? last : JSON.stringify(last))] : null,
            st?.updated_from ? ["Updated from", `${mono(st.updated_from)} <span class="faint">${esc(ago(st.updated_at))}</span>`] : null,
          ]) + `<div class="btn-row" style="margin-top:10px">${btn("Check for updates", "post", 'data-do="updates.check"', "primary", "refresh")}</div>`,
        ),
      ),
    );
    blocks.push(
      B(
        "trouble",
        "span-6",
        board(
          "Troubleshoot",
          `<div class="btn-row">${btn("Open the logs", "post", 'data-do="open.logs"', "", "folder")}${btn("Claude's log", "post", 'data-do="open.claude_log"', "", "folder")}${btn("Show status", "post", 'data-do="status.show"', "", "pulse")}</div><div class="setting-desc" style="margin-top:10px">Logging at ${esc(D()?.log_level || "info")}.</div>`,
        ),
      ),
    );
    blocks.push(
      B(
        "leave",
        "span-12",
        board(
          "",
          `<div class="setting" style="padding:0"><div class="setting-text"><div class="setting-name">Quit the app</div><div class="setting-desc">The service and Claude keep running.</div></div>${btn("Quit", "confirm", 'data-what="quit"', "", "power")}</div>${
            isMac()
              ? `<div class="setting" style="padding:10px 0 0;margin-top:10px"><div class="setting-text"><div class="setting-name">Uninstall</div><div class="setting-desc">Removes the agent, its service and its settings from this Mac.</div></div>${btn("Uninstall…", "confirm", 'data-what="uninstall"', "danger", "trash")}</div>`
              : ""
          }`,
        ),
      ),
    );
    return blocks;
  }

  const RENDER = { overview, network, claude, runners, gaming, providers, machine, settings };

  // ── shell ────────────────────────────────────────────────────────────────
  const $ = (sel, root = document) => root.querySelector(sel);
  let els = {};

  function buildShell() {
    document.body.innerHTML = `<div class="shell"><aside class="rail"><div class="rail-top" data-drag></div><div class="ident" data-drag><div class="ident-mark">${icon("server")}<span class="dot" id="ident-dot"></span></div><div style="min-width:0"><div class="ident-name sel" id="ident-name">This machine</div><div class="ident-sub" id="ident-sub">Agent</div></div></div><nav class="nav" id="nav" aria-label="Sections">${NAV.map(
      (g) =>
        `<div class="nav-group">${g.group ? `<div class="nav-label">${esc(g.group)}</div>` : ""}${g.items
          .map(([id, label]) => `<button class="nav-item" data-act="nav" data-to="${id}" id="nav-${id}">${icon(id)}<span>${esc(label)}</span><span class="badge" id="badge-${id}"></span></button>`)
          .join("")}</div>`,
    ).join("")}</nav></aside><main class="panel"><header class="page-head" data-drag><div class="page-title" id="title"></div><div class="page-caption" id="caption"></div><div class="grow"></div><div id="head-tools"></div></header><div class="scroll" id="scroll"><div class="grid" id="grid"></div></div><div id="logview" hidden style="flex:1;min-height:0;display:flex;flex-direction:column"></div></main></div><div class="toasts" id="toasts" aria-live="polite"></div>`;
    els = { title: $("#title"), caption: $("#caption"), scroll: $("#scroll"), grid: $("#grid"), logview: $("#logview"), tools: $("#head-tools") };
  }

  function setPlatform(pl) {
    S.platform = pl === "windows" ? "windows" : "macos";
    document.documentElement.dataset.platform = S.platform;
  }
  function setTheme(t) {
    if (t === "light" || t === "dark") document.documentElement.dataset.theme = t;
    else delete document.documentElement.dataset.theme;
  }

  const CAPTIONS = {
    overview: () => "",
    network: () => "The link to the box and this machine's interfaces",
    activity: () => "The service's log and this app's, newest last",
    claude: () => "Claude Remote Control on this machine",
    runners: () => "GitHub Actions jobs run here",
    gaming: () => "Games the agent reads, and what it sends",
    providers: () => "Model servers on this machine",
    machine: () => (D()?.telemetry?.sampled_at ? `Read ${ago(D().telemetry.sampled_at)}` : ""),
    settings: () => "",
  };

  function renderHead() {
    els.title.textContent = TITLES[S.section] || "";
    const cap = CAPTIONS[S.section]?.() || "";
    if (els.caption.textContent !== cap) els.caption.textContent = cap;
  }

  function renderRail() {
    const st = ST();
    const ls = linkState();
    $("#ident-dot").className = `dot tone-${ls.tone}`;
    const name = st?.hostname || "This machine";
    if ($("#ident-name").textContent !== name) $("#ident-name").textContent = name;
    const sub = `${ls.title} · ${st?.version || S.p?.tray?.version || ""}`.replace(/ · $/, "");
    if ($("#ident-sub").textContent !== sub) $("#ident-sub").textContent = sub;
    const badges = {};
    const c = st?.claude;
    if (c && CLAUDE[c.state]) badges.claude = { tone: CLAUDE[c.state][0], text: "" };
    const active = (st?.runners?.runs || []).filter((x) => x.phase === "running" || x.phase === "preparing").length;
    if (active) badges.runners = { text: String(active) };
    const g = D()?.games;
    if (g?.league?.running || g?.aoe?.running) badges.gaming = { tone: "ok", text: "" };
    const errs = S.log.filter((l) => l.level === "error" && Date.now() - (when(l.at) || 0) < 10 * 60 * 1000).length;
    if (errs) badges.activity = { tone: "bad", text: String(errs) };
    if (st?.update_available) badges.settings = { tone: "info", text: "" };
    for (const id of ORDER) {
      const el = $(`#badge-${id}`);
      const b = badges[id];
      const html = b ? `${b.tone ? "" : ""}${esc(b.text)}` : "";
      const cls = `badge${b?.tone ? ` dotted tone-${b.tone}` : ""}`;
      if (el.className !== cls) el.className = cls;
      if (el.innerHTML !== html) el.innerHTML = html;
      $(`#nav-${id}`).setAttribute("aria-current", id === S.section ? "page" : "false");
    }
  }

  function renderSection(force) {
    renderHead();
    if (S.section === "activity") {
      els.scroll.hidden = true;
      els.logview.hidden = false;
      els.logview.style.display = "flex";
      renderActivity(force);
      return;
    }
    els.logview.hidden = true;
    els.logview.style.display = "none";
    els.scroll.hidden = false;
    els.tools.innerHTML = "";
    const blocks = RENDER[S.section]();
    const same = !force && blocks.length === S.blocks.length && blocks.every((b, i) => b.id === S.blocks[i].id && b.cls === S.blocks[i].cls);
    if (!same) {
      els.grid.innerHTML = blocks.map((b) => `<div class="${b.cls}" data-b="${esc(b.id)}">${b.html}</div>`).join("");
    } else {
      blocks.forEach((b, i) => {
        if (b.html !== S.blocks[i].html) {
          const el = els.grid.children[i];
          if (el) el.innerHTML = b.html;
        }
      });
    }
    S.blocks = blocks;
    paintHover();
  }

  // ── activity ─────────────────────────────────────────────────────────────
  const LEVELS = { all: 4, info: 2, warn: 1, error: 0 };
  const RANK = { error: 0, warn: 1, info: 2, debug: 3, trace: 4 };
  function passes(l) {
    const f = S.logFilter;
    if ((RANK[l.level] ?? 2) > LEVELS[f.level]) return false;
    if (f.source !== "all" && l.src !== f.source) return false;
    if (f.q && !l.text.toLowerCase().includes(f.q)) return false;
    return true;
  }

  function renderActivity(force) {
    const f = S.logFilter;
    if (force || !$("#log", els.logview)) {
      const seg = (name, v, label) => `<button aria-pressed="${f[name] === v}" data-act="logf" data-k="${name}" data-v="${v}">${label}</button>`;
      els.logview.innerHTML = `<div class="log-bar"><div class="seg" role="group" aria-label="Level">${seg("level", "all", "All")}${seg("level", "info", "Info")}${seg("level", "warn", "Warnings")}${seg("level", "error", "Errors")}</div><div class="seg" role="group" aria-label="Source">${seg("source", "all", "Both")}${seg(
        "source",
        "service",
        "Service",
      )}${seg("source", "app", "This app")}</div><label class="search">${icon("search")}<input id="logq" type="text" placeholder="Filter" value="${esc(f.q)}" spellcheck="false" autocomplete="off"></label><div class="grow" style="flex:1"></div><button class="btn" data-act="logpause" id="logpause">${icon(f.paused ? "play" : "pause")}${f.paused ? "Follow" : "Pause"}</button></div><div class="log" id="log" tabindex="0"></div><div class="log-foot" id="logfoot"></div>`;
      S.lastLogRendered = 0;
    }
    const box = $("#log", els.logview);
    const rows = S.log.filter(passes);
    if (force || S.lastLogRendered === 0 || S.logDirty === "full") {
      box.innerHTML = rows.length ? rows.map((l) => logRow(l)).join("") : `<div class="empty">${esc(S.log.length ? "No line matches the filter" : "Nothing logged yet")}</div>`;
    } else if (S.logDirty === "append" && !f.paused) {
      const fresh = S.log.slice(S.logAppendFrom).filter(passes);
      if (fresh.length) {
        const emptyEl = box.querySelector(".empty");
        if (emptyEl) emptyEl.remove();
        box.insertAdjacentHTML("beforeend", fresh.map((l) => logRow(l)).join(""));
        while (box.children.length > MAX_LOG) box.firstChild.remove();
      }
    }
    S.logDirty = null;
    S.lastLogRendered = S.log.length;
    if (!f.paused) box.scrollTop = box.scrollHeight;
    const svc = S.log.filter((l) => l.src === "service").length;
    const foot = `<span>${int(rows.length)} shown</span><span>${int(svc)} from the service, ${int(S.log.length - svc)} from this app</span><span class="right">${f.paused ? "Paused" : "Following"} · service logs at ${esc(D()?.log_level || "info")}</span>`;
    const footEl = $("#logfoot", els.logview);
    if (footEl.innerHTML !== foot) footEl.innerHTML = foot;
  }

  // ── navigation ───────────────────────────────────────────────────────────
  function navigate(section) {
    if (!RENDER[section] && section !== "activity") return;
    if (S.section === section) return;
    S.section = section;
    S.blocks = [];
    els.scroll.scrollTop = 0;
    renderRail();
    renderSection(true);
  }

  // ── toasts and confirm ───────────────────────────────────────────────────
  const TONE_ICON = { ok: "check", warn: "alert", bad: "alert", info: "alert" };
  function toast(text, tone = "info") {
    tone = ["ok", "warn", "bad", "info"].includes(tone) ? tone : "info";
    const el = document.createElement("div");
    el.className = `toast tone-${tone}`;
    el.setAttribute("role", tone === "bad" ? "alert" : "status");
    el.innerHTML = `<span style="color:var(--tone);display:inline-flex">${icon(TONE_ICON[tone])}</span><span class="sel" style="flex:1">${esc(text)}</span>`;
    $("#toasts").appendChild(el);
    setTimeout(() => el.remove(), tone === "bad" ? 7000 : 3500);
    while ($("#toasts").children.length > 4) $("#toasts").firstChild.remove();
  }

  const CONFIRMS = {
    quit: {
      title: "Quit the app?",
      body: "The service and Claude keep running. Open the app again to bring the window and the icon back.",
      ok: "Quit",
      send: "quit",
    },
    logout: {
      title: "Log out of the box?",
      body: "This Mac stops reporting to the box and leaves its machine list. Log in again to link it.",
      ok: "Log out",
      send: "account.log_out",
      danger: true,
    },
    uninstall: {
      title: "Uninstall the agent?",
      body: "The agent, its service and its settings are removed from this Mac. Claude Remote Control stops. This cannot be undone here.",
      ok: "Uninstall",
      send: "uninstall",
      danger: true,
    },
  };
  let lastFocus = null;
  function confirmAsk(what) {
    const c = CONFIRMS[what];
    if (!c) return;
    closeConfirm();
    lastFocus = document.activeElement;
    const scrim = document.createElement("div");
    scrim.className = "modal-scrim";
    scrim.id = "confirm";
    scrim.innerHTML = `<div class="modal" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby="confirm-body"><div class="modal-title" id="confirm-title">${esc(c.title)}</div><div class="modal-body" id="confirm-body">${esc(c.body)}</div><div class="btn-row"><button class="btn" data-act="confirm-no">Cancel</button><button class="btn ${c.danger ? "destructive" : "primary"}" data-act="confirm-yes" data-send="${esc(c.send)}">${esc(c.ok)}</button></div></div>`;
    document.body.appendChild(scrim);
    $('[data-act="confirm-no"]', scrim).focus();
  }
  function closeConfirm() {
    const el = $("#confirm");
    if (!el) return false;
    el.remove();
    lastFocus?.focus?.();
    return true;
  }

  // A preference changed here shows at once, and holds until the native side
  // reports it (or a few seconds pass), so a read in flight does not undo it.
  function wantPref(change) {
    S.prefPending = { ...(S.prefPending || {}), ...change, until: Date.now() + 4000 };
    if (S.p) S.p.prefs = heldPrefs(S.p.prefs);
    setTheme(S.p?.prefs?.theme ?? change.theme);
  }
  function heldPrefs(prefs) {
    const base = { menu_bar_icon: true, theme: "system", ...(prefs || {}) };
    const want = S.prefPending;
    if (!want) return base;
    const { until, ...fields } = want;
    const done = Object.entries(fields).every(([k, v]) => base[k] === v);
    if (done || Date.now() > until) {
      S.prefPending = null;
      return base;
    }
    return { ...base, ...fields };
  }

  // ── events ───────────────────────────────────────────────────────────────
  document.addEventListener("click", (e) => {
    const t = e.target.closest("[data-act]");
    if (!t) {
      if (e.target.classList?.contains("modal-scrim")) closeConfirm();
      return;
    }
    const a = t.dataset.act;
    switch (a) {
      case "nav":
        navigate(t.dataset.to);
        break;
      case "post": {
        const what = t.dataset.do;
        post(what);
        const said = {
          "updates.check": "Checking for updates",
          "claude.restart": "Restarting Claude",
          "claude.update": "Updating Claude",
        }[what];
        if (said) toast(said, "info");
        break;
      }
      case "set": {
        if (t.disabled) break;
        const key = t.dataset.key;
        const want = t.getAttribute("aria-checked") !== "true";
        S.pending[key] = { want, until: Date.now() + 10000 };
        post("settings.set", { key, value: want });
        renderSection();
        break;
      }
      case "pref-icon": {
        const want = t.getAttribute("aria-checked") !== "true";
        wantPref({ menu_bar_icon: want });
        post("prefs.set", { menu_bar_icon: want });
        renderSection();
        break;
      }
      case "theme": {
        const v = t.dataset.v;
        wantPref({ theme: v });
        post("prefs.set", { theme: v });
        renderSection();
        break;
      }
      case "copy":
        post("copy", { text: t.dataset.text });
        toast("Copied", "ok");
        break;
      case "confirm":
        confirmAsk(t.dataset.what);
        break;
      case "confirm-no":
        closeConfirm();
        break;
      case "confirm-yes":
        post(t.dataset.send);
        closeConfirm();
        break;
      case "logf":
        S.logFilter[t.dataset.k] = t.dataset.v;
        renderActivity(true);
        break;
      case "logpause":
        S.logFilter.paused = !S.logFilter.paused;
        renderActivity(true);
        break;
    }
  });

  document.addEventListener("input", (e) => {
    if (e.target.id === "logq") {
      S.logFilter.q = e.target.value.trim().toLowerCase();
      const pos = e.target.selectionStart;
      S.logDirty = "full";
      renderActivity(false);
      const q = $("#logq");
      if (q && document.activeElement !== q) {
        q.focus();
        q.setSelectionRange(pos, pos);
      }
    }
  });

  // Scrolling up in the log pauses following; back at the bottom resumes it.
  document.addEventListener(
    "scroll",
    (e) => {
      if (e.target.id !== "log") return;
      const box = e.target;
      const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
      if (!atEnd && !S.logFilter.paused && S.userScrolled) {
        S.logFilter.paused = true;
        const b = $("#logpause");
        if (b) b.innerHTML = `${icon("play")}Follow`;
      }
    },
    true,
  );
  // The crosshair follows the pointer over a chart; off every chart it goes.
  document.addEventListener(
    "pointermove",
    (e) => {
      const plot = e.target instanceof Element ? e.target.closest(".lc-plot") : null;
      const id = plot?.closest(".lc")?.dataset.chart;
      if (!plot || !id) {
        if (S.hover) {
          S.hover = null;
          paintHover();
        }
        return;
      }
      const r = plot.getBoundingClientRect();
      S.hover = { id, frac: Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) };
      paintHover();
    },
    { passive: true },
  );
  document.documentElement.addEventListener("pointerleave", () => {
    S.hover = null;
    paintHover();
  });
  document.addEventListener("wheel", () => (S.userScrolled = true), { passive: true, capture: true });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && closeConfirm()) return;
    const mod = e.metaKey || e.ctrlKey;
    if (mod && /^[1-9]$/.test(e.key)) {
      const id = ORDER[Number(e.key) - 1];
      if (id) {
        navigate(id);
        $(`#nav-${id}`)?.focus();
        e.preventDefault();
      }
      return;
    }
    if (mod && e.key === "f" && S.section === "activity") {
      $("#logq")?.focus();
      e.preventDefault();
      return;
    }
    const item = e.target.closest?.(".nav-item");
    if (item && (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End")) {
      const i = ORDER.indexOf(item.dataset.to);
      const j = e.key === "Home" ? 0 : e.key === "End" ? ORDER.length - 1 : (i + (e.key === "ArrowDown" ? 1 : -1) + ORDER.length) % ORDER.length;
      navigate(ORDER[j]);
      $(`#nav-${ORDER[j]}`).focus();
      e.preventDefault();
    }
    // A focused modal keeps the focus inside it.
    const modal = $("#confirm");
    if (modal && e.key === "Tab") {
      const btns = [...modal.querySelectorAll("button")];
      const k = btns.indexOf(document.activeElement);
      const next = e.shiftKey ? (k <= 0 ? btns.length - 1 : k - 1) : (k + 1) % btns.length;
      btns[next].focus();
      e.preventDefault();
    }
  });

  // macOS: the title strips move and zoom the window (the native side does it).
  const CONTROL = "button,input,select,textarea,a,label,[data-act],.seg,.switch,.sel,.mono,td";
  document.addEventListener("mousedown", (e) => {
    if (S.platform !== "macos" || e.button !== 0) return;
    const strip = e.target.closest?.("[data-drag]");
    if (!strip || e.target.closest(CONTROL)) return;
    post("window.drag");
  });
  document.addEventListener("dblclick", (e) => {
    if (S.platform !== "macos") return;
    const strip = e.target.closest?.("[data-drag]");
    if (!strip || e.target.closest(CONTROL)) return;
    post("window.zoom");
  });

  // ── the API ──────────────────────────────────────────────────────────────
  function update(p) {
    if (!p || typeof p !== "object") return;
    if (p.platform && p.platform !== S.platform) setPlatform(p.platform);
    p.prefs = heldPrefs(p.prefs);
    setTheme(p.prefs.theme);
    advance(p);
    S.p = p;
    const lenBefore = S.log.length;
    const how = takeLog(p);
    if (how) {
      S.logDirty = S.logDirty === "full" ? "full" : how;
      S.logAppendFrom = how === "append" ? lenBefore : 0;
    }
    renderRail();
    if (S.section === "activity") {
      if (S.logDirty || !S.logFilter.paused) renderActivity(false);
    } else renderSection(false);
  }

  window.agent = {
    update,
    navigate: (section) => navigate(String(section || "overview")),
    toast: (text, tone) => toast(String(text ?? ""), tone),
  };

  buildShell();
  setPlatform(S.platform);
  renderRail();
  renderSection(true);
  post("ready");
})();
