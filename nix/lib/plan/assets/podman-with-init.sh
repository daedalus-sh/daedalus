# shellcheck shell=bash
# podman, for one container: `podman run` gives it a small init process, which
# passes signals on and clears up what died. An image that starts one itself
# must be the first process there, so it gets none.
#
# Parameters: IMAGE, ARGUMENT (the first of the run's own, or nothing), INITS
# (a file: the names of the programs that are one).
if [ "${1-}" = run ]; then
  podman image exists "$IMAGE" || podman pull --quiet "$IMAGE" >/dev/null
  words() { podman image inspect "$IMAGE" --format "{{range .Config.$1}}{{println .}}{{end}}"; }
  first=$(words Entrypoint)
  [ -n "$first" ] || first=${ARGUMENT:-$(words Cmd)}
  first=${first%%$'\n'*}
  if ! grep -qxF -- "${first##*/}" "$INITS"; then
    shift
    set -- run --init "$@"
  fi
fi
exec podman "$@"
