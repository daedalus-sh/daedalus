# site/ — what box is, as data

The one directory in this configuration that
[daedalus](https://github.com/daedalus-sh/daedalus) writes. Nothing else
in the repository is touched by it — and everything generated in here is
written BY it, from the UI. A hand edit to a generated file lasts until the
next write and no longer.

| File | What it holds |
|---|---|
| `site.json` | The box's identity: domain, addresses, mail, the Cloudflare ids. |
| `apps.json` | The app registry — one entry per self-hosted app, exported from daedalus's database by an Apply. |
| `daedalus.json` | Provenance: which engine wrote this directory, when, and on whose say-so. |
| `README.md` | This file. |
| `vault/` | The box's own secrets, sops-encrypted: `cloudflare-api-token.sops` and `github-app.sops`. |
| `.sops.yaml` | Who can decrypt `vault/`. Hand-written, once; daedalus reads it to encrypt and never writes it. |

Every file here is written by an **Apply**, which then rebuilds: `apps.json`,
`site.json` when the document changed, a `vault/` entry when a secret was
replaced, and this README and `daedalus.json` every time.

**Do not hand-edit `apps.json`.** It is generated from daedalus's `apps`
table, and only an Apply ever writes it — which is what keeps it from holding
drift that was never applied. Until the Apply lands, daedalus reports the app
as drifted. Edit it in the UI instead.

`site.json` is edited in daedalus's Settings. Editing it by hand is allowed —
it is a plain JSON file and git is the audit trail — but daedalus will show
it as differing from what it would write, which is the honest reading until
the two agree again.

`daedalus.json` records which engine wrote this directory and when. **Nix
does not read it**: it is here so that a `git log` of this repository can say
which version of daedalus produced a commit. Anything it could not read is
`null` rather than guessed — a stamp that sometimes invents a revision is
worth less than no stamp at all.

Nothing readable is secret. `site.json`, `apps.json` and `daedalus.json`
are plain JSON; everything in `vault/` is sops ciphertext, safe to commit, and
readable only by the two recipients in `.sops.yaml` — the box and
alice's age key. daedalus is neither: it writes those files
without ever being able to read one back — the container carries an
encrypt-only `sops` and no age key — so replacing a credential means pasting
the new value, never editing the old one.
