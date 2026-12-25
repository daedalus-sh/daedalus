# shellcheck shell=bash
# Does a part of an app answer? Run in the part's own network, on NixOS
# (nix/platform/parts/) and by the agent (agent/src/node/containers/): $1 is
# its address there, $2 the port, $3 the path or nothing. A port answers when
# it takes the call; a path when a GET of it says 2xx or 3xx.
exec 3<>"/dev/tcp/$1/$2" || exit 1
[ -n "${3-}" ] || exit 0
printf 'GET %s HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n' "$3" >&3
read -r _ status _ <&3
case ${status-} in
2?? | 3??) exit 0 ;;
esac
exit 1
