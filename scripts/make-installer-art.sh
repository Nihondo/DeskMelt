#!/bin/zsh
# Builds the picture on the first and last page of the Windows installers (packaging/windows/deskmelt.nsi):
# packaging/windows/welcome-{ja,en}-{100,150,200}.bmp, the app icon's artwork on the brand gradient. The page's font sets
# the shape of the picture's place, so Japanese has a wider one; one picture for each display scale keeps it sharp.
# Needs: brew install imagemagick. Run again after the artwork changes.
# Usage: scripts/make-installer-art.sh
set -euo pipefail

root=${0:A:h:h}
source=$root/images/deskmelt.icon/Assets/deskmelt.png
# Trim on the alpha channel only: faint glow pixels at the artwork's edge would defeat a plain -trim.
box=$(magick "$source" -alpha extract -threshold 8% -format '%@' info:)

for place in ja:191:290 en:164:314; do
    parts=(${(s.:.)place})
    for scale in 100 150 200; do
        width=$((parts[2] * scale / 100))
        height=$((parts[3] * scale / 100))
        output=$root/packaging/windows/welcome-$parts[1]-$scale.bmp
        magick -size ${width}x${height} 'gradient:#7799dd-#5674b9' \
            \( "$source" -crop "$box" +repage -filter Lanczos -resize $((width * 8 / 10))x \
               \( +clone -background '#1a2a55' -shadow 45x$((scale * 6 / 100))+0+$((scale * 4 / 100)) \) \
               +swap -background none -layers merge +repage \) \
            -gravity center -composite -alpha off -type TrueColor "BMP3:$output"
    done
done
echo "Wrote $root/packaging/windows/welcome-*.bmp"
