# The facts every update request's header carries (agent/updates
# `policy::Site`), shared by the image, version, Claude Code and engine
# drivers' host halves. $1: the override as site_engine_override printed it.
site_facts() {
  jq -cn --arg o "$1" --arg flake "${FLAKE-}" --arg host "${HOSTNAME-}" \
    --arg lock "${LOCKFILE-}" --arg ws "${WORKSPACES_DIR-}" \
    '{engineOverride: ($o != ""), flake: $flake, hostname: $host, lockfile: $lock, workspaces: $ws}'
}
