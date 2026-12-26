# The native app's contract with the box

Everything the iPhone and iPad app exchanges with the control plane: the pair
link, the join, and the Watch's overview. The server side is
`agent/src/service/web/access/enrollment.rs` and
`agent/src/service/web/phone.rs`. The app's screens are its pages, which ask by
the names of the actions (`agent/controller-core/src/operations/`). A change to
either is a change here in the same commit, with a line under [Changes](#changes).

The link to the controller (the node's ed25519 key, its hello, its telemetry)
is the agent's protocol and is not described here: `agent/README.md`.

## Contents

- [Transport](#transport)
- [Pairing](#pairing): [the link](#the-pair-link), [a home's code](#a-homes-code), [the join](#the-join)
- [The overview](#the-overview)
- [Changes](#changes)

## Transport

The app reaches the box through its own WireGuard tunnel, which runs
in-process. Only the join itself uses direct HTTPS to the box's address, so
the phone must be on a network that reaches it. The tunnel carries exactly two
destinations, both at the box's LAN address (`wireguard.allowed_ips[0]`
without its `/32`):

| Port | What |
|---|---|
| 443/tcp | traefik, HTTPS: `/operations/*` and the pictures for the pages, the overview |
| the port in `controller.address` | the controller's link (the agent's protocol) |

Nothing else at that address answers (the tunnel's firewall drops it), and
no DNS is reachable. So every tunneled HTTPS request is made **to the LAN address,
port 443, with the hostname of `app` as both TLS SNI and `Host`**; the
certificate is a public one for that hostname and is verified normally.

A home without a domain has no such address and no tunnel. There every request
goes over the link itself, as a visit to an app (`agent/src/node/front/`): `app` is
`http://<name>.localhost`, and the home answers only a phone it let in. It works
on the home's own network.

All bodies are JSON, UTF-8. Send `Content-Type: application/json` with a
body. Every response carries `Cache-Control: no-store`.

## Pairing

An owner presses **Add a device** on Devices, chooses whose it is
and whether it can look or also act, and gets a QR code. The phone scans it,
both show the same six digits, and the owner approves with their password.
Before the approval nothing is provisioned and nothing is stored. Bodies and
checks are the Rust library's (`agent/core/src/joining.rs`, then
`agent/core/src/invitation.rs`); the app carries them
(`ios/core/include/daedalus_ios.h`).

### The pair link

```
daedalus://pair?p=<base64url(UTF-8 JSON), unpadded>
```

```ts
type PairPayload = {
  v: 2
  /** The control plane's origin, "https://<hostname>". */
  app: string
  /** The controller key's fingerprint: every answer of the join is held to it. */
  pin: string
  /** 32 random bytes, base64url: the one-use ticket. The box keeps its hash. */
  secret: string
}
```

It lives five minutes and its first valid claim uses it up. A payload whose
`v` is not `2` is refused.

### A home's code

The other QR, shown where a meeting server is on: `meet:1/<host>/<room>/<secret>`
(`agent/core/src/meeting/SPEC.md`). The phone and the home meet at that server
(`POST https://<host>/meet/v1/{join,say,hear,leave}`, some held for 20 seconds),
each shows the other's name, and both people say it is theirs. The two then
share a ticket the server never saw, and the join below runs at the home's own
address with no digits to compare and no second approval. The app's scanner and
**Paste a pairing link** read this code; the Camera app does not open it.

What the home says of itself there may hold `direct`, `<address>:<port>` of its
link: the home has no domain, and the join runs over that link, held to the key
the two met with, instead of HTTPS.

### The join

Every step is a `POST` of JSON to the origin in the link, with no cookie, no
`Authorization` and no redirect followed.

| Step | Path | What |
|---|---|---|
| 1 | `/api/device/pair/ask` | The ticket's hash and a nonce. The box signs both: the phone checks its key against the link's `pin` before the secret leaves it. |
| 2 | `/api/device/pair/claim` | The secret, the phone's new key, its WireGuard public key and its name, signed by that key. The box answers a nonce it drew then, signed. The six digits come from both keys and that nonce. |
| 3 | `/api/device/pair/pickup` | Every 2 seconds, signed by the same key: `waiting`, `declined`, or `approved` with a signed invitation for exactly this key. |
| 4 | `/api/device/pair/challenge` | The invitation's hello, with the hash of the bearer this phone made for itself. |
| 5 | `/api/device/pair/redeem` | The proof. The box makes the tunnel and answers a signed receipt. |

| Status | When |
|---|---|
| 200 | The step's answer. |
| 403 | Refused. It does not say why: used, expired, another key, not approved, or the owner's session or the person's role changed. |
| 429 | Over 60 requests a minute from one address. |
| 503 | The box was busy and did nothing: send the same again. |

What the phone may do is its **level**, under its person's own role: `look` is
every `GET` below, `act` is all of it. An owner changes it at any time, and it
counts from the next request. Today every operation needs an owner.

**Leaving.** Revoke on Devices, and the phone's own `leave` over
the link, end its access and delete its tunnel. After that `/api/v1` answers 401.
Joining again takes a new code.

## The overview

`GET /api/v1/overview`: how the server is, asked by the app itself, its page
closed, for the Watch. It takes `Authorization: Bearer <token>`, the token of
the join (`ddevice_…`). Anything wrong with the token, a device that was
removed, or one whose person is no longer an owner, is the same `401`:

```json
{ "error": { "code": "unauthorized", "message": "bad or missing device token" } }
```

Each part answers for itself. One that could not be read is
`{ "unavailable": string }`, and the Watch leaves it out.

```ts
type Overview = {
  host: Part<{ containers: { down: string[] }; failedUnits: { unit: string }[] }>
  /** The published web apps that do not answer. */
  health: Part<{ failing: string[] }>
  alerts: Part<{ firing: number | null }>
  /** `health` as ZFS says it, "ONLINE"; `passed` is SMART's own verdict. */
  storage: Part<{
    pools: { name: string; health: string }[]
    disks: { passed: boolean | null }[]
  }>
  jobs: Part<{ trouble: { unit: string }[] }>
  apply: Part<{ rebootPending: boolean }>
}
type Part<T> = T | { unavailable: string }
```

## Changes

Append only. A breaking change is a new `/api/v2`, never an edit to v1.

- **v1** (2026-11-12): pairing (`daedalus://pair` v1, `POST /api/node/pair`),
  node tokens, and the endpoints above.
- **2026-11-12**, v1 addition: accessories. `MachineItem.accessories`
  (`AccessoryItem[]`: a phone's paired watch, empty for every other machine),
  `DeviceView.accessories` (`AccessoryView[]`: its facts and its watchOS
  `osReleases`), and `AppleOsReleases.os` gains `'watchos'` on a watch's list.
  Nothing existing changed or moved.
- **2026-11-12**, v1 addition: an accessory is listed as its own machine.
  `GET /machines` lists a phone's watch directly after its phone, as a
  `MachineItem` with `id: "<phone id>.watch"`, `kind: 'accessory'` (a new
  value of `kind`), `os: "watchos"` and the new field `via` (`{ id, name }`
  of its phone; `null` on every other item). `GET /machines/<phone id>.watch`
  answers a third `MachineDetail` variant, `kind: 'accessory'` with
  `accessory: AccessoryView` and `via`; `404` when the phone has no watch.
  `POST /machines/<phone id>.watch/command` is `409 refused`. A phone's
  `accessories` and `device.accessories` are unchanged.
- **2026-12-18**, device invitation candidate. Added the signed challenge
  and redeem routes, device-created capability and optional local transport.
  Existing v1 requests retain their shape.
- **2026-12-22**, pairing is a code, six digits and an approval
  (`daedalus://pair` v2, `ask`, `claim` and `pickup` before the invitation).
  `POST /api/node/pair`, the typed invitation and local transport are gone.
  `/api/v1` is unchanged.
- **2026-12-23** App 0.5.0: no native screens. The bootstrap says whose answers follow (`as`), so the app drops
  what it kept for someone else.
- **2026-12-23** `/api/v1` is the overview alone, with what the Watch reads and
  no more. The rest served the screens of 0.4.0, which is gone, and so are the
  node tokens (`dnode_…`) from before the pairing with a code.
- **2026-12-25** A home's code (`meet:1/…`): two people's yes in place of six
  digits and an approval, where a meeting server is on. The join's own steps,
  and `daedalus://pair` v2, are unchanged.
- **2026-12-25** A home without a domain: `app` is `http://<name>.localhost`, and
  the join and every request go over the link (`direct` in what the home says at
  the meeting). With a domain nothing changed.
