# rules-sync — copy the built rule files into the fixed folder traefik
# watches, so a route change reaches traefik live instead of restarting it.
#
# Each file is written under a temporary name and renamed into place, so
# traefik never reads half a file. Files no longer built are removed. The
# folder itself is never replaced: traefik's watch follows the folder, and a
# new folder would be one it does not see. Only top-level *.yml files are
# managed; a temporary name ends in .tmp, which the file provider skips
# (it reads .yml, .yaml and .toml only).
# Set ahead: SRC (the built rules, a store path), DEST (the live folder).

mkdir -p "$DEST"
chmod 0755 "$DEST"

# Never withdraw anything if the built rules directory is unavailable.
test -d "$SRC"
# Never follow a stale link or leave an unmanaged route format active.
shopt -s nullglob dotglob
for f in "$DEST"/*.yaml "$DEST"/*.toml; do
  echo "unexpected route file: $f" >&2
  exit 1
done
for f in "$DEST"/*.yml "$DEST"/.*.yml.tmp; do
  [[ -f "$f" && ! -L "$f" ]] || exit 1
done
cleanup_rules() {
  for tmp in "$DEST"/.*.yml.tmp; do rm -f -- "$tmp"; done
}
trap cleanup_rules EXIT
# Remove stale routes even when a later copy fails or DNS is still cached.
for f in "$DEST"/*.yml; do
  [ -e "$f" ] || continue
  name=$(basename "$f")
  if [ ! -e "$SRC/$name" ]; then
    rm -f "$DEST/$name"
    echo "removed $name"
  fi
done

# Finish staging before publishing the first change. Renames are atomic
# per file. A failed rename fails the unit and the next run reconciles.
staged=()
for f in "$SRC"/*.yml; do
  [ -e "$f" ] || continue
  name=$(basename "$f")
  if ! cmp -s "$f" "$DEST/$name"; then
    install -m 0644 "$f" "$DEST/.$name.tmp"
    staged+=("$name")
  fi
done

for name in "${staged[@]}"; do
  mv -f "$DEST/.$name.tmp" "$DEST/$name"
  echo "updated $name"
done

# A successful rename alone does not prove the live directory converged.
for f in "$SRC"/*.yml; do
  cmp -s "$f" "$DEST/${f##*/}" || exit 1
done
for f in "$DEST"/*.yml; do
  [[ -f "$SRC/${f##*/}" ]] || exit 1
done
