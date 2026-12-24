#!/usr/bin/env bash
# Draws the landing's finished pictures (public/landing/{wide,tall}-0..4.webp) with the page's own
# tracer, on this machine's graphics chip: a few minutes. What each one covers is written twice, in
# r.html and in public/landing/film.js, and the two must agree.
#   bash website/scripts/film/render.sh ['wide-[13]|tall-2']
set -euo pipefail
cd "$(dirname "$0")"
out=../../public/landing
mkdir -p out
nix run nixpkgs#nodejs_24 -- srv.mjs ../../public &
server=$!
sleep 2
nix run nixpkgs#chromium -- --headless=new --user-data-dir="$(mktemp -d)" --use-angle=gl-egl --enable-gpu --ignore-gpu-blocklist "http://127.0.0.1:8971/?spp=128&only=${1:-}" 2>/dev/null &
browser=$!
wait "$server"
kill "$browser"
# soft, see-through borders, so that the edge of a picture can never be seen
OUT=$out nix shell nixpkgs#imagemagick nixpkgs#libwebp -c bash -c '
for f in out/*.png; do
  s=$(magick identify -format %wx%h "$f"); w=${s%x*}; h=${s#*x}; n=$(basename "$f" .png)
  magick "$f" \( -size "$s" xc:black -fill white -draw "rectangle 5,5 $((w-6)),$((h-6))" -blur 0x2 \) -alpha off -compose CopyOpacity -composite "png:out/$n.soft"
  cwebp -quiet -q 86 -m 6 -sharp_yuv -alpha_q 60 "out/$n.soft" -o "$OUT/$n.webp"
done'
