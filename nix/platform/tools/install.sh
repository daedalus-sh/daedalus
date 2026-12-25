# The maker's build, whole, beside a small starter that sets what the tool's
# file says (../lib/tool-lib.nix).
home="$out/libexec/$pname"
mkdir -p "$home" "$out/bin"
case "$packed" in
zst) unzstd -q "$src" -o "$home/$program" ;;
tar.gz) tar -xzf "$src" -C "$home" --no-same-owner ;;
zip) unzip -q "$src" -d "$home" ;;
*) echo "$pname: cannot unpack $packed" >&2 && exit 1 ;;
esac
chmod 0755 "$home/$program"
eval "wrapArray=($wrapArgs)"
makeWrapper "$home/$program" "$out/bin/$command" "${wrapArray[@]}"
