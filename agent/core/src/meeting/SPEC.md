# Meeting by a code

The wire format of the talk by which two computers that know nothing of each
other exchange keys and addresses, and of the server between them. Other
programs depend on it. Version 1.

A change to anything below that an older program would misread is a new
version: another `v`, another path, another string in the signatures. No
string here names the product, because it cannot be renamed later.

## What it promises

- The server reads no name, no key and no address, and cannot change one
  unseen. It learns two network addresses, one home's key, the time, and the
  sizes of a few messages.
- A code is good for one guess on each side, once, for ten minutes. A server
  that lies can spend both, one with each computer: two chances in
  1,073,741,824 for a typed code. The people at the computers see it fail.
- Nothing said here stays secret from a quantum computer that comes later, so
  nothing said here may need to. Names, public keys and addresses only.

What it cannot promise: the last message of any talk can be lost or withheld,
and then one side believes it is done and the other does not. A computer
counts as joined when the two first reach each other on a line.

## Conventions

- `lv(a, b, …)`: each part after its length, the length in unsigned LEB128, as
  CPace writes it.
- Bytes in JSON are base64url without padding. Every 32-byte value is one.
- An object with a field not named here is refused, and so is a message longer
  than 8192 bytes.

## The code

`K7QF-M00N42`: four letters for the room, six for the secret, each of
`0123456789ABCDEFGHJKMNPQRSTVWXYZ` (Crockford's 32), drawn evenly. The server
picks the room; the inviting computer draws the secret, and the server never
sees it. A reader ignores case, spaces and `-`, and takes `O` for `0` and `I`
and `L` for `1`; `U` is an error. So `K7QF-MOON42` is the same code.

A QR code holds a link: `meet:1/<host>[:<port>]/<room>/<secret>`, the secret
16 random bytes in base64url. It is not a web address on purpose: a page at
the meeting server could read one, secret and all.

A typed code does not name its server; both computers are set to the same one.
One room has one secret, so a screen that shows both forms opens two rooms.

## The talk

The password is `code:` and the six letters in capitals, or `link:` and the 22
characters of the link's secret.

| | from | message |
|---|---|---|
| 1 | inviter | `{"v":1,"session":…,"share":…}` |
| 2 | joiner | `{"v":1,"share":…,"proof":…}` |
| 3 | inviter | `{"proof":…,"card":…}` |
| 4 | joiner | `{"card":…}` |
| 5 | both, in any order | `{"answer":…}` |

A program that reads a `v` it does not know stops and says that one of the two
needs an update. It reads `v` before it looks at the other fields.

**Shares.** CPace, group ristretto255, hash SHA-512, initiator and responder
(draft-irtf-cfrg-cpace-21, `CPACE-RISTR255-SHA512`):

- `sid`: the 32 random bytes of `session`
- `CI`: `lv("meet/1", room, "inviter", "joiner")`
- `ADa` = `inviter`, `ADb` = `joiner`

A share that is no point, or whose product is the neutral one, ends the talk.

**Keys.** With `ISK` CPace's result and `M1` the bytes of message 1 as sent:

    said = SHA-256(lv("meet/1", room, M1, joiner's share))
    root = HMAC-SHA-256(key: said, ISK)
    key(who, what) = HMAC-SHA-256(key: root, "meet/1 " who " " what 0x01)

which is HKDF-SHA-256 with `said` as the salt. `who` is `inviter` or `joiner`,
`what` is `proof`, `card` or `answer`. `key("both", "secret")` is never sent: two
that joined may go on with it.

**Proofs.** `HMAC-SHA-256(key(who, "proof"), said)`. The joiner's comes first:
an inviter says nothing about itself to one who does not know the code. A wrong
proof ends the talk, and the code with it.

**Cards and answers** are sealed with ChaCha20-Poly1305: key `key(who, "card")`
or `key(who, "answer")`, nonce zero (each key seals one message), additional
data `said`. Sealed is ciphertext then tag, in base64url.

A card is the JSON string of a signed text (below), for `meet/1 card`, bound to
`lv(said, who)`:

    {"name": "Study", "key": <the computer's ed25519 key>,
     "system": "macos" | "windows" | "linux" | "ios" | "ipados", "address": <address note> or null}

An answer is `{"whose": "mine" | "somebody_elses" | "nobodys", "pass": <pass> or null}`:
what the person said when shown the other computer's name. The two have joined
when both said the same and neither said `nobodys`. The inviter's may carry the
newcomer's pass to the home's relay.

## Signed texts

`<body>.<signature>`, both base64url: the JSON's bytes, and an ed25519 signature
by the key the JSON names, over `lv(what, bound, body)`. A reader checks the
bytes it got and never writes the JSON again itself.

**Address note**, for `address/1`, bound to nothing, at most 4096 bytes. Our key
says where its computer is today:

    {"v": 1, "key": …, "number": 7,
     "reach": {"kind": "iroh/1", "address": …, "relays": […], "direct": […]}}

Of two notes by one key the higher `number` counts. The computer is `key` and
stays it; `reach` is whatever carries the line this year. `kind` says how to
read the rest, so another transport is a new kind and not a new computer. `home/1` is a
home on its own network: `address` is its web address, `https://<host>`, and
`direct` holds the `host:port`s of its computers' link.

**Pass**, for `pass/1`, bound to nothing, at most 1024 bytes. A home lets a
computer use one server:

    {"home": <key>, "server": "<host>[:<port>]", "for": "room" | {"line": <address>}, "until": <unix seconds>}

`room` runs ten minutes at most, `line` seven days. Clocks may differ by five
minutes. The server knows homes by key and keeps no list of computers, so a
computer that left its home is refused when its pass runs out. At the relay a
`line` pass still counts for 60 seconds at a time until 180 days after its end:
a computer that was away asks its home for a new one, and the home answers only
who belongs. At most 8 such lines a home, 2 a computer.

**The line.** The transport's handshake proves the transport's key, which is only
an address. Then each side, the caller first, sends two bytes of length (big
endian) and a signed text `{"key": …}`, for `line/1`, bound to `lv(part, value)`:
`part` is `dials` or `answers`, `value` is 32 bytes exported from that very TLS
connection (RFC 8446 7.5, label `line/1`, no context). The answering side sends
nothing until it knows the caller. ALPN: `line/1`.

After the proofs either side opens streams, each a talk of its own: one byte of
length, then the talk's name (`link`, `sessions`), then its bytes. A side drops a
name it does not know. The answering side asks whether the caller may speak
before it reads a stream, and again while the line is open; when the answer turns
to no it reads nothing more and closes. Each side is heard from every 3 seconds;
8 seconds of silence end the line.

## The server

`POST` over HTTPS, JSON both ways, at most 12 KB:

| path | asks | answers |
|---|---|---|
| `/meet/v1/open` | `seat`, `pass` | `room` |
| `/meet/v1/join` | `seat`, `room` | |
| `/meet/v1/say` | `seat`, `room`, `n`, `text` | |
| `/meet/v1/hear` | `seat`, `room`, `n` | `text`, or `{}` after 20 seconds without one |
| `/meet/v1/leave` | `seat`, `room` | |
| `/meet/who` | a home's words | 200, or 403 for a home not served |

`/meet/who` takes the words of `core/src/who.rs`, without the list: who held the
home's settings, one after the other. Where the chain starts from or passes a
key the server serves, it serves the key of today too, until it restarts; a home
that is turned away says them again. Such a body may be 384 KB.

`seat` is 16 to 64 characters the computer draws for itself; whoever holds it
speaks for that side. `n` counts one speaker's messages from 0. Asking the same
again changes nothing, so a lost answer is asked for again.

Refused: `{"no": …}` with

| status | `no` | |
|---|---|---|
| 400 | `unreadable` | not a request of this version |
| 403 | `not_served` | no good pass, or this server opens rooms for its own homes alone |
| 404 | `no_room` | no such room, its ten minutes are over, or not your seat |
| 409 | `taken` | somebody already joined by this code |
| 410 | `left` | the other computer left |
| 429 | `too_many` | this address or home asked too much |
| 503 | `full` | |

Limits of the program we ship: 1024 rooms; four messages a side; 8 rooms at once
and 30 in ten minutes for a home; 30 tries in ten minutes for a network address
(an IPv6 /64 is one). Where any home may open rooms (`rooms_for_all`), those
on no list have 512 of them together. Rooms live in memory, are never logged, and go when both
have left or after ten minutes.

`/relay`, `/ping` and `/generate_204` are iroh's relay protocol, version 3 only.
The relay's token is the computer's `line` pass.

## Why these

**CPace, not SPAKE2.** Both give one guess a talk. SPAKE2 needs two constants
nobody may know the logarithm of, and the Rust crate `spake2` follows an older
Python program instead of RFC 9382 and says it was never audited. CPace has no
such constants, it is what the IETF's crypto group chose, and the draft carries
test vectors. It is still a draft, so this file names revision 21, and a later
change there changes nothing here.

**Written here.** It is 80 lines over curve25519-dalek and SHA-512, which the
agent already carries, and passes the draft's vectors. The crates that offer it
are from 2020, follow an old draft, or have one author and a few months of life
(checked 2026-12-24). It has had no outside review: that is owed before
strangers use it.

**iroh `=1.7.0`** (checked 2026-12-24): the newest release and the newest stable
one. Ten security reports were published this autumn, eight about the relay;
all are fixed by 1.6.0. Version 3 of the relay protocol, needed so that a relay
cannot use a computer's signature at another relay, came with 1.6. The version
is exact because the relay and the line must move together. Version 2.0 is
announced, not released, and will change what an iroh address is. Nothing above
depends on that: it would be `iroh/2`, in a newer address note.
