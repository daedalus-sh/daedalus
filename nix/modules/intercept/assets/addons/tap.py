"""The box's intercept addon: who sent what through the proxy, and what came back.

Loaded by mitmweb from stacks/intercept, AFTER every rule in rules/, so its
hooks see what a rule did. A rule is a plain mitmproxy script, rules/<id>.py;
the one thing it owes this addon is `flow.metadata["rule"] = "<id>"` on every
flow it answers or changes. Such a flow is recorded with the outcome "mocked"
and counted as the rule's hit; every other flow that went upstream untouched
is "passthrough". The rule's module docstring is its description on the tab.

What THIS addon keeps is metadata only: method, host, path (sensitive query
values redacted), status, sizes, timing, and which tenant sent it. No header
and no body is logged or served on :8082, because the requests carry the
tenants' API keys and tokens. mitmweb's own UI (mitm.<domain>, admins only,
behind the Pocket ID gate) shows the full flows, and it holds the last
MAX_FLOWS of them in memory.

Outputs:
  - one JSON line per finished request on stdout (journald → Loki, stack
    "intercept"): the history;
  - :8082/metrics, Prometheus text: the counters and the up/down;
  - :8082/api/state, JSON: tenants, rules, the CA, and the last requests in
    memory, which is what Daedalus's Network › Intercept tab draws.

It also replaces mitmweb's own login with traefik's proof (fleet.webApps
proxyProof): a request to the UI counts as signed in only when it carries
`X-Proxy-Proof` equal to PROXY_PROOF, which traefik sets after the gate let
the request through. mitmweb's own password is refused outright, so the UI
cannot be reached around the gate: a tenant dialling intercept:8081 on its
bridge holds no proof.
"""

import ast
import asyncio
import collections
import glob
import hmac
import ipaddress
import itertools
import json
import os
import re
import socket
import time
from urllib.parse import parse_qsl, urlencode

from mitmproxy import ctx, http
from mitmproxy.version import VERSION

API_PORT = int(os.environ.get("INTERCEPT_API_PORT", "8082"))
RECENT = int(os.environ.get("INTERCEPT_RECENT", "300"))
# Flows mitmweb keeps (with their bodies) before the oldest are dropped.
MAX_FLOWS = int(os.environ.get("INTERCEPT_MAX_FLOWS", "2000"))
PROOF = os.environ.get("PROXY_PROOF", "")
# Tenant → why it is attached, from nix (fleet.intercept.tenants).
TENANTS: dict[str, str] = json.loads(os.environ.get("INTERCEPT_TENANTS", "{}"))
# Distinct hosts the metrics carry before folding the rest into "other".
MAX_HOSTS = 200
SECRET_PARAM = re.compile(r"key|token|secret|pass|auth|sig|session|code|cred", re.I)
PTR_TTL = 300.0
RULES_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "rules")
# Outcomes that are the proxy's own failure, not an answer.
FAILURES = ("refused", "error", "tls-failed")


def _read_rules() -> dict[str, str]:
    """Rule id (file name) → the first line of its docstring."""
    rules = {}
    for path in sorted(glob.glob(os.path.join(RULES_DIR, "*.py"))):
        rid = os.path.splitext(os.path.basename(path))[0]
        try:
            with open(path, encoding="utf-8") as f:
                doc = ast.get_docstring(ast.parse(f.read())) or ""
        except Exception as e:  # mitmproxy reports the script's own error
            doc = f"does not parse: {e}"
        rules[rid] = doc.strip().splitlines()[0] if doc.strip() else ""
    return rules


RULES = _read_rules()


def _esc(v: str) -> str:
    return v.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")


def _redact(path: str) -> str:
    base, sep, query = path.partition("?")
    if not sep:
        return path
    pairs = parse_qsl(query, keep_blank_values=True)
    return base + "?" + urlencode([(k, "[redacted]" if SECRET_PARAM.search(k) else v) for k, v in pairs], safe="[]/:,")


def _short_name(host: str) -> bool:
    """A single-label name: a container on one of the proxy's own bridges."""
    if "." in host or host in ("localhost",):
        return False
    try:
        ipaddress.ip_address(host)
        return False
    except ValueError:
        return True


class Tap:
    def __init__(self) -> None:
        self.started = time.time()
        self.recent: collections.deque = collections.deque(maxlen=RECENT)
        # (tenant, host, outcome, code class) → count
        self.flows: collections.Counter = collections.Counter()
        self.seconds: collections.Counter = collections.Counter()  # tenant → sum
        self.count: collections.Counter = collections.Counter()  # tenant → n
        self.bytes: collections.Counter = collections.Counter()  # (tenant, direction)
        self.tls_failures: collections.Counter = collections.Counter()  # (tenant, host)
        # Per tenant, every request and every one that did not pass cleanly
        # (refused, failed, a TLS handshake refused). Seeded at 0 for each
        # declared tenant: Prometheus' increase() cannot count a series'
        # first sample, and the labelled counters above are born at 1 with
        # every new host, so totals summed from them miss most requests.
        self.requests: collections.Counter = collections.Counter({t: 0 for t in TENANTS})
        self.failed: collections.Counter = collections.Counter({t: 0 for t in TENANTS})
        # Rule id → flows it answered or changed; seeded for the same reason.
        self.hits: collections.Counter = collections.Counter({r: 0 for r in RULES})
        self.last_seen: dict[str, float] = {}
        self.hosts: set[str] = set()
        self.ptr: dict[str, tuple[str, float]] = {}
        self.ca: dict | None = None
        self.server: asyncio.base_events.Server | None = None

    # ── lifecycle ──────────────────────────────────────────────────────────

    async def running(self) -> None:
        self.ca = self._read_ca()
        gated = self._gate_ui()
        self.server = await asyncio.start_server(self._serve, "0.0.0.0", API_PORT)
        self._log(
            {
                "event": "started",
                "version": VERSION,
                "tenants": sorted(TENANTS),
                "rules": sorted(RULES),
                "api": API_PORT,
                "ui": "proof" if gated else "none",
            }
        )

    @staticmethod
    def _gate_ui() -> bool:
        """mitmweb's login, replaced by traefik's proof. False under mitmdump."""
        app = getattr(ctx.master, "app", None)
        if app is None:
            return False
        from mitmproxy.tools.web.app import AuthRequestHandler

        def signed_in(handler) -> bool:
            got = handler.request.headers.get("X-Proxy-Proof", "")
            return bool(PROOF) and hmac.compare_digest(got.encode(), PROOF.encode())

        # Every UI handler (pages, API, websocket) asks this first.
        AuthRequestHandler.get_current_user = signed_in
        # And its fallback, mitmweb's own token or password, never matches.
        app.settings["is_valid_password"] = lambda _password: False
        return True

    @staticmethod
    def _trim_view() -> None:
        view = getattr(ctx.master, "view", None)
        if view is None:
            return
        excess = view.store_count() - MAX_FLOWS
        if excess > 0:
            view.remove(list(itertools.islice(view._store.values(), excess)))

    async def done(self) -> None:
        if self.server is not None:
            self.server.close()

    # ── who is asking ──────────────────────────────────────────────────────

    async def client_connected(self, client) -> None:
        await self._tenant_of(client.peername[0])

    async def _tenant_of(self, ip: str) -> str:
        ip = ip.removeprefix("::ffff:")
        hit = self.ptr.get(ip)
        if hit is not None and time.time() - hit[1] < PTR_TTL:
            return hit[0]
        name = ip
        try:
            # aardvark-dns answers PTR for every container on the bridge.
            loop = asyncio.get_running_loop()
            host, _, _ = await asyncio.wait_for(loop.run_in_executor(None, socket.gethostbyaddr, ip), 2)
            name = host.split(".")[0]
        except Exception:
            pass
        self.ptr[ip] = (name, time.time())
        return name

    def _cached_tenant(self, peer) -> str:
        ip = str(peer[0]).removeprefix("::ffff:") if peer else "?"
        hit = self.ptr.get(ip)
        return hit[0] if hit is not None else ip

    # ── the guard ──────────────────────────────────────────────────────────

    def _refuse_short(self, flow: http.HTTPFlow) -> bool:
        # The proxy also sits on the monitoring bridge (to be scraped), so a
        # tenant asking it for `prometheus` or `loki` would get there. Tenants
        # reach their siblings directly; through here only real hostnames go.
        if not _short_name(flow.request.host):
            return False
        flow.response = http.Response.make(
            403,
            b"intercept: single-label hosts are not proxied; reach containers directly\n",
            {"content-type": "text/plain"},
        )
        flow.metadata["intercept_outcome"] = "refused"
        return True

    def http_connect(self, flow: http.HTTPFlow) -> None:
        if self._refuse_short(flow):
            self._record(flow)

    def requestheaders(self, flow: http.HTTPFlow) -> None:
        if flow.request.method != "CONNECT":
            self._refuse_short(flow)

    # ── what happened ──────────────────────────────────────────────────────

    def response(self, flow: http.HTTPFlow) -> None:
        if flow.request.method != "CONNECT":
            self._record(flow)

    def error(self, flow: http.HTTPFlow) -> None:
        self._record(flow)

    def tls_failed_client(self, data) -> None:
        # The tenant refused the certificate this proxy made for the host:
        # it does not trust the intercept CA, or it pins.
        tenant = self._cached_tenant(data.context.client.peername)
        host = data.conn.sni or (data.context.server.address or ("?",))[0]
        host = self._host_label(str(host))
        self.tls_failures[(tenant, host)] += 1
        self.requests[tenant] += 1
        self.failed[tenant] += 1
        entry = {
            "t": time.time(),
            "tenant": tenant,
            "method": "TLS",
            "scheme": "https",
            "host": host,
            "path": "",
            "status": None,
            "outcome": "tls-failed",
            "ms": None,
            "reqBytes": 0,
            "respBytes": 0,
            "error": str(getattr(data.conn, "error", None) or "client refused the certificate"),
        }
        self.recent.append(entry)
        self.last_seen[tenant] = entry["t"]
        self._log({"event": "flow", **entry})

    def _host_label(self, host: str) -> str:
        if host in self.hosts or len(self.hosts) < MAX_HOSTS:
            self.hosts.add(host)
            return host
        return "other"

    def _record(self, flow: http.HTTPFlow) -> None:
        if flow.metadata.get("intercept_recorded"):
            return
        flow.metadata["intercept_recorded"] = True
        req, resp = flow.request, flow.response
        tenant = self._cached_tenant(flow.client_conn.peername)
        status = resp.status_code if resp is not None else None
        rule = flow.metadata.get("rule")
        outcome = flow.metadata.get("intercept_outcome") or (
            "error" if flow.error else "mocked" if rule else "passthrough"
        )
        if rule:
            self.hits[str(rule)] += 1
        end = (resp.timestamp_end if resp is not None else None) or time.time()
        ms = max(0.0, (end - req.timestamp_start) * 1000) if req.timestamp_start else None
        req_bytes = len(req.raw_content or b"")
        resp_bytes = len(resp.raw_content or b"") if resp is not None and resp.raw_content else 0
        if resp is not None and not resp_bytes:
            resp_bytes = int(resp.headers.get("content-length", "0") or 0)
        host = self._host_label(req.pretty_host)
        code = f"{status // 100}xx" if status else "none"

        self.flows[(tenant, host, outcome, code)] += 1
        self.requests[tenant] += 1
        if outcome in FAILURES:
            self.failed[tenant] += 1
        if ms is not None:
            self.seconds[tenant] += ms / 1000
            self.count[tenant] += 1
        self.bytes[(tenant, "sent")] += req_bytes
        self.bytes[(tenant, "received")] += resp_bytes

        entry = {
            "t": req.timestamp_start or time.time(),
            "tenant": tenant,
            "method": req.method,
            "scheme": req.scheme,
            "host": req.pretty_host,
            "path": _redact(req.path) if req.method != "CONNECT" else "",
            "status": status,
            "outcome": outcome,
            "rule": str(rule) if rule else None,
            "ms": round(ms, 1) if ms is not None else None,
            "reqBytes": req_bytes,
            "respBytes": resp_bytes,
            "error": flow.error.msg if flow.error else None,
        }
        self.recent.append(entry)
        self.last_seen[tenant] = entry["t"]
        self._log({"event": "flow", **entry})
        self._trim_view()

    @staticmethod
    def _log(obj: dict) -> None:
        print(json.dumps(obj, separators=(",", ":")), flush=True)

    # ── the CA ─────────────────────────────────────────────────────────────

    def _read_ca(self) -> dict | None:
        try:
            from cryptography import x509
            from cryptography.hazmat.primitives import hashes

            path = os.path.join(os.path.expanduser(ctx.options.confdir), "mitmproxy-ca-cert.pem")
            with open(path, "rb") as f:
                cert = x509.load_pem_x509_certificate(f.read())
            return {
                "subject": cert.subject.rfc4514_string(),
                "fingerprint": cert.fingerprint(hashes.SHA256()).hex(":").upper(),
                "notBefore": cert.not_valid_before_utc.timestamp(),
                "notAfter": cert.not_valid_after_utc.timestamp(),
            }
        except Exception as e:  # the tab says "unknown", the proxy still runs
            self._log({"event": "ca-unreadable", "error": str(e)})
            return None

    # ── the API ────────────────────────────────────────────────────────────

    def _state(self) -> dict:
        tenants = {}
        for name in sorted(set(TENANTS) | set(self.last_seen)):
            n = sum(c for (t, *_), c in self.flows.items() if t == name)
            errors = sum(c for (t, _, o, _), c in self.flows.items() if t == name and o in FAILURES)
            errors += sum(c for (t, _), c in self.tls_failures.items() if t == name)
            tenants[name] = {
                "declared": name in TENANTS,
                "note": TENANTS.get(name, ""),
                "flows": n,
                "errors": errors,
                "lastSeen": self.last_seen.get(name),
                "avgMs": round(self.seconds[name] / self.count[name] * 1000, 1) if self.count[name] else None,
                "sent": self.bytes[(name, "sent")],
                "received": self.bytes[(name, "received")],
            }
        by_host: collections.Counter = collections.Counter()
        for (_, host, _, _), c in self.flows.items():
            by_host[host] += c
        return {
            "version": VERSION,
            "startedAt": self.started,
            "now": time.time(),
            "mode": "regular",
            "rules": [
                {"id": r, "match": f"rules/{r}.py", "action": doc, "hits": self.hits[r]}
                for r, doc in RULES.items()
            ],
            "tenants": tenants,
            "hosts": [{"host": h, "flows": c} for h, c in by_host.most_common(25)],
            "ca": self.ca,
            "recent": list(reversed(self.recent)),
        }

    def _metrics(self) -> str:
        out = [
            "# HELP intercept_info The running mitmproxy.",
            "# TYPE intercept_info gauge",
            f'intercept_info{{version="{_esc(VERSION)}"}} 1',
            "# TYPE intercept_start_time_seconds gauge",
            f"intercept_start_time_seconds {self.started}",
            "# HELP intercept_rules Rules that answer a request instead of the upstream.",
            "# TYPE intercept_rules gauge",
            f"intercept_rules {len(RULES)}",
            "# HELP intercept_rule_hits_total Flows a rule answered or changed.",
            "# TYPE intercept_rule_hits_total counter",
            *[f'intercept_rule_hits_total{{rule="{_esc(r)}"}} {n}' for r, n in sorted(self.hits.items())],
            "# HELP intercept_tenant_declared A container nix routes through the proxy.",
            "# TYPE intercept_tenant_declared gauge",
        ]
        out += [f'intercept_tenant_declared{{tenant="{_esc(t)}"}} 1' for t in sorted(TENANTS)]
        out += ["# HELP intercept_requests_total Requests, TLS refusals included.", "# TYPE intercept_requests_total counter"]
        out += [f'intercept_requests_total{{tenant="{_esc(t)}"}} {n}' for t, n in sorted(self.requests.items())]
        out += ["# HELP intercept_failed_total Requests that did not pass cleanly.", "# TYPE intercept_failed_total counter"]
        out += [f'intercept_failed_total{{tenant="{_esc(t)}"}} {n}' for t, n in sorted(self.failed.items())]
        out += ["# HELP intercept_flows_total Finished requests.", "# TYPE intercept_flows_total counter"]
        for (t, h, o, c), n in sorted(self.flows.items()):
            out.append(f'intercept_flows_total{{tenant="{_esc(t)}",host="{_esc(h)}",outcome="{o}",code="{c}"}} {n}')
        out += ["# TYPE intercept_tls_failures_total counter"]
        for (t, h), n in sorted(self.tls_failures.items()):
            out.append(f'intercept_tls_failures_total{{tenant="{_esc(t)}",host="{_esc(h)}"}} {n}')
        out += ["# TYPE intercept_flow_seconds summary"]
        for t in sorted(self.count):
            out.append(f'intercept_flow_seconds_sum{{tenant="{_esc(t)}"}} {self.seconds[t]}')
            out.append(f'intercept_flow_seconds_count{{tenant="{_esc(t)}"}} {self.count[t]}')
        out += ["# TYPE intercept_bytes_total counter"]
        for (t, d), n in sorted(self.bytes.items()):
            out.append(f'intercept_bytes_total{{tenant="{_esc(t)}",direction="{d}"}} {n}')
        if self.ca is not None:
            out += ["# TYPE intercept_ca_expiry_seconds gauge", f"intercept_ca_expiry_seconds {self.ca['notAfter']}"]
        return "\n".join(out) + "\n"

    async def _serve(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            head = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), 5)
            line = head.split(b"\r\n", 1)[0].decode("latin-1").split()
            path = line[1] if len(line) > 1 else "/"
            if path == "/metrics":
                status, ctype, body = "200 OK", "text/plain; version=0.0.4", self._metrics().encode()
            elif path == "/api/state":
                status, ctype, body = "200 OK", "application/json", json.dumps(self._state()).encode()
            elif path == "/healthz":
                status, ctype, body = "200 OK", "text/plain", b"ok\n"
            else:
                status, ctype, body = "404 Not Found", "text/plain", b"not found\n"
            writer.write(
                f"HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {len(body)}\r\n"
                "Connection: close\r\n\r\n".encode()
                + body
            )
            await writer.drain()
        except Exception:
            pass
        finally:
            writer.close()


addons = [Tap()]
