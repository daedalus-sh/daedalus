# A registry in $WEB: `<host>/<path>` is what an address answers, and one that
# is not there is a 404. Every one wants the leave that $WEB/token gives.
url=${!#}
case " $* " in
*" -D - "*)
  printf 'HTTP/2 401\r\nwww-authenticate: Bearer realm="https://leave.example/token",service="r",scope="repository:x:pull"\r\n'
  exit 0
  ;;
esac
echo "$url" >>"$WEB/asked"
case $url in
'https://leave.example/token?service=r&scope=repository:x:pull') echo '{"token":"open"}' ;;
*)
  for a; do case $a in @*) grep -qx 'Authorization: Bearer open' "${a#@}" || exit 22 ;; esac; done
  cat "$WEB/${url#https://}" 2>/dev/null || exit 22
  ;;
esac
