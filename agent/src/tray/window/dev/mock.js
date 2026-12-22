/* A moving feed for preview.html: window.agent.update(payload) once a
   second, shaped like window/mod.rs's payload. Query string:
     ?state=disconnected | service-down | unpaired | pending
     ?platform=windows   ?theme=light|dark   ?section=<id>
     ?quiet=1            (no game, no runner job, no provider) */
(() => {
  const q = new URLSearchParams(location.search);
  const state = q.get("state") || "connected";
  const platform = q.get("platform") === "windows" ? "windows" : "macos";
  const theme = q.get("theme") || "system";
  const quiet = q.has("quiet");
  const mac = platform === "macos";
  const t0 = Date.now();
  const iso = (ms) => new Date(ms).toISOString();
  const ago = (s) => iso(Date.now() - s * 1000);
  let tick = 0;
  let seq = 0;
  let traySeq = 0;
  const hist = [];
  const counters = { sent: 48_210_331, received: 3_902_118, sentLines: 18_220, recvLines: 6_120 };
  const kinds = {
    "telemetry:out": [4100, 31_220_118],
    "status:out": [3900, 2_812_331],
    "claude:out": [1200, 1_402_884],
    "claude_roster:out": [600, 312_002],
    "providers:out": [800, 1_220_404],
    "runners:out": [700, 1_901_331],
    "league:out": [2400, 6_331_002],
    "screen:out": [160, 3_998_220],
    "hb:out": [4000, 120_000],
    "reply:in": [3100, 1_603_331],
    "policy:in": [80, 112_331],
    "policy_request:out": [40, 18_002],
    "hb:in": [2900, 87_000],
  };
  const svcCpu = { v: 812.4 };
  const trayCpu = { v: 61.2 };
  const MSGS = [
    ["info", "link: status sent"],
    ["debug", "telemetry: sampled 214 processes in 38 ms"],
    ["info", "league: gameflow InProgress, reading the live client"],
    ["info", "runners: job build (daedalus-sh/daedalus) step 'cargo test' started"],
    ["warn", "providers: lemonade answered slowly (2.4 s), retrying once"],
    ["info", "claude: roster unchanged, 2 sessions"],
    ["debug", "link: heartbeat answered in 12 ms"],
    ["error", "updates: the release index did not answer: connection reset by peer"],
    ["info", "screen: picture sent (minimap, 61 KB)"],
  ];

  function controller() {
    if (state === "unpaired") return { state: "unpaired", connected: false, address: null, tunnel: null };
    const base = {
      address: "s2.example.home:7443",
      found_via: "dns",
      since: iso(t0 - 3 * 3600 * 1000 - 120_000),
      fingerprint: "SHA256:4f2a9c0e1b7d33aa98c1e2f40d5b6a7c8e9f0a1b2c3d4e5f",
      controller_fingerprint: "SHA256:aa01bc23de45f67890ab12cd34ef5678aa01bc23de45f678",
      rotated: false,
      error: null,
      tunnel: {
        endpoint: "s2.example.home:51820",
        resolved: "203.0.113.24:51820",
        address: "10.8.0.7/32",
        last_handshake_secs: 40 + (tick % 90),
        rx_bytes: 912_331_002 + tick * 4100,
        tx_bytes: 2_101_202_331 + tick * 52_000,
        error: null,
      },
    };
    if (state === "disconnected")
      return { ...base, state: "approved", connected: false, error: "connection refused (os error 61)", tunnel: { ...base.tunnel, last_handshake_secs: 912 } };
    if (state === "pending") return { ...base, state: "pending", connected: true, pairing_code: "123 456", tunnel: null };
    return { ...base, state: "approved", connected: true };
  }

  function telemetry() {
    const w = (a, b) => a + Math.sin(tick / 6) * b;
    return {
      sampled_at: ago(tick % 10),
      machine: { manufacturer: mac ? "Apple" : "Micro-Star International", model: mac ? "MacBook Pro (14-inch, 2024)" : "MS-7E12", chip: mac ? "Apple M4 Pro" : null },
      os: { kernel: mac ? "Darwin 25.1.0" : "10.0.26200", build: mac ? "25B78" : "26200.7019" },
      cpu: { model: mac ? "Apple M4 Pro" : "AMD Ryzen 9 9950X3D", cores: mac ? 14 : 16, threads: mac ? 14 : 32, frequency_mhz: mac ? 4510 : 5700, usage_pct: w(24, 9), load: mac ? [3.1, 2.8, 2.4] : null, temperature_c: w(58, 6) },
      memory: mac
        ? { total_bytes: 48 * 2 ** 30, used_bytes: w(29.4, 1.2) * 2 ** 30, available_bytes: 18.1 * 2 ** 30, cached_bytes: 9.2 * 2 ** 30, compressed_bytes: 2.1 * 2 ** 30, swap_total_bytes: 2 * 2 ** 30, swap_used_bytes: 0.4 * 2 ** 30 }
        : { total_bytes: 64 * 2 ** 30, used_bytes: w(31, 1.5) * 2 ** 30, available_bytes: 33 * 2 ** 30, committed_bytes: 38 * 2 ** 30, commit_limit_bytes: 72 * 2 ** 30 },
      disks: mac
        ? [
            { mount: "/", name: "Macintosh HD", fs: "apfs", kind: "ssd", total_bytes: 994e9, used_bytes: 612e9, free_bytes: 382e9 },
            { mount: "/Volumes/Archive", name: "Archive", fs: "apfs", kind: "hdd", total_bytes: 4e12, used_bytes: 3.71e12, free_bytes: 0.29e12 },
          ]
        : [
            { mount: "C:\\", name: "Windows", fs: "NTFS", kind: "ssd", total_bytes: 1.99e12, used_bytes: 1.21e12, free_bytes: 0.78e12 },
            { mount: "D:\\", name: "Games", fs: "NTFS", kind: "ssd", total_bytes: 3.99e12, used_bytes: 3.52e12, free_bytes: 0.47e12 },
          ],
      gpus: mac
        ? [{ name: "Apple M4 Pro", vendor: "Apple", usage_pct: w(18, 8) }]
        : [{ name: "NVIDIA GeForce RTX 5080", vendor: "NVIDIA", driver: "581.57", vram_total_bytes: 16 * 2 ** 30, vram_used_bytes: w(7.2, 1) * 2 ** 30, usage_pct: w(71, 12), temperature_c: w(66, 4), power_w: w(248, 30) }],
      temperatures: [
        { label: mac ? "CPU performance cores" : "CPU package", celsius: w(64, 6) },
        { label: mac ? "GPU" : "GPU core", celsius: w(57, 4) },
        { label: "SSD", celsius: 41 },
        { label: mac ? "Battery" : "Motherboard", celsius: 33 },
      ],
      network: [
        { interface: mac ? "en0" : "Ethernet", rx_bytes: 81e9 + tick * 2.1e6, tx_bytes: 12e9 + tick * 4e5, rx_bps: Math.max(0, w(2.4e6, 1.9e6)), tx_bps: Math.max(0, w(3.8e5, 2.5e5)) },
        { interface: mac ? "utun4" : "wg-daedalus", rx_bytes: 912e6, tx_bytes: 2.1e9, rx_bps: 4100, tx_bps: Math.max(0, w(52_000, 20_000)) },
        { interface: mac ? "lo0" : "Loopback", rx_bytes: 4e9, tx_bytes: 4e9, rx_bps: 81_000, tx_bps: 81_000 },
      ],
      battery: mac ? { percent: 82 - Math.floor(tick / 60), charging: false, health_pct: 97, cycles: 112, condition: "Normal", low_power: false } : null,
      processes: [
        { name: mac ? "League of Legends" : "League of Legends.exe", pid: 4412, memory_bytes: 2.9e9, cpu_pct: w(38, 8) },
        { name: "cargo", pid: 9120, memory_bytes: 1.2e9, cpu_pct: w(31, 14) },
        { name: mac ? "WindowServer" : "dwm.exe", pid: 311, memory_bytes: 0.6e9, cpu_pct: w(9, 3) },
        { name: "node", pid: 8812, memory_bytes: 0.9e9, cpu_pct: w(6, 2) },
        { name: "daedalus-agent", pid: 1201, memory_bytes: 58e6, cpu_pct: w(1.4, 0.6) },
        { name: "claude", pid: 7211, memory_bytes: 410e6, cpu_pct: w(2.2, 1) },
        { name: mac ? "Safari" : "msedge.exe", pid: 6001, memory_bytes: 1.8e9, cpu_pct: w(4, 2) },
      ],
      process_count: 612,
      updates: mac
        ? { checked_at: ago(3 * 3600), pending: [{ title: "macOS Tahoe 26.2", size_bytes: 3.1e9, severity: "recommended", restart: true }], installed: [], reboot_pending: false, error: null }
        : { checked_at: ago(1800), pending: [{ title: "2026-12 Cumulative Update for Windows 11", size_bytes: 812e6, severity: "important", restart: true }, { title: "Microsoft Defender Antivirus definitions", size_bytes: 61e6, severity: "", restart: false }], installed: [], reboot_pending: true, error: null },
      errors: [],
    };
  }

  function runners() {
    if (quiet) return { enabled: false, slots: 0, runs: [] };
    const started = t0 - 4 * 60 * 1000;
    return {
      enabled: true,
      slots: 2,
      blocked: null,
      user: mac ? "_daedalus-runner" : "DaedalusRunner",
      version: "2.330.0",
      release: "ready",
      release_message: null,
      runs: [
        {
          name: "runner-1",
          repo: "daedalus-sh/daedalus",
          job: "agent (macos-arm64)",
          step: tick % 40 < 20 ? "cargo build --release" : "cargo test",
          cpu_percent: 380 + Math.sin(tick / 3) * 120,
          memory_bytes: 2.4e9 + Math.sin(tick / 5) * 3e8,
          phase: "running",
          message: null,
          exit: null,
          version: "2.330.0",
          started_at: iso(started),
          ended_at: null,
          log_tail: [`   Compiling serde_json v1.0.145`, `   Compiling wry v0.58.2`, `   Compiling daedalus-agent v0.40.0 (/Users/runner/work/agent)`, `    Building [=======>  ] ${300 + tick}/412`],
        },
        { name: "runner-2", repo: "santiagotoscanini/iris", job: "ios (TestFlight)", step: null, cpu_percent: 0, memory_bytes: 0, phase: "finished", message: null, exit: 0, started_at: ago(5400), ended_at: ago(4700), log_tail: [] },
        { name: "runner-2", repo: "santiagotoscanini/anansi", job: "ios (build)", step: null, cpu_percent: 0, memory_bytes: 0, phase: "failed", message: "Process completed with exit code 65", exit: 65, started_at: ago(9000), ended_at: ago(8600), log_tail: [] },
      ],
    };
  }

  function payload() {
    tick++;
    if (state === "service-down")
      return {
        ok: false,
        error: mac ? "connecting to /Library/Application Support/Daedalus/agent.sock: No such file or directory (os error 2)" : "connecting to \\\\.\\pipe\\daedalus-agent: The system cannot find the file specified. (os error 2)",
        platform,
        dashboard: null,
        tray: { version: "0.40.0", usage: { pid: 2201, cpu_secs: (trayCpu.v += 0.004), memory_bytes: 41e6, threads: 9 }, log: trayLog() },
        prefs: prefsNow(),
        app_url: "https://daedalus-app.example.home",
      };
    const linked = state === "connected" || state === "pending";
    const up = linked && state !== "pending";
    const outRate = up ? 26_000 + Math.sin(tick / 4) * 14_000 + (tick % 17 === 0 ? 120_000 : 0) : 0;
    const inRate = up ? 3_500 + Math.sin(tick / 7) * 1_800 : 0;
    counters.sent += outRate;
    counters.received += inRate;
    counters.sentLines += up ? 7 : 0;
    counters.recvLines += up ? 3 : 0;
    if (up)
      for (const k of Object.keys(kinds)) {
        const isGame = /^(league|screen)/.test(k);
        if (quiet && isGame) continue;
        kinds[k][0] += 1;
        kinds[k][1] += Math.round((isGame ? 0.45 : 0.08) * (k.endsWith(":in") ? inRate * 3 : outRate) * (0.6 + Math.random() * 0.8));
      }
    // The service's five-second buckets (core/shared/traffic.rs): ten
    // minutes made up at the first read, then this second's bytes added.
    const nowS = Math.floor(Date.now() / 1000);
    const start = nowS - (nowS % 5);
    if (!hist.length) {
      for (let i = 119; i >= 1; i--) {
        const t = start - i * 5;
        const k = 120 - i;
        const game = !quiet && k > 70;
        const base = up ? 18_000 + Math.sin(k / 9) * 6_000 + Math.sin(k / 2.3) * 2_500 + (game ? 22_000 + Math.sin(k / 3) * 6_000 : 0) : 0;
        const shot = up && game && k % 6 === 0 ? 70_000 : 0;
        hist.push({ start: t, sent: Math.round((base + shot) * 5), received: Math.round((up ? 3_000 + Math.sin(k / 5) * 1_200 : 0) * 5), games: Math.round((game ? 22_000 + shot : 0) * 5) });
      }
    }
    if (hist[hist.length - 1]?.start !== start) {
      hist.push({ start, sent: 0, received: 0, games: 0 });
      while (hist.length > 120) hist.shift();
    }
    const cur = hist[hist.length - 1];
    cur.sent += Math.round(outRate);
    cur.received += Math.round(inRate);
    cur.games += quiet ? 0 : Math.round(outRate * 0.5);
    const ctrl = controller();
    const traffic = state === "unpaired"
      ? null
      : {
          sent: { lines: counters.sentLines, bytes: counters.sent, last_at: iso(Date.now()) },
          received: { lines: counters.recvLines, bytes: counters.received, last_at: iso(Date.now() - 400) },
          connections: 3,
          history: hist.map((b) => ({ ...b })),
          bucket_secs: 5,
          kinds: Object.entries(kinds)
            .map(([k, [lines, bytes]]) => ({ kind: k.split(":")[0], dir: k.split(":")[1], lines, bytes, last_at: ago(/^(policy)/.test(k) ? 600 : 1) }))
            .sort((a, b) => b.bytes - a.bytes),
        };
    const ss = { awake_hold: true, claude_remote_control: true, santree: false };
    for (const a of window.__asks || []) if (a.do === "settings.set") ss[a.key] = a.value;
    const status = {
      agent: "daedalus-agent",
      version: "0.40.0",
      hostname: mac ? "Santiagos-MacBook-Pro" : "GAMING-PC",
      uptime_secs: 3 * 3600 + 180 + tick,
      os_uptime_secs: 4 * 86400 + 7200 + tick,
      booted_at: ago(4 * 86400 + 7200),
      awake_hold: ss.awake_hold,
      hold_error: null,
      update_available: tick > 6 && !quiet ? "0.41.0" : null,
      restart_pending: false,
      policy: { awake_hold: true, claude_remote_control: true, claude_workdir: mac ? "/Users/santiago/projects" : "C:\\Users\\santiago\\projects" },
      claude: quiet
        ? null
        : { state: "running", detail: "Remote Control is serving 2 sessions", cli_version: "2.4.11", server_version: "2.4.11", sessions: 2, started_at: ago(7380), signed_in: true },
      tray: { reporting: true, last_report: ago(1) },
      claude_update_requested: false,
      claude_restart_requested: false,
      settings: {
        node: mac ? "santiagos-macbook-pro" : "gaming-pc",
        fingerprint: "SHA256:4f2a9c0e1b7d33aa98c1e2f40d5b6a7c8e9f0a1b2c3d4e5f",
        fingerprint_short: "4f2a:9c0e:1b7d:33aa",
        linked: linked,
        awake_hold: ss.awake_hold,
        claude_remote_control: ss.claude_remote_control,
        santree: ss.santree,
        pending: [],
        failed: [],
        operator: "santiago",
        may_change: true,
      },
      santree: mac ? { open: 1, max: 4, last_refused: null } : null,
      runners: runners(),
      controller: ctrl,
      os: platform,
      os_name: mac ? "macOS Tahoe" : "Windows 11 Pro",
      os_version: mac ? "26.1" : "25H2",
      arch: mac ? "aarch64" : "x86_64",
      cpu: mac ? "Apple M4 Pro" : "AMD Ryzen 9 9950X3D",
      memory_bytes: mac ? 48 * 2 ** 30 : 64 * 2 ** 30,
      last_update_check: ago(1800),
      last_update_result: "up to date",
    };
    const playing = !quiet && state === "connected";
    return {
      ok: true,
      error: null,
      platform,
      dashboard: {
        status,
        telemetry: state === "unpaired" ? null : telemetry(),
        telemetry_level: state === "unpaired" ? "off" : "full",
        traffic,
        games: {
          league: playing ? { running: true, phase: "InProgress", detail: "Ranked Solo/Duo · Ahri, mid", since: ago(1260 + tick), error: null } : { running: false, phase: null, detail: null, since: null, error: null },
          aoe: { running: false, phase: null, detail: null, since: null, error: null },
        },
        providers: quiet
          ? null
          : {
              kind: "lemonade",
              port: 8000,
              version: "9.1.2",
              running: true,
              healthy: true,
              loaded: [
                { id: "Qwen3-30B-A3B-Instruct-2507-GGUF", device: mac ? "metal" : "vulkan", max_context: 32768, pinned: true },
                { id: "nomic-embed-text-v2-moe-GGUF", device: "cpu", max_context: 2048, pinned: false },
              ],
              models: new Array(11).fill(0),
              downloads: [],
              backends: ["llamacpp", "whispercpp"],
              read_at: ago(2),
              error: null,
              pid: 5121,
              owner: "santiago",
              startup: "login",
              lifecycle: { phase: "idle" },
            },
        service: { pid: 1201, cpu_secs: (svcCpu.v += 0.012 + Math.random() * 0.01), memory_bytes: 58e6 + Math.sin(tick / 9) * 4e6, threads: 23 },
        log: serviceLog(),
        log_level: "info",
      },
      tray: { version: "0.40.0", usage: { pid: 2201, cpu_secs: (trayCpu.v += 0.003), memory_bytes: 41e6, threads: 9 }, log: trayLog() },
      prefs: prefsNow(),
      app_url: state === "unpaired" ? null : "https://daedalus-app.example.home",
    };
  }

  // What the native side would save: the page's own prefs.set asks.
  function prefsNow() {
    const p = { menu_bar_icon: true, theme };
    for (const a of window.__asks || []) if (a.do === "prefs.set") Object.assign(p, a, { do: undefined });
    delete p.do;
    return p;
  }

  function serviceLog() {
    const n = tick === 1 ? 40 : Math.random() < 0.6 ? 1 + Math.floor(Math.random() * 2) : 0;
    const out = [];
    for (let i = 0; i < n; i++) {
      const [level, text] = MSGS[(seq * 7 + i) % MSGS.length];
      seq++;
      out.push({ seq, at: iso(Date.now() - (n - i) * (tick === 1 ? 4000 : 200)), level, text });
    }
    return out;
  }
  function trayLog() {
    if (tick === 1) return [{ seq: ++traySeq, at: iso(Date.now() - 60000), level: "info", text: "window: opened" }];
    if (tick % 15 === 0) return [{ seq: ++traySeq, at: iso(Date.now()), level: "debug", text: "menu: rebuilt (no change)" }];
    return [];
  }

  const go = () => window.agent.update(payload());
  go();
  setInterval(go, 1000);
  if (q.get("section")) window.agent.navigate(q.get("section"));
})();
