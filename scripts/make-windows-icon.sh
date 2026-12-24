#!/bin/zsh
# Builds the Windows server's icon (tray and exe) from the app icon's artwork:
# Apps/DeskMeltRust/crates/deskmelt-server-win/resources/deskmelt.ico, with PNG frames at every size the tray and
# Explorer ask for (16-256 px). The artwork is trimmed to its drawn area and centred in a square with a small margin; the
# background stays transparent (the notification area and the Start menu draw it on their own).
# Needs: brew install imagemagick. Run again after the artwork changes.
# Usage: scripts/make-windows-icon.sh
set -euo pipefail

root=${0:A:h:h}
source=$root/images/deskmelt.icon/Assets/deskmelt.png
output=$root/Apps/DeskMeltRust/crates/deskmelt-server-win/resources/deskmelt.ico
sizes=(16 20 24 32 40 48 64 128 256)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Trim on the alpha channel only: faint glow pixels at the artwork's edge would defeat a plain -trim.
box=$(magick "$source" -alpha extract -threshold 8% -format '%@' info:)
magick "$source" -crop "$box" +repage -background none -gravity center \
    -extent "%[fx:max(w,h)*1.04]x%[fx:max(w,h)*1.04]" +repage "$work/square.png"
for size in $sizes; do
    magick "$work/square.png" -filter Lanczos -resize ${size}x${size} -depth 8 PNG32:"$work/$size.png"
done

python3 -I - "$output" "$work" "${sizes[@]}" <<'PY'
import struct, sys
output, work, *sizes = sys.argv[1:]
frames = [open(f"{work}/{size}.png", "rb").read() for size in sizes]
header = struct.pack("<HHH", 0, 1, len(frames))
offset = len(header) + 16 * len(frames)
entries = b""
for size, data in zip(map(int, sizes), frames):
    entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
with open(output, "wb") as file:
    file.write(header + entries + b"".join(frames))
PY
echo "Wrote $output"
