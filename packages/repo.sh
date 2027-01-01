#!/bin/sh
# Signs Fable's packages and puts them where every Fable OS computer looks for updates.
#   packages/repo.sh KEY [FOLDER]     KEY is your own signing key: its fingerprint or e-mail address
# FOLDER holds the packages, usually this one. gpg asks for the key's passphrase; this script never sees it.
# It needs gpg, repo-add (pacman) and gh (signed in). Without KEY it only says how to make one.
set -eu
cd "$(dirname "$0")"
if [ $# = 0 ]; then
    sed -n '2,5s/^# *//p' "$0"
    echo "Make a key once, and keep a copy of it and its passphrase in a safe place: gpg --full-generate-key"
    exit 2
fi
print=$(gpg --batch --with-colons --list-secret-keys "$1" | awk -F: '$1 == "fpr" { print $10; exit }')
[ -n "$print" ] || { echo "No secret key for $1" >&2; exit 1; }
from=${2:-.}
# The public half goes into fable-release, so that every Fable OS knows whose packages to trust.
if [ "$(gpg --batch --with-colons --show-keys fable.asc 2> /dev/null | awk -F: '$1 == "fpr" { print $10; exit }')" != "$print" ]; then
    gpg --armor --export "$print" > fable.asc
    echo "Saved your public key as packages/fable.asc. Build the packages again, so that they hold it, then run this once more. Commit the file."
    exit 0
fi
version=$(sed -n 's/^pkgver=//p' PKGBUILD)
out=$(mktemp -d)
trap 'rm -r "$out"' EXIT
# Only this version, and Brave. A file name on GitHub cannot hold ":", so Brave's epoch gets a dot; pacman reads the name from the list.
for f in "$from"/*-"$version"-*.pkg.tar.zst "$from"/brave-bin-*.pkg.tar.zst; do
    [ -e "$f" ] || continue
    case $f in *-debug-*) continue ;; esac
    to=$out/$(basename "$f" | tr : .)
    # makepkg adds a list of every program on the builder's computer, which pacman does not read.
    bsdtar -cf - --exclude .BUILDINFO "@$f" | zstd -q -T0 -9 > "$to"
    if bsdtar -xOf "$to" | grep -qaF "$HOME"; then echo "$f names your home folder. Nothing was uploaded." >&2; exit 1; fi
done
cd "$out"
# This folder is no git folder, so gh has to be told.
export GH_REPO=Tvnay/fable-os
for f in *.pkg.tar.zst; do gpg --local-user "$print" --detach-sign --no-armor "$f"; done
repo-add --sign --key "$print" fable-os.db.tar.gz ./*.pkg.tar.zst
# GitHub does not keep links.
for n in db files; do for e in "" .sig; do rm -f "fable-os.$n$e"; cp "fable-os.$n.tar.gz$e" "fable-os.$n$e"; done; done
ls -lh
gh release view repo > /dev/null 2>&1 || gh release create repo --latest=false --title "Packages" --notes "The package repository of Fable OS. Fable Store uses it; there is nothing to download by hand."
# Packages first, the list last: whoever updates meanwhile still finds everything the list names.
gh release upload repo --clobber ./*.pkg.tar.zst ./*.pkg.tar.zst.sig
gh release upload repo --clobber ./fable-os.db ./fable-os.db.sig ./fable-os.files ./fable-os.files.sig
