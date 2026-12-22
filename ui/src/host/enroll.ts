// A Mac's log-in, the app's half (agent/src/node/enroll.rs is the machine's; the
// flow is agent/README.md "Logging in (macOS)"):
//
//   GET  /agent/enroll        the page: the machine's name and fingerprint, and
//                             a one-time form token — minted only for a page
//                             the menu bar opened (lib/agent/enroll.ts
//                             `navigationAllowed` says what that means)
//   Confirm (adminFn)         the token, spent by the admin it was minted for →
//                             the node approved and handed to the controller,
//                             a wg-easy client made and confined, a single-use
//                             code → the browser to the machine's loopback
//   POST /api/agent/enroll    the machine's service, outside forward-auth:
//                             the code and its PKCE verifier → the client's
//                             config, the controller's pin and address
//
// Confirm undoes what it did when a step fails: the client deleted, the node
// put back as it was and the controller told. The code is spent by its first
// redeem, right or wrong, and lives five minutes. The client's private key is
// wg-easy's to keep: read at redeem and handed to the machine's service,
// never stored here and never logged.
//
// Everything that reaches the machine is passed in (`EnrollDeps`), so the
// tests drive the whole flow with fakes; server/enroll.ts and
// routes/api.agent.enroll.ts build the real ones.

// ── keys, codes, PKCE ──────────────────────────────────────────────────────

// ── the page's form token ──────────────────────────────────────────────────

// ── what the flow reaches ──────────────────────────────────────────────────

/** A refusal with `retry` left the page's token unspent: the same page may try again. */
export type Outcome<T> = { ok: true; value: T } | { ok: false; reason: string; retry?: true }

// ── Confirm ────────────────────────────────────────────────────────────────

// ── the redeem ─────────────────────────────────────────────────────────────

// ── a machine that leaves ──────────────────────────────────────────────────

// ── the page ───────────────────────────────────────────────────────────────

/** The enroll page, as its GET decides it (routes/agent.enroll.tsx draws it). */
export type EnrollPage =
  /** The URL is not one the menu bar makes: nothing can be sent back. */
  | { kind: 'invalid'; reason: string }
  /** This box cannot make tunnels (no WG_EASY_URL yet). */
  | { kind: 'unavailable'; name: string; declineUrl: string }
  /** The viewer may not let a machine in (core/authz.ts): no token. */
  | { kind: 'forbidden'; reason: string; name: string; declineUrl: string }
  /** Not opened by the menu bar (lib/agent/enroll.ts `navigationAllowed`): no token. */
  | { kind: 'refused'; reason: string; name: string; declineUrl: string }
  | { kind: 'refused'; reason: string; name: string; declineUrl: string }
  | {
      kind: 'ready'
      token: string
      machine: {
        id: string
        name: string
        os: string
        arch: string
        version: string
        fingerprint: string
      }
      /** What the box already decided about this key. */
      standing: 'new' | 'approved' | 'revoked'
      declineUrl: string
    }
