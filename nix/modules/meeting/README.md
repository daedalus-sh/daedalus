# meeting

Two computers that know nothing of each other meet here by a short code, and
two that no direct path joins talk through its relay. It reads nothing, writes
nothing to disk and keeps nothing: a room is gone after ten minutes. The
program is [`agent/meet`](../../../agent/meet), the format
[SPEC.md](../../../agent/core/src/meeting/SPEC.md).

Off by default. On, it is how a computer or a phone joins a home by a code
(`agent/README.md`, Joining by a code). Its hostname must be the `meeting`
of `agent/names/names.json`: programs already installed ask there.

```nix
fleet.modules.meeting = {
  enable = true;
  homes = [ "<the home's public key, 64 hex digits>" ];
  exposeRemotely = true;
};
```

- **Whom it serves.** The homes in `homes`, and nobody when that is empty. A
  home signs a pass for each of its computers; the server keeps no list of them.
  Its key is in the control plane's log at every start ("meeting: this home's
  key"). A home that gets a new key says so itself, signed by the old one or by
  the recovery key, so the old one may stay here.
- **New homes.** `roomsForAll = true` lets any home show a code here. A home made
  a minute ago is on no list, and its first phone needs one. Such homes share
  half of the rooms and never the relay.
- **Who was away.** A pass runs a week. An ended one still opens the relay for a
  minute, for half a year, so a computer can ask its home for a new one.
- **What it learns.** Network addresses, which home, when, how much. Never what
  is said, and no computer's name.
- **Health** is `/healthz`. **Figures** go to Prometheus when the monitoring
  module is on: rooms, refusals, lines at the relay, and
  `meet_relay_sent_bytes_total`, which is what a rented server is billed for.
- **Limits** are in SPEC.md. The relay's speed for one computer is
  `lineBytesPerSecond`; nothing limits what a home sends in a month.

## What it cannot do behind this proxy

A computer learns its own outside address by a question over UDP (port 7842),
and a tunnel carries no UDP. Without the answer two computers behind different
routers mostly stay on the relay, and each takes about three seconds longer to
start. A rented server runs the same program without a proxy: `tls` in its
configuration holds the certificate, the key and that UDP address.

By hand:

```json
{ "listen": "0.0.0.0:443", "url": "https://meet.example.org", "homes": ["…"],
  "tls": { "cert": "/…/fullchain.pem", "key": "/…/key.pem", "udp": "0.0.0.0:7842" },
  "metrics": "127.0.0.1:9100" }
```

## Security updates

The relay is iroh's own, pinned exactly in `agent/meet/Cargo.toml` and
`agent/core/Cargo.toml`: they move together. Eight of its ten security reports
in 2026 were about the relay, so its releases are watched in System › Updates.
