# shellcheck shell=bash
# ExecStartPost of podman-pg: hold the unit — and every tenant ordered after
# it — until postgres accepts connections. The unit is started as soon as the
# container runs; postgres answers about a second later, and tenants that
# dial fatally at startup crash inside that window. No parameters.

for _ in $(seq 1 60); do
  # -U postgres: podman exec defaults to the container's root user, so a bare
  # pg_isready probes as role "root" and logs a FATAL "role \"root\" does not
  # exist" each poll until pg is up. The superuser role exists from first
  # boot, so probe as it.
  if podman exec pg pg_isready -q -U postgres; then
    exit 0
  fi
  # Gone: it died while starting. Waiting on would only hold the unit; failing
  # lets systemd restart it now.
  if ! podman container exists pg; then
    echo "pg exited before it was ready" >&2
    exit 1
  fi
  sleep 1
done
echo "pg did not become ready within 60s" >&2
exit 1
