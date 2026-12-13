# shellcheck shell=bash
# ExecStartPost of podman-pocket-id: hold the unit — and everything ordered
# after it — until the IdP's own healthcheck passes, so first-attempt
# discovery cannot race a cold boot. No parameters.
#
# 120 s: generous because a mass restart (a change to every container unit)
# starts the whole fleet at once and the IdP competes for CPU with ~90
# containers. Don't raise it for schema migrations: a migrating version jump
# (v2.14.0 → v2.16.0) answered in two seconds.

for _ in $(seq 1 120); do
  if podman exec pocket-id /app/pocket-id healthcheck; then
    exit 0
  fi
  # Gone: it died while starting (after a kill, the previous instance's claim
  # in the database makes the next refuse for a while). Waiting on would only
  # hold the unit; failing lets systemd try again in 15 s.
  if ! podman container exists pocket-id; then
    echo "pocket-id exited before it was ready" >&2
    exit 1
  fi
  sleep 1
done
echo "pocket-id did not become ready within 120s" >&2
exit 1
