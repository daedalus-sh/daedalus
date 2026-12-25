import os
import re
import subprocess
import time

WORDS = ["disk", "written", "run", "jobs", "accounts", "programs", "mounts", "firewall", "network"]
ROWS = "/var/lib/daedalus-apps/apps/board/rows/rows"

# What stays after "Remove everything", each with its reason. The account of
# the apps can sign in to nothing; this version says that it stays and leaves
# it (os/linux/containers.rs `account_stays`), with the copies Debian's own
# tools make of the lists of accounts.
ACCOUNT = re.compile(r"daedalus-apps:|/etc/(passwd|group|shadow|gshadow|subuid|subgid)-?$")
# What the system itself writes while it runs, whoever is on it.
SYSTEM = re.compile(
    r" /var/(log|cache|tmp)(/|$)| /var/lib/(systemd|private|dbus|dpkg|apt)(/|$)"
    r"| /etc/(resolv\.conf|machine-id|\.pwd\.lock|\.updated|mtab)$| /root/\.bash_history$")


def computer(name, of):
    at = f"{os.getcwd()}/{name}.qcow2"
    subprocess.run([f"{QEMU}/qemu-img", "create", "-q", "-F", "qcow2", "-b", of, "-f", "qcow2", at], check=True)
    m = create_machine(
        f"{QEMU}/qemu-system-x86_64 -enable-kvm -cpu host -m 2048 -smp 2"
        f" -kernel {KERNEL} -initrd {INITRD}"
        " -append 'root=/dev/vda rw console=ttyS0 net.ifnames=0 quiet'"
        f" -drive file={at},if=virtio,format=qcow2,cache=writethrough"
        " -netdev user,id=n -device virtio-net-pci,netdev=n"
        " -virtfs local,path=/nix/store,security_model=none,mount_tag=nix-store,readonly=on"
        " $QEMU_OPTS",
        name=name,
    )
    m.at = at
    return m


def up(m):
    """Started, with the programs of the test."""
    m.start()
    m.succeed("mkdir -p /run/test && { mountpoint -q /nix/store ||"
              " mount -t 9p -o trans=virtio,version=9p2000.L,ro,msize=262144 nix-store /nix/store; }")
    m.succeed(f"systemd-run --unit=test-registry --collect {REGISTRY}")
    m.wait_until_succeeds(f"{CURL} -sf http://127.0.0.1:5000/v2/", timeout=60)
    m.succeed(f"mkdir -p /run/test/home && HOME=/run/test/home TMPDIR=/run/test {PUSH}")
    m.wait_until_succeeds("systemctl is-system-running | grep -E 'running|degraded'", timeout=120)


def look(m, name):
    m.succeed(f"bash {LIST} /tmp/{name}")
    return {w: set(m.succeed(f"cat /tmp/{name}/{w}").splitlines()) for w in WORDS}


def install(m):
    """As install.sh does it, with the program from here."""
    m.succeed(
        'new=""; for d in /opt /usr/local/bin; do [ -d "$d" ] || new="$new $d"; done; '
        "mkdir -p /opt/daedalus-agent/bin /usr/local/bin && "
        f"cp {AGENT} /opt/daedalus-agent/bin/daedalus-agent && chmod 755 /opt/daedalus-agent /opt/daedalus-agent/bin && "
        "ln -sf /opt/daedalus-agent/bin/daedalus-agent /usr/local/bin/daedalus-agent && "
        'SUDO_USER=ana DAEDALUS_AGENT_NEW_FOLDERS="$new" /opt/daedalus-agent/bin/daedalus-agent install 2>&1 | tee /dev/stderr'
    )
    m.wait_until_succeeds("daedalus-agent status >/dev/null", timeout=60)


def apps(m):
    """An app that keeps rows, and a folder Ana picked for it."""
    m.succeed("daedalus-agent containers on 2>&1")
    m.succeed("daedalus-agent containers place board films /home/ana/Films 2>&1")
    print(m.succeed(f"daedalus-agent containers apply {PLAN} 2>&1"))
    m.wait_until_succeeds(f"test -s {ROWS}", timeout=60)


def runs(m):
    m.wait_until_succeeds("daedalus-agent containers status | grep -E '\"running\": *true'", timeout=180)


def remove(choice):
    return f"daedalus-agent uninstall {choice} --sure 2>&1"


def differ(was, now, may=None):
    """What is there now and was not, or was and is not, but for `may`."""
    wrong = []
    for w in WORDS:
        for sign, lines in (("+", now[w] - was[w]), ("-", was[w] - now[w])):
            for line in sorted(lines):
                if w == "disk" and SYSTEM.search(line):
                    continue
                if ACCOUNT.search(line) or (may and may(w, line)):
                    continue
                wrong.append(f"{w} {sign} {line}")
    return wrong


def same(was, now, what, may=None):
    wrong = differ(was, now, may)
    assert not wrong, f"{what}:\n" + "\n".join(wrong)


def kept(w, line):
    """What "Keep my data" says it keeps."""
    return w == "disk" and re.search(r" /var/lib/daedalus-(apps|agent)(/|$)", line) is not None


clean = computer("clean", DISK)
with subtest("a clean Debian, looked at twice, is the same"):
    up(clean)
    before = look(clean, "one")
    same(before, look(clean, "two"), "it changes by itself")

with subtest("installed, with an app that runs"):
    install(clean)
    apps(clean)
    rows = clean.succeed(f"cat {ROWS}")
    assert rows and differ(before, look(clean, "installed"))
    clean.succeed("sync")
    clean.shutdown()
installed = clean.at

with subtest("an app goes with its data, and what Ana picked stays"):
    m = computer("app", installed)
    up(m)
    runs(m)
    said = m.succeed("daedalus-agent containers remove board 2>&1")
    print(said)
    assert "/home/ana/Films" in said
    m.succeed(f"test -s {ROWS}")
    m.fail("daedalus-agent containers remove nobody everything")
    print(m.succeed("daedalus-agent containers remove board everything 2>&1"))
    m.fail("test -e /var/lib/daedalus-apps/apps/board")
    m.succeed("grep -q 'a film' /home/ana/Films/one")
    m.shutdown()

with subtest("remove everything, while the app runs: the computer is as it was"):
    m = computer("everything", installed)
    up(m)
    runs(m)
    print(m.succeed(remove("everything")))
    same(before, look(m, "after"), "after Remove everything")
    m.shutdown()

with subtest("a link in the data that leads elsewhere, and a person's file"):
    m = computer("link", installed)
    up(m)
    m.succeed("ln -s /home/ana /var/lib/daedalus-apps/apps/board/rows/link",
              "ln -s /home/ana/Films /var/lib/daedalus-agent/planted",
              "echo mine > /opt/daedalus-agent/mine")
    said = m.succeed(remove("everything"))
    print(said)
    assert "/opt/daedalus-agent" in said
    m.succeed("grep -q 'a film' /home/ana/Films/one", "grep -q mine /opt/daedalus-agent/mine")
    m.shutdown()

with subtest("keep my data, and installing again finds it"):
    m = computer("keep", installed)
    up(m)
    print(m.succeed(remove("keep-data")))
    same(before, look(m, "after"), "after Keep my data", kept)
    assert m.succeed(f"cat {ROWS}") == rows
    install(m)
    apps(m)
    assert m.succeed(f"cat {ROWS}") == rows
    m.succeed("grep -q 'a film' /home/ana/Films/one")
    print(m.succeed(remove("everything")))
    same(before, look(m, "last"), "after it was installed twice")
    m.shutdown()

with subtest("Daedalus is broken: no service, no settings, no podman"):
    m = computer("broken", installed)
    up(m)
    m.succeed("systemctl stop daedalus-agent.service",
              "echo '= not settings' > /var/lib/daedalus-agent/config.toml",
              "mv /usr/bin/podman /usr/bin/podman.away")
    print(m.succeed(remove("everything")))
    m.succeed("mv /usr/bin/podman.away /usr/bin/podman")
    same(before, look(m, "after"), "after a broken one")
    m.shutdown()

with subtest("a disk that cannot be written loses nothing, and says so"):
    m = computer("readonly", installed)
    up(m)
    m.succeed("systemctl stop daedalus-agent.service")
    m.succeed("sync; echo u > /proc/sysrq-trigger; sleep 2")
    print(m.fail(remove("everything")))
    m.succeed(f"test -s {ROWS}", "test -x /opt/daedalus-agent/bin/daedalus-agent")
    m.crash()

# The unit tests cut before every line of the list; here the real one is cut
# at moments all along it, and asked once more.
for n, after in enumerate([0.2, 0.7, 1.5, 3, 5, 8]):
    with subtest(f"the power goes {after} s into it"):
        m = computer(f"cut{n}", installed)
        up(m)
        runs(m)
        m.succeed(f"systemd-run --unit=test-remove --collect sh -c '{remove('everything')}'")
        time.sleep(after)
        m.crash()
        up(m)
        there = m.execute("test -e /opt/daedalus-agent/bin/daedalus-agent")[0] == 0
        print(f"the program is {'there' if there else 'gone'}")
        if there:
            print(m.succeed(f"/opt/daedalus-agent/bin/{remove('everything')}"))
        same(before, look(m, "after"), f"cut after {after} s")
        m.shutdown()
