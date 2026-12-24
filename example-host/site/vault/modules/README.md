# The secrets this host hands the engine

Every file here is a **placeholder** in the template — the engine's CI
evaluates the template, and sops-nix only takes a path at evaluation. Before
the first switch, replace each with real ciphertext:

1. `.sops.yaml` names who opens them: the machine's own key
   (`/var/lib/sops-nix/key.txt`) and the recovery key. `daedalus-init` makes
   both, and the `pocket-id`, `registry` and `traefik` files below.
2. Create each other file with `sops` in the format its reader expects:

   | File | Format | Contents |
   |---|---|---|
   | `git/github-key.sops` | binary | the private SSH key the box pushes with |
   | `mail/smtp-app-password.sops` | binary | the relay account's password, nothing else |
   | `daedalus/service-keys.sops` | dotenv | `<NAME>=<key>` (read by the controller readers) per service; may be empty |
   | `traefik/env.sops` | dotenv | `POCKET_OIDC_COOKIE_SECRET=<32 random characters>` |
   | `pocket-id/env.sops` | dotenv | `ENCRYPTION_KEY=<random>` (fixed once set), `STATIC_API_KEY=<random>` |
   | `registry/env.sops` | dotenv | `REGISTRY_PROM_PASSWORD=…` |
   | `monitoring/env.sops` | dotenv | `GF_SECURITY_ADMIN_USER=…`, `GF_SECURITY_ADMIN_PASSWORD=…` |
   | `healthchecks/env.sops` | dotenv | `SECRET_KEY=<random>` |
   | `cloudflared/credentials.json.sops` | binary | the tunnel's credentials JSON, shown once at creation |

   A dotenv: `sops -e --input-type dotenv --output-type dotenv plain.env > <file>.sops`;
   binary: `sops -e --input-type binary --output-type binary plain > <file>.sops`.
   Never commit the plaintext.

The site's own vault (`site/vault/cloudflare-api-token.sops`, the Cloudflare
API token) is created the same way and rotated from the control plane's
Settings › Accounts afterwards.
