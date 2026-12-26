# apps-podman — podman as the account the apps run as, which nobody signs in
# to: `apps-podman ps`, `apps-podman logs <app>`. Asks sudo when not root.
# Set ahead: APPS_USER, APPS_HOME, APPS_RUNTIME_DIR, PODMAN.

# podman does not start in a folder its user cannot enter.
cd /
exec /run/wrappers/bin/sudo -u "$APPS_USER" \
  env HOME="$APPS_HOME" XDG_RUNTIME_DIR="$APPS_RUNTIME_DIR" "$PODMAN" "$@"
