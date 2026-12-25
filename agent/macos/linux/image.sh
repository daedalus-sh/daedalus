#!/usr/bin/env bash
# The small Linux that runs apps on a Mac: one ordinary Debian, made whole.
#
#   image.sh AGENT OUT
#
# On an arm64 Debian 13, as root (the workflow uses a container). AGENT is the
# static aarch64 Linux agent. OUT gets `linux-arm64.tar.xz` (kernel, initrd,
# root.img) and `pin.json`, its fingerprint. Every package is as Debian had it
# on SNAPSHOT, so the same agent gives the same image: to take Debian's
# security updates, move the date.
#
# Nothing is kept in it: each start is from a fresh copy (helper.swift), and
# what lasts is on the second disk, mounted where the agent keeps its apps.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 AGENT OUT" >&2; exit 2; }
agent="$(realpath "$1")"
out="$2"
here="$(cd "$(dirname "$0")" && pwd)"

snapshot=20261220T000000Z
export SOURCE_DATE_EPOCH=1797724800
uuid=0d5b3c1e-6f5e-4a53-9d11-1f0c2a7be102

name() { sed -n "s/^ *\"$1\": \"\(.*\)\",\{0,1\}$/\1/p" "$here/../../names/names.json"; }
service="$(name service)"
user="${service%-agent}-apps"

apt-get install -y -q --no-install-recommends mmdebstrap debian-archive-keyring e2fsprogs xz-utils jq >/dev/null

work="$(mktemp -d -p /var/tmp)"
trap 'rm -rf "$work"' EXIT
root="$work/root"
over="$work/over"
put() { mkdir -p "$over/$(dirname "$1")"; cat >"$over/$1"; }

# ── what is ours in it ────────────────────────────────────────────────────
# `noinit_itable`: a new disk is zeros already, and writing them again would
# take gigabytes of the Mac's.
put etc/fstab <<X
LABEL=linux-system / ext4 noatime 0 0
/dev/disk/by-id/virtio-data /var/lib/$user ext4 noatime,discard,noinit_itable,x-systemd.makefs,x-systemd.growfs 0 0
X
put etc/systemd/system/inside.service <<X
[Unit]
Description=Runs apps for the Mac around it
After=network.target systemd-logind.service
[Service]
ExecStart=/usr/local/bin/$service inside
Restart=always
RestartSec=1
[Install]
WantedBy=multi-user.target
X
# The same lease at every start, whose machine ID is new.
put etc/systemd/network/10-all.network <<'X'
[Match]
Type=ether
Kind=!*
[Network]
DHCP=yes
[DHCPv4]
ClientIdentifier=mac
X
put etc/systemd/journald.conf.d/10-memory.conf <<'X'
[Journal]
Storage=volatile
RuntimeMaxUse=16M
X
# A large layer waits on the apps' disk, not on this one.
put etc/containers/containers.conf <<X
[engine]
image_copy_tmp_dir = "/var/lib/$user/home"
X
put etc/initramfs-tools/conf.d/small <<'X'
MODULES=list
COMPRESS=zstd
X
printf '%s\n' virtio_pci virtio_mmio virtio_blk ext4 | put etc/initramfs-tools/modules
echo apps | put etc/hostname
printf '127.0.0.1 localhost apps\n::1 localhost\n' | put etc/hosts

keys=/usr/share/keyrings/debian-archive-keyring.gpg
mirror="http://snapshot.debian.org/archive"
mmdebstrap --mode=root --variant=minbase --architectures=arm64 --format=directory \
  --aptopt='Acquire::Check-Valid-Until "false"' --aptopt='Acquire::Retries "5"' \
  --dpkgopt='path-exclude=/usr/share/doc/*' --dpkgopt='path-include=/usr/share/doc/*/copyright' \
  --dpkgopt='path-exclude=/usr/share/man/*' --dpkgopt='path-exclude=/usr/share/locale/*' \
  --dpkgopt='path-exclude=/usr/share/info/*' \
  --include=linux-image-cloud-arm64,initramfs-tools,systemd-sysv,systemd-resolved,udev,dbus-user-session,libpam-systemd,e2fsprogs,nftables,ca-certificates,podman,crun,catatonit,uidmap,passt,slirp4netns,netavark,aardvark-dns \
  --essential-hook="cp -r --no-preserve=ownership '$over/.' \"\$1/\"" \
  --customize-hook="install -m 755 '$agent' \"\$1/usr/local/bin/$service\"" \
  `# The same numbers in every image: the apps' disk is written in them.` \
  --customize-hook="chroot \"\$1\" groupadd --system --gid 900 $user" \
  --customize-hook="chroot \"\$1\" useradd --system --uid 900 --gid 900 --home-dir /var/lib/$user/home --no-create-home --shell /usr/sbin/nologin $user" \
  --customize-hook="chroot \"\$1\" usermod --add-subuids 100000-165535 --add-subgids 100000-165535 $user" \
  --customize-hook="install -D -m 644 /dev/null \"\$1/var/lib/systemd/linger/$user\"" \
  --customize-hook='chroot "$1" systemctl enable inside.service systemd-networkd.service systemd-resolved.service' \
  --customize-hook='chroot "$1" systemctl mask getty.target console-getty.service serial-getty@.service apt-daily.timer apt-daily-upgrade.timer dpkg-db-backup.timer e2scrub_all.timer fstrim.timer systemd-networkd-wait-online.service' \
  --customize-hook='rm -rf "$1"/var/cache/apt/* "$1"/var/lib/apt/lists/* "$1"/var/log/* "$1"/etc/apt/sources.list*' \
  --customize-hook='ln -sf ../run/systemd/resolve/stub-resolv.conf "$1/etc/resolv.conf"; : >"$1/etc/machine-id"' \
  trixie "$root" \
  "deb [signed-by=$keys] $mirror/debian/$snapshot trixie main" \
  "deb [signed-by=$keys] $mirror/debian-security/$snapshot trixie-security main"

# ── the three files ───────────────────────────────────────────────────────
mkdir "$work/image"
# Apple's library starts a kernel that is not packed.
kernel="$(realpath "$root/vmlinuz")"
if gzip -t "$kernel" 2>/dev/null; then gzip -dc "$kernel"; else cat "$kernel"; fi >"$work/image/kernel"
cp "$(realpath "$root/initrd.img")" "$work/image/initrd"
rm -rf "$root"/boot/* "$root"/vmlinuz* "$root"/initrd.img*
find "$root" -newermt "@$SOURCE_DATE_EPOCH" -print0 | xargs -0r touch -hd "@$SOURCE_DATE_EPOCH"

size=$(($(du -s --apparent-size --block-size=1M "$root" | cut -f1) * 115 / 100 + 200))
mke2fs -q -t ext4 -O ^has_journal -L linux-system -U "$uuid" -m 0 \
  -E "hash_seed=$uuid,root_owner=0:0" -d "$root" "$work/image/root.img" "${size}M"

mkdir -p "$out"
tar -C "$work/image" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
  -c initrd kernel root.img | xz -T0 -6 >"$out/linux-arm64.tar.xz"
sha="$(sha256sum "$out/linux-arm64.tar.xz" | cut -d' ' -f1)"
jq -n --arg sha256 "$sha" --argjson size "$(stat -c %s "$out/linux-arm64.tar.xz")" \
  --argjson unpacked "$(du -s --apparent-size --block-size=1 "$work/image" | cut -f1)" \
  --argjson protocol "$("$agent" inside --protocol)" \
  '{url: null, $sha256, $size, $unpacked, $protocol}' >"$out/pin.json"
cat "$out/pin.json"
