# shot-board-pages — read the vendor pages daedalus asked for (shotter.nix,
# "vendor pages") and publish what each says beside the request.
# Set ahead: BOARDS, DRIVER, OPERATOR_USER, OPERATOR_GROUP, APPS_USER,
# APPS_GROUP.
#
# The browser is the apps' and the boards directory the operator's. Where those
# are two accounts this runs as root, and touches neither's files itself: one
# hands the bytes to the other.

as() {
  local user="$1" group="$2"
  shift 2
  if [ "$EUID" -ne 0 ]; then
    "$@"
    return
  fi
  setpriv --reuid="$user" --regid="$group" --init-groups --inh-caps=-all "$@"
}
as_operator() { as "$OPERATOR_USER" "$OPERATOR_GROUP" "$@"; }
as_apps() { as "$APPS_USER" "$APPS_GROUP" "$@"; }

req="$BOARDS/request.json"
as_operator test -s "$req" || {
  echo "no request"
  exit 0
}
mapfile -t pages < <(as_operator jq -r '.pages[] | select(.url | startswith("https://www.gigabyte.com/")) | "\(.id)=\(.url)"' "$req")
[ "${#pages[@]}" -gt 0 ] || {
  echo "nothing to read"
  exit 0
}
# The run dir from the run's own last line, not `shot dir`: that one sorts run
# names, and a hand-named run sorts after a dated one.
dir="$(shot run "$DRIVER" board-pages -- -- "${pages[@]}" | sed -n 's/^→ //p' | tail -1)"
as_apps test -d "$dir" || {
  echo "no run directory"
  exit 1
}
for f in "$dir"/gigabyte-*.json; do
  [ -e "$f" ] || continue
  name="$(basename "$f")"
  as_apps cat "$f" | as_operator tee "$BOARDS/.$name.tmp" >/dev/null
  as_operator mv -T "$BOARDS/.$name.tmp" "$BOARDS/$name"
  echo "published $name"
done
