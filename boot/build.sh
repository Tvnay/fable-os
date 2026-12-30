#!/bin/bash
# Draws the pictures of the boot menu and the loading screen again. Needs rsvg-convert, and grub-mkfont for the letters.
set -e
cd "$(dirname "$0")"
svg() { rsvg-convert -w "$2" -h "$3" -o "$4"; }
box() { echo "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 $1 $2'><rect width='$1' height='$2' rx='$3' fill='$4' fill-opacity='$5'/></svg>"; }
svg - 1920 1080 grub/background.png < src/background.svg
cp grub/background.png plymouth/
svg - 512 512 plymouth/logo.png < src/logo.svg
svg - 128 128 grub/logo.png < src/logo.svg
svg - 512 512 plymouth/glow.png < src/glow.svg
sed 's/#ffd27a/#ffffff/; s/\.42/1/; s/\.13/.45/' src/glow.svg | svg - 32 32 plymouth/spark.png
box 440 8 4 white .16 | svg - 440 8 plymouth/track.png
box 440 8 4 '#ffd98a' 1 | svg - 440 8 plymouth/bar.png
box 640 96 24 white .12 | svg - 640 96 plymouth/entry.png
box 16 16 8 white 1 | svg - 16 16 plymouth/bullet.png
# GRUB stretches the middle parts of nine tiles.
box 32 32 11 white .17 | svg - 32 32 /tmp/fable-select.$$.png
n=0
for y in 0 12 20; do for x in 0 12 20; do
    side=(nw n ne w c e sw s se)
    w=12 h=12; [ $x = 12 ] && w=8; [ $y = 12 ] && h=8
    ffmpeg -v error -y -i /tmp/fable-select.$$.png -vf "crop=$w:$h:$x:$y" "grub/select_${side[n]}.png"
    # Rows that are not selected need the same room around them.
    ffmpeg -v error -y -i "grub/select_${side[n]}.png" -vf colorchannelmixer=aa=0 "grub/item_${side[n]}.png"
    n=$((n + 1))
done; done
rm /tmp/fable-select.$$.png
for size in 14 20; do
    ${GRUB_MKFONT:-grub-mkfont} -s $size -n "Fable" -r 0x20-0x17f,0x2010-0x2026,0x2190-0x2193 -o grub/fable-$size.pf2 /usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf
done
