# fleet-census — run every check in $MANIFEST, compare with the baseline and
# with an earlier run, print one line per check, optionally write JSON.
# Set ahead of this file: MANIFEST, BASELINE_DEFAULT, CHECK_TIMEOUT.
# The protocol a check follows is in census.nix.

usage() {
  cat <<'EOF'
fleet-census [--json FILE] [--compare EARLIER.json] [--baseline FILE | --no-baseline]
             [--only check1,check2] [--list]

  Runs every check the box declares and says whether anything is worse than
  accepted. Exit 0: green. Exit 1: red (something new is wrong, or a check
  failed to run). Exit 2: wrong usage.

  --json FILE       also write the whole result as JSON (for --compare later)
  --compare FILE    accept what was already wrong in that earlier run
  --baseline FILE   the accepted exceptions (default: the box's baseline file)
  --no-baseline     accept nothing from a baseline
  --only a,b        run only these checks
  --list            name every check and what it asks, then stop
EOF
}

json_out=""
compare=""
baseline="$BASELINE_DEFAULT"
only=""
while [ $# -gt 0 ]; do
  case "$1" in
    --json) json_out=${2:?}; shift 2 ;;
    --compare) compare=${2:?}; shift 2 ;;
    --baseline) baseline=${2:?}; shift 2 ;;
    --no-baseline) baseline=""; shift ;;
    --only) only=${2:?}; shift 2 ;;
    --list) jq -r '.[] | "\(.name)\t\(.description)"' "$MANIFEST"; exit 0 ;;
    -h | --help) usage; exit 0 ;;
    *) echo "fleet-census: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

if [ "$(id -u)" != 0 ]; then
  echo "fleet-census: run it as root (sudo fleet-census)" >&2
  exit 2
fi
for f in "$baseline" "$compare"; do
  if [ -n "$f" ] && ! jq -e . "$f" >/dev/null 2>&1; then
    echo "fleet-census: cannot read $f as JSON" >&2
    exit 2
  fi
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mapfile -t names < <(jq -r '.[].name' "$MANIFEST")
selected=()
for n in "${names[@]}"; do
  if [ -n "$only" ] && [[ ",$only," != *",$n,"* ]]; then continue; fi
  selected+=("$n")
done
if [ ${#selected[@]} -eq 0 ]; then
  echo "fleet-census: no check selected" >&2
  exit 2
fi

started=$(date -u +%Y-%m-%dT%H:%M:%SZ)
for n in "${selected[@]}"; do
  cmd=$(jq -r --arg n "$n" '.[] | select(.name == $n) | .command' "$MANIFEST")
  (
    set +e
    timeout "$CHECK_TIMEOUT" "$cmd" >"$work/$n.out" 2>"$work/$n.err" </dev/null
    echo $? >"$work/$n.rc"
  ) &
done
wait

red=0
for n in "${selected[@]}"; do
  rc=$(cat "$work/$n.rc")
  desc=$(jq -r --arg n "$n" '.[] | select(.name == $n) | .description' "$MANIFEST")
  grep -v '^[[:space:]]*$' "$work/$n.out" | sort -u >"$work/$n.lines" || true

  accepted_patterns=()
  if [ -n "$baseline" ]; then
    mapfile -t accepted_patterns < <(jq -r --arg n "$n" '.checks[$n].accepted[]?.item // empty' "$baseline")
  fi
  earlier=()
  if [ -n "$compare" ]; then
    mapfile -t earlier < <(jq -r --arg n "$n" '.checks[$n].items[]?.item // empty' "$compare")
  fi

  declare -A used=()
  : >"$work/$n.items"
  while IFS= read -r line; do
    item=${line%%$'\t'*}
    detail=""
    [ "$item" != "$line" ] && detail=${line#*$'\t'}
    why=new
    for p in "${accepted_patterns[@]}"; do
      # shellcheck disable=SC2053 # the baseline's items are globs on purpose
      if [[ $item == $p ]]; then
        why=baseline
        used[$p]=1
        break
      fi
    done
    if [ "$why" = new ]; then
      for e in "${earlier[@]}"; do
        if [ "$item" = "$e" ]; then why=earlier; break; fi
      done
    fi
    jq -cn --arg item "$item" --arg detail "$detail" --arg why "$why" \
      '{item: $item, detail: $detail, accepted: (if $why == "new" then null else $why end)}' >>"$work/$n.items"
  done <"$work/$n.lines"

  stale=()
  for p in "${accepted_patterns[@]}"; do
    [ -n "${used[$p]:-}" ] || stale+=("$p")
  done
  unset used

  nlines=$(wc -l <"$work/$n.lines")
  nnew=$(jq -s '[.[] | select(.accepted == null)] | length' "$work/$n.items")
  err=""
  if [ "$rc" = 124 ]; then
    status=error
    err="timed out after ${CHECK_TIMEOUT}s"
  elif [ "$rc" != 0 ] && [ "$rc" != 1 ]; then
    status=error
    err="exited $rc: $(head -c 400 "$work/$n.err" | tr '\n' ' ')"
  elif [ "$rc" = 1 ] && [ "$nlines" = 0 ]; then
    status=error
    err="failed without naming what: $(head -c 400 "$work/$n.err" | tr '\n' ' ')"
  elif [ "$nlines" = 0 ]; then
    status=ok
  elif [ "$nnew" = 0 ]; then
    status=accepted
  else
    status=red
  fi
  case "$status" in error | red) red=1 ;; esac

  jq -n --arg name "$n" --arg description "$desc" --arg status "$status" --arg error "$err" \
    --slurpfile items "$work/$n.items" \
    --args '{($name): {description: $description, status: $status, error: (if $error == "" then null else $error end),
             items: $items, staleBaseline: $ARGS.positional}}' "${stale[@]}" >"$work/$n.json"

  case "$status" in
    ok) printf '  ok     %s\n' "$n" ;;
    accepted)
      printf '  ok~    %s  (accepted: %s)\n' "$n" \
        "$(jq -r '[.[] | .item + " [" + .accepted + "]"] | join(", ")' --slurp "$work/$n.items")"
      ;;
    red)
      printf '  RED    %s  %s\n' "$n" "$desc"
      jq -r --slurp '.[] | select(.accepted == null) | "           new: \(.item)\(if .detail != "" then "  (" + .detail + ")" else "" end)"' "$work/$n.items"
      jq -r --slurp '.[] | select(.accepted != null) | "           accepted [\(.accepted)]: \(.item)"' "$work/$n.items"
      ;;
    error)
      printf '  ERROR  %s  %s\n' "$n" "$err"
      ;;
  esac
  for p in "${stale[@]}"; do
    printf '           baseline entry no longer needed: %s\n' "$p"
  done
done

verdict=green
[ "$red" = 1 ] && verdict=red
summary="census: ${verdict^^} — ${#selected[@]} checks"
echo "$summary"

if [ -n "$json_out" ]; then
  jq -s --arg started "$started" --arg verdict "$verdict" --arg host "$(cat /proc/sys/kernel/hostname)" \
    --arg baseline "$baseline" --arg compare "$compare" \
    '{census: 1, host: $host, started: $started, verdict: $verdict,
      baseline: (if $baseline == "" then null else $baseline end),
      compare: (if $compare == "" then null else $compare end),
      checks: add}' "$work"/*.json >"$json_out"
fi

[ "$red" = 0 ]
