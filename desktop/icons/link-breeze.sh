#!/bin/sh
# KDE shortens missing icon names, so "folder-add" would find our "folder". Links to Breeze keep those icons: link-breeze.sh <folder>
set -eu
mkdir -p "$1"
for b in /usr/share/icons/breeze-dark /usr/local/share/icons/breeze-dark /run/current-system/sw/share/icons/breeze-dark; do
    [ -d "$b" ] || continue
    while read -r n; do
        for i in "$b"/*/48/"$n.svg" "$b"/*/32/"$n.svg" "$b"/*/64/"$n.svg" "$b"/*/22/"$n.svg" "$b"/*/16/"$n.svg" "$b"/*/symbolic/"$n.svg"; do
            if [ -e "$i" ]; then ln -s "$i" "$1/$n.svg"; break; fi
        done
    done < "$(dirname "$0")/breeze-names"
    break
done
