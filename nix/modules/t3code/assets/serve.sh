# Runs `t3 serve` for the t3code unit (t3code.nix; its header has the why).
#
# `t3 serve` mints a pairing token on every start and prints it to stdout:
# as text, as a URL, as an app link and as a QR code. In a unit that output
# is the journal, and from there Loki, where a token that pairs a device as
# the operator has no business being. Those lines are dropped here; a token
# is made on demand with `t3 pair`, in a terminal, by whoever is pairing.
#
# The environment (T3CODE_HOME, T3CODE_HOST, T3CODE_PORT, …) is the unit's.
# Its browser (t3code.nix `chromeShell`), under each version this T3 names.
chromes="$T3CODE_HOME/tools/chrome-headless-shell/linux64"
while read -r version; do
  ln -sfnT "$CHROME" "$chromes/$version"
done <"$CHROME_WANTED"

exec t3 serve > >(
  grep --line-buffered -Ev \
    -e '^(Token|Pairing URL|App link): ' \
    -e '█|▀|▄'
)
