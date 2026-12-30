#!/bin/bash
# Run with bash marketing/render.sh [optional 20-second soundtrack]
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rsvg-convert -w 500 docs/logo.svg > "$work/mark.png"
g++ -O3 marketing/spot.cpp $(pkg-config --cflags --libs cairo) -o "$work/spot"
audio=()
if [[ $# -gt 0 ]]; then
  audio=(-i "$1" -c:a aac -b:a 256k -af 'afade=t=out:st=19.6:d=0.4')
fi
"$work/spot" "$work/mark.png" | ffmpeg -y -f rawvideo -pix_fmt bgr0 -s 1920x1080 -r 30 -i - "${audio[@]}" -t 20 -pix_fmt yuv420p -c:v libx264 -preset veryfast -crf 16 -movflags +faststart marketing/Hush.mp4
