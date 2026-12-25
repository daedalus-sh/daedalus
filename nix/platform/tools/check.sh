# It runs here and says the version the list names.
HOME="$(mktemp -d)"
export HOME
eval "versionArray=($versionArgs)"
said="$("$out/bin/$command" "${versionArray[@]}" 2>&1)" || true
case "$said" in
*"$version"*) ;;
*) echo "$pname was to be $version and says: $said" >&2 && exit 1 ;;
esac
