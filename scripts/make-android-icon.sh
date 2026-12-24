#!/bin/zsh
# Builds the Android app's adaptive icon layers from the app icon's artwork (images/deskmelt.icon/Assets/deskmelt.png):
#   res/drawable-nodpi/ic_launcher_foreground.png  - the artwork, trimmed and scaled into the adaptive icon's safe zone
#                                                    (108 dp canvas, the 66 dp centre is never cropped) on a transparent canvas
#   res/drawable-nodpi/ic_launcher_monochrome.png  - the same shape for the themed icon (Android 13+): only the alpha counts,
#                                                    so the dark screen areas stay opaque and the light frames fade out
# The background is a colour (res/values/ic_launcher_background.xml, white like the Apple icon's fill).
# Needs: brew install imagemagick. Run again after the artwork changes.
# Usage: scripts/make-android-icon.sh
set -euo pipefail

root=${0:A:h:h}
source=$root/images/deskmelt.icon/Assets/deskmelt.png
res=$root/Apps/DeskMeltAndroid/app/src/main/res/drawable-nodpi
canvas=432   # 108 dp at xxxhdpi
artwork=236  # the artwork longer side: 55 % of the canvas, so a circular mask (72 dp visible, 66 dp safe) cuts only the empty corners
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$res"

box=$(magick "$source" -alpha extract -threshold 8% -format '%@' info:)
magick "$source" -crop "$box" +repage -filter Lanczos -resize ${artwork}x${artwork} \
    -background none -gravity center -extent ${canvas}x${canvas} -depth 8 PNG32:"$res/ic_launcher_foreground.png"

# Monochrome: white, alpha = the artwork's alpha, lighter areas more transparent.
magick "$res/ic_launcher_foreground.png" \
    \( +clone -alpha off -colorspace Gray -negate -level 0%,100% -evaluate multiply 0.45 -evaluate add 55% \) \
    \( -clone 0 -alpha extract \) -delete 0 \
    -compose Multiply -composite "$work/alpha.png"
magick -size ${canvas}x${canvas} xc:white "$work/alpha.png" -alpha off -compose CopyOpacity -composite -depth 8 PNG32:"$res/ic_launcher_monochrome.png"
