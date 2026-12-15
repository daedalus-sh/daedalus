#!/usr/bin/env bash
# Run against isolated fixtures in the build sandbox.
set -euo pipefail
export SRC="$PWD/source" DEST="$PWD/live"
mkdir "$SRC" "$DEST"
echo private > "$DEST/a.yml"
echo retired > "$DEST/retired.yml"
echo unchanged > "$DEST/keep.yml"
cp "$DEST/keep.yml" "$SRC/"
echo updated > "$SRC/a.yml"
echo new > "$SRC/b.yml"

# Inject a failure on the second file. Run the sync in its own strict
# shell so the error check on the caller cannot disable errexit.
for step in install mv; do
  echo retired > "$DEST/retired.yml"
  if STEP="$step" bash -euc '
    install() {
      if [[ $STEP == install && ${!#} == */.b.yml.tmp ]]; then return 9; fi
      command install "$@"
    }
    mv() {
      if [[ $STEP == mv && ${!#} == */b.yml ]]; then return 9; fi
      command mv "$@"
    }
    source "$SYNC"
  '; then exit 1; else test "$?" = 9; fi
  test ! -e "$DEST/retired.yml"
  test ! -e "$DEST/b.yml"
  cmp "$SRC/keep.yml" "$DEST/keep.yml"
  if [[ $step == install ]]; then
    grep -qx private "$DEST/a.yml"
  else
    cmp "$SRC/a.yml" "$DEST/a.yml"
  fi
done
bash -eu "$SYNC"
diff -r "$SRC" "$DEST"
bash -eu "$SYNC" > repeat
test ! -s repeat
if SRC="$PWD/missing" bash -eu "$SYNC"; then exit 1; fi
diff -r "$SRC" "$DEST"
