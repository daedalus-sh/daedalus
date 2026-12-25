#!/bin/bash
# Everything there is on this Linux, a line each, into the folder $1: one file
# for the disk and one for each other kind of thing. Two of these are compared.
set -u
out=$1
mkdir -p "$out"

# The whole disk, and what the files hold where a setting could be.
find / -xdev \( -path /proc -o -path /sys -o -path /dev -o -path /tmp -o -path /var/tmp -o -path /nix \) -prune \
  -o -printf '%y %m %U:%G %p -> %l\n' | sed 's/ -> $//' | sort -k4 >"$out/disk"
find /etc /home /root /opt /usr/local /var/spool -xdev -type f -exec sha256sum {} + | sort -k2 >"$out/written"
find /run -xdev \( -path /run/test -o -path '/run/user/*/systemd' -o -path /run/systemd \
  -o -path /run/udev -o -path /run/log \) -prune -o -printf '%y %m %U:%G %p\n' | sort -k4 >"$out/run"

{
  systemctl list-unit-files --no-legend --no-pager | awk '{print $1, $2}'
  ls /run/systemd/transient 2>/dev/null
  ls /var/lib/systemd/linger 2>/dev/null | sed 's/^/runs with nobody signed in: /'
} | sort >"$out/jobs"
cat /etc/passwd /etc/group /etc/subuid /etc/subgid 2>/dev/null | sort >"$out/accounts"
# Not the kernel's own, what looks, nor what ends by itself a while later.
ps -eo user:32,ppid,args --no-headers |
  awk '$2 != 2 && $3 !~ /^\[/ {$2 = ""; print}' |
  grep -vE 'list\.sh|ps -eo|awk |grep |sort|/bin/bash --norc|systemd-(udevd|hostnamed|timedated|logind)|\(sd-pam\)|agetty|\(udev-worker\)|netavark dhcp-proxy' |
  sort >"$out/programs"
awk '{print $5, $9, $10}' /proc/self/mountinfo | grep -vE '^/(proc|sys|dev|run/(user|credentials))' | sort >"$out/mounts"
nft list ruleset >"$out/firewall" 2>&1
{
  ip -o link show | awk '{print $2}'
  ip -o -4 addr show | awk '{print $2, $4}'
  ip rule show
  ss -Hlntu | awk '{print $1, $5}'
  ls /run/netns 2>/dev/null
} | sort >"$out/network"
