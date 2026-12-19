# census-pages — the control plane's main pages load in a real browser,
# signed in as its reader: no page error, no failed request, no 5xx, no
# console error. One `shot daedalus quick` per page; events.json is the
# evidence, the pictures are not read.
#
# Two kinds of event are shot's own and ignored, because shot reaches the
# control plane at its container address over plain http, not at its
# hostname:
#   - Chromium's note that the Cross-Origin-Opener-Policy header is ignored
#     on a plain-http origin;
#   - an embedded Grafana panel refused by Grafana's frame-ancestors, which
#     names the control plane's hostname (the console line and the
#     ERR_BLOCKED_BY_RESPONSE request).
# A URL is printed without its query string: an embed carries a token there.
# Set ahead: PAGES (space-separated paths).

bad=0
for page in $PAGES; do
  label="census$(printf '%s' "$page" | tr -c 'a-z0-9' '-')"
  run=$(shot daedalus quick "$page" "$label" 2>&1 || true)
  dir=$(printf '%s\n' "$run" | sed -n 's/^→ //p' | tail -n1)
  if [ -z "$dir" ] || [ ! -f "$dir/events.json" ]; then
    printf '%s\tshot gave no run: %s\n' "$page" "$(printf '%s' "$run" | tail -n1 | cut -c1-160)"
    bad=1
    continue
  fi
  problems=$(jq -r '
    def bare: (. // "") | sub("\\?.*$"; "");
    [ (if type == "array" then .[] else . end)
      | select(
          (.kind == "console" and .type == "error"
             and ((.text // "") | test("Cross-Origin-Opener-Policy header has been ignored|violates the following Content Security Policy directive: \"frame-ancestors") | not))
          or .kind == "pageerror"
          or (.kind == "requestfailed" and .reason != "net::ERR_BLOCKED_BY_RESPONSE")
          or (.kind == "http" and ((.status // 0) >= 500)))
      | .kind + ": " + (
          if .kind == "console" or .kind == "pageerror" then (.text // "" | .[0:160] | sub("https?://[^ ]*\\?[^ ]*"; "<url>"))
          elif .kind == "http" then "\(.status) \(.url | bare)"
          else "\(.url | bare) \(.reason // "")" end) ]
    | unique | join(" | ")' "$dir/events.json")
  if [ -n "$problems" ]; then
    printf '%s\t%s (run %s)\n' "$page" "$problems" "$(basename "$dir")"
    bad=1
  fi
done
exit "$bad"
