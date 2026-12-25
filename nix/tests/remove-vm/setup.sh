# In the new Debian, once: a person, a folder of theirs, a network, and a root
# shell for the test on the line the test driver listens on.
set -eu
echo desk > /etc/hostname
echo '127.0.0.1 localhost desk' > /etc/hosts
echo '/dev/vda / ext4 defaults 0 1' > /etc/fstab
: > /etc/machine-id
echo "nameserver 10.0.2.3" > /etc/resolv.conf

mkdir -p /etc/sysusers.d /etc/systemd/network /etc/systemd/system

# The person who installs it.
echo 'u ana 1000 "Ana" /home/ana /bin/bash' > /etc/sysusers.d/ana.conf
systemd-sysusers
mkdir -p /home/ana/Films /nix/store
echo 'a film' > /home/ana/Films/one
chown -R 1000:1000 /home/ana
# Ana lets the apps change what is in it.
chmod -R o+rwX /home/ana/Films

cat > /etc/systemd/network/wired.network <<'END'
[Match]
Name=eth0
[Network]
DHCP=ipv4
END
systemctl enable systemd-networkd.service

mkdir -p /etc/containers/registries.conf.d
cat > /etc/containers/registries.conf.d/test.conf <<'END'
[[registry]]
prefix = "example.org"
location = "localhost:5000"
insecure = true
END

cat > /etc/systemd/system/test-door.service <<'END'
[Unit]
Description=The test's root shell
Requires=dev-hvc0.device
After=dev-hvc0.device
[Service]
ExecStart=/usr/local/sbin/test-door
KillSignal=SIGHUP
[Install]
WantedBy=multi-user.target
END
cat > /usr/local/sbin/test-door <<'END'
#!/bin/bash
export USER=root HOME=/root PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
cd /tmp
exec < /dev/hvc0 > /dev/hvc0
while ! exec 2> /dev/ttyS0; do sleep 0.1; done
echo "connecting to host..." >&2
stty -F /dev/hvc0 raw -echo
# What the test driver waits for.
echo "Spawning backdoor root shell..."
PS1= exec /bin/bash --norc /dev/hvc0
END
chmod 755 /usr/local/sbin/test-door
systemctl enable test-door.service
# Nothing of the system's own changes the disk while it is looked at.
systemctl mask serial-getty@hvc0.service apt-daily.timer apt-daily-upgrade.timer dpkg-db-backup.timer \
  man-db.timer fstrim.timer e2scrub_all.timer systemd-tmpfiles-clean.timer logrotate.timer
systemctl set-default multi-user.target
update-initramfs -c -k all
