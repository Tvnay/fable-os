#!/bin/sh
# Builds the Fable OS image, without root: a system in a folder, packed, with a boot menu around it.
#   image/build.sh PACKAGES OUT.iso
# PACKAGES is a folder with Fable's packages and brave-bin (*.pkg.tar.zst). It needs pacman, util-linux 2.38, user namespaces
# with ranges in /etc/subuid, about 20 GB in FABLE_IMAGE_DIR (~/.cache/fable-image) and downloads about 2 GB the first time.
set -eu
umask 022
here=$(cd "$(dirname "$0")" && pwd)
work=${FABLE_IMAGE_DIR:-$HOME/.cache/fable-image}

if [ "${1-}" != inside ]; then
    [ $# = 2 ] || { sed -n '2,4s/^# *//p' "$0"; exit 2; }
    packages=$(cd "$1" && pwd) out=$(realpath "$2")
    mkdir -p "$work"
    exec env FABLE_IMAGE_DIR="$work" unshare --map-auto --map-root-user --mount --pid --uts --ipc --fork --kill-child "$0" inside "$packages" "$out"
fi
packages=$2 out=$3 root=$work/root tools=$work/tools iso=$work/iso
say() { printf '\n== %s\n' "$*"; }

say "Package list"
mkdir -p "$work/pkg" "$work/repo"
if [ ! -d "$work/gpg" ]; then
    pacman-key --gpgdir "$work/gpg" --init
    pacman-key --gpgdir "$work/gpg" --populate archlinux
fi
# The newest of each package; the name may not hold ":", see packages/repo.sh.
rm -f "$work"/repo/*
for f in "$packages"/*.pkg.tar.zst; do ln -s "$f" "$work/repo/$(basename "$f" | tr : .)"; done
(cd "$work/repo" && repo-add -q -n fable-os.db.tar.gz ./*.pkg.tar.zst)
cat > "$work/pacman.conf" <<EOF
[options]
Architecture = x86_64
SigLevel = Required DatabaseOptional
LocalFileSigLevel = Optional
ParallelDownloads = 8
DisableSandbox
[fable-os]
SigLevel = Optional TrustAll
Server = file://$work/repo
[core]
Server = https://geo.mirror.pkgbuild.com/\$repo/os/\$arch
[extra]
Server = https://geo.mirror.pkgbuild.com/\$repo/os/\$arch
EOF

# A folder that looks like a computer to the programs in it.
enter() {
    mkdir -p "$1/dev" "$1/proc" "$1/sys" "$1/run" "$1/tmp" "$1/var/lib/pacman"
    chmod 1777 "$1/tmp"
    mount --rbind /dev "$1/dev"
    mount -t proc proc "$1/proc"
    mount --rbind /sys "$1/sys"
    mount -t tmpfs tmpfs "$1/run"
    mount -t tmpfs tmpfs "$1/tmp"
}
leave() { for d in tmp run sys proc dev; do umount -l "$1/$d"; done; }
fill() { r=$1; shift; pacman --config "$work/pacman.conf" --gpgdir "$work/gpg" --cachedir "$work/pkg" --root "$r" --noconfirm --noprogressbar "$@"; }
at() { r=$1; shift; env -i PATH=/usr/bin HOME=/root LC_ALL=C.UTF-8 chroot "$r" "$@"; }

if [ ! -x "$tools/usr/bin/xorriso" ]; then
    say "Tools"
    enter "$tools"
    fill "$tools" -Sy --needed bash grub libisoburn squashfs-tools mtools dosfstools
    leave "$tools"
fi

say "System"
rm -rf --one-file-system "$root" "$iso"
enter "$root"
# mkinitcpio would build a start for this computer, not for the next one.
mkdir -p "$root/etc/pacman.d/hooks" "$root/etc"
ln -s /dev/null "$root/etc/pacman.d/hooks/90-mkinitcpio-install.hook"
echo KEYMAP=us > "$root/etc/vconsole.conf"
fill "$root" --hookdir "$root/etc/pacman.d/hooks" -Sy $(sed 's/#.*//' "$here/packages.txt")
rm "$root/etc/pacman.d/hooks/90-mkinitcpio-install.hook"

say "Settings"
for k in "$root"/usr/lib/modules/*; do
    name=$(cat "$k/pkgbase")
    install -m644 "$k/vmlinuz" "$root/boot/vmlinuz-$name"
    # What mkinitcpio's own hook would have written.
    sed "s|%PKGBASE%|$name|g" "$root/usr/share/mkinitcpio/hook.preset" > "$root/etc/mkinitcpio.d/$name.preset"
done
echo 'en_US.UTF-8 UTF-8' > "$root/etc/locale.gen"
echo LANG=en_US.UTF-8 > "$root/etc/locale.conf"
at "$root" locale-gen
echo fable > "$root/etc/hostname"
ln -sf /usr/share/zoneinfo/UTC "$root/etc/localtime"
ln -sf ../run/systemd/resolve/stub-resolv.conf "$root/etc/resolv.conf"
sed -i 's/^#\(Color\|ParallelDownloads\|VerbosePkgLists\)/\1/' "$root/etc/pacman.conf"
printf 'Server = https://geo.mirror.pkgbuild.com/$repo/os/$arch\nServer = https://fastly.mirror.pkgbuild.com/$repo/os/$arch\nServer = https://mirror.rackspace.com/archlinux/$repo/os/$arch\n' > "$root/etc/pacman.d/mirrorlist"
# Without the key of the repository its packages would be refused, so it is only switched on with it.
if [ -e "$root/usr/share/pacman/keyrings/fable.gpg" ]; then
    sed -i 's|^\[core\]|[fable-os]\nServer = https://github.com/Tvnay/fable-os/releases/download/repo\n\n[core]|' "$root/etc/pacman.conf"
fi
# Printers and other computers in the house by name.
sed -i 's/^hosts:.*/hosts: mymachines mdns_minimal [NOTFOUND=return] resolve [!UNAVAIL=return] files myhostname dns/' "$root/etc/nsswitch.conf"
sed -i 's/^ENABLED=.*/ENABLED=yes/' "$root/etc/ufw/ufw.conf"
sed -i 's|^SHELL=.*|SHELL=/usr/bin/fish|' "$root/etc/default/useradd"
at "$root" plymouth-set-default-theme fable
at "$root" systemctl preset-all
at "$root" systemctl set-default graphical.target
at "$root" systemd-tmpfiles --create fable-login.conf 2> /dev/null || true
mkdir -p "$root/etc/flatpak/remotes.d"
curl -fsSL https://dl.flathub.org/repo/flathub.flatpakrepo -o "$root/etc/flatpak/remotes.d/flathub.flatpakrepo"
at "$root" passwd -l root
at "$root" useradd -m -G wheel -s /usr/bin/fish -c "Fable OS" live
at "$root" passwd -d live
mkdir -p "$root/home/live/.config/fable-os"
echo 0 > "$root/home/live/.config/fable-os/lock-minutes"
at "$root" chown -R live:live /home/live
: > "$root/etc/machine-id"

say "Start of the live system"
cat > "$root/tmp/live.conf" <<EOF
MODULES=()
HOOKS=(base udev plymouth microcode modconf kms archiso archiso_loop_mnt block filesystems keyboard)
COMPRESSION="zstd"
EOF
mkdir -p "$iso/boot/grub/themes" "$iso/fable/x86_64"
version=$(basename "$(dirname "$(grep -lx linux "$root"/usr/lib/modules/*/pkgbase)")")
at "$root" mkinitcpio -c /tmp/live.conf -k "$version" -g /tmp/live.img
mv "$root/tmp/live.img" "$iso/boot/initrd.img"
cp "$root/boot/vmlinuz-linux" "$iso/boot/vmlinuz"
cp -r "$root/usr/share/grub/themes/fable" "$iso/boot/grub/themes/"
leave "$root"
# Nothing of this build stays in the system.
# CachyOS's pacman notes where a package came from, and Arch's warns about each of those notes.
sed -i '/^%INSTALLED_DB%$/,/^$/d' "$root"/var/lib/pacman/local/*/desc
# Arch's package lists stay, so that Fable Store and the launcher know every app before the first update.
find "$root"/var/lib/pacman/sync -type f ! -name core.db ! -name extra.db -delete
rm -rf "$root"/var/cache/pacman/pkg/* "$root"/var/log/pacman.log "$root"/etc/pacman.d/gnupg "$root"/root/.gnupg "$root"/var/lib/systemd/random-seed "$root"/etc/ssh/ssh_host_*
mkdir -p "$root/usr/share/fable-live"
find "$root" | wc -l > "$root/usr/share/fable-live/files"

say "Packing"
label=FABLE_$(date +%Y%m)
# The stick is found by this, not by its name: the part for Macs has the same name and cannot be started from.
uuid=$(date -u +%Y-%m-%d-%H-%M-%S-00)
cat > "$iso/boot/grub/grub.cfg" <<EOF
insmod all_video
insmod gfxterm
insmod png
insmod gfxmenu
loadfont /boot/grub/themes/fable/fable-14.pf2
loadfont /boot/grub/themes/fable/fable-20.pf2
set gfxmode=auto
set gfxpayload=keep
terminal_output gfxterm
set theme=/boot/grub/themes/fable/theme.txt
set timeout=6
set words="archisobasedir=fable archisodevice=UUID=$uuid cow_spacesize=50%"
menuentry 'Start Fable OS' --class fable {
    linux /boot/vmlinuz \$words quiet splash loglevel=3 rd.udev.log_level=3 vt.global_cursor_default=0
    initrd /boot/initrd.img
}
menuentry 'Start Fable OS (simple graphics)' --class fable {
    linux /boot/vmlinuz \$words nomodeset
    initrd /boot/initrd.img
}
EOF
mkdir -p "$tools/work" "$tools/out"
enter "$tools"
mount --bind "$work" "$tools/work"
mount --bind "$(dirname "$out")" "$tools/out"
at "$tools" mksquashfs /work/root /work/iso/fable/x86_64/airootfs.sfs -noappend -comp zstd -Xcompression-level "${FABLE_SQUASH_LEVEL:-15}" -b 1M -no-progress -quiet
at "$tools" grub-mkrescue -o "/out/$(basename "$out")" /work/iso -- -volid "$label" -volume_date uuid "$(echo "$uuid" | tr -d -)"
[ "$(blkid -p -s UUID -o value "$out")" = "$uuid" ] || { echo "The image did not get its number $uuid" >&2; exit 1; }
ls -lh "$out"
