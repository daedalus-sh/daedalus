import os
import re
import subprocess
from concurrent.futures import ThreadPoolExecutor

WORDS = ["disk", "written", "run", "jobs", "accounts", "programs", "mounts", "firewall", "network"]
LOOKS = "/var/tmp/looks"
ROWS = "/var/lib/daedalus-apps/apps/board/rows/rows"

# The copies Debian's own tools make of the lists of accounts when they change one.
COPIES = re.compile(r" /etc/(passwd|group|shadow|gshadow|subuid|subgid)-$")
# The apps' account, which stays with what the apps kept.
ACCOUNT = re.compile(r"daedalus-apps:|/etc/(passwd|group|shadow|gshadow|subuid|subgid)$")
# What the system itself writes while it runs, whoever is on it.
SYSTEM = re.compile(
    r" /var/(log|cache|tmp)(/|$)| /var/lib/(systemd|private|dbus|dpkg|apt)(/|$)"
    r"| /etc/(resolv\.conf|machine-id|\.pwd\.lock|\.updated|mtab)$| /root/\.bash_history$")

# A home that never answers: its key, as a person pastes it.
HOME = ":".join(["0101"] * 16)

machines = []


def computer(name, of):
    at = f"{os.getcwd()}/{name}.qcow2"
    subprocess.run([f"{QEMU}/qemu-img", "create", "-q", "-F", "qcow2", "-b", of, "-f", "qcow2", at], check=True)
    m = create_machine(
        f"{QEMU}/qemu-system-x86_64 -enable-kvm -cpu host -m 2048 -smp 2 -no-reboot"
        f" -kernel {KERNEL} -initrd {INITRD}"
        " -append 'root=/dev/vda rw console=ttyS0 net.ifnames=0 quiet'"
        f" -drive file={at},if=virtio,format=qcow2,cache=writethrough"
        " -netdev user,id=n -device virtio-net-pci,netdev=n"
        " -virtfs local,path=/nix/store,security_model=none,mount_tag=nix-store,readonly=on"
        " $QEMU_OPTS",
        name=name,
    )
    m.at = at
    machines.append(m)
    return m


def off():
    """The driver waits for ever for a computer it did not start by itself."""
    for m in machines:
        if m.booted:
            m.crash()


def up(m):
    """Started, with the programs of the test."""
    m.start()
    # The share is there a moment after the shell is.
    m.wait_until_succeeds("mkdir -p /run/test && { mountpoint -q /nix/store ||"
                          " mount -t 9p -o trans=virtio,version=9p2000.L,ro,msize=262144 nix-store /nix/store; }", timeout=60)
    m.succeed(f"systemd-run --unit=test-registry --collect {REGISTRY}")
    m.wait_until_succeeds(f"{CURL} -sf http://127.0.0.1:5000/v2/", timeout=60)
    m.succeed(f"mkdir -p /run/test/home && HOME=/run/test/home TMPDIR=/run/test {PUSH}")
    m.wait_until_succeeds("systemctl is-system-running | grep -E 'running|degraded'", timeout=120)


def look(m, name):
    """Kept in the computer: a list of a whole disk is long. Once it has its
    address, and Ana's sign-in, which ends a while after she left, is over."""
    m.wait_until_succeeds("ip -o -4 addr show eth0 | grep -q inet && { test -e /var/lib/systemd/linger/ana || ! test -e /run/user/1000; }", timeout=90)
    m.succeed(f"bash {LIST} {LOOKS}/{name}")


def install(m):
    """As install.sh does it, with the program from here."""
    m.succeed(
        'new=""; for d in /opt /usr/local/bin; do [ -d "$d" ] || new="$new $d"; done; '
        "mkdir -p /opt/daedalus-agent/bin /usr/local/bin && "
        f"cp {AGENT} /opt/daedalus-agent/bin/daedalus-agent && chmod 755 /opt/daedalus-agent /opt/daedalus-agent/bin && "
        "ln -sf /opt/daedalus-agent/bin/daedalus-agent /usr/local/bin/daedalus-agent && "
        'SUDO_USER=ana DAEDALUS_AGENT_NEW_FOLDERS="$new" /opt/daedalus-agent/bin/daedalus-agent install 2>&1 | tee /dev/stderr'
    )
    m.wait_until_succeeds("timeout 5 daedalus-agent status >/dev/null 2>&1", timeout=60)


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


def differ(m, was, now, may=None):
    """What is there now and was not, or was and is not, but for `may`."""
    said = m.succeed(
        f"cd {LOOKS}; for w in {' '.join(WORDS)}; do "
        f"{{ diff {was}/$w {now}/$w || true; }} | sed -n \"s,^> ,$w + ,p;s,^< ,$w - ,p\"; done"
    )
    wrong = []
    for line in said.splitlines():
        w, _, thing = line.split(" ", 2)
        if w == "disk" and SYSTEM.search(thing):
            continue
        if (w in ("disk", "written") and COPIES.search(thing)) or (may and may(w, thing)):
            continue
        wrong.append(line)
    return wrong


def same(m, now, what, may=None):
    look(m, now)
    wrong = differ(m, "before", now, may)
    if wrong:
        found.append(f"{what}:\n" + "\n".join(wrong))
        print("NOT THE SAME", found[-1][:6000])


# What is not as it was, of every case: said whole at the end.
found = []


def kept(w, line):
    """What "Keep my data" says it keeps."""
    return (w in ("disk", "written", "accounts") and ACCOUNT.search(line) is not None) or (
        w == "disk" and re.search(r" /var/lib/daedalus-(apps|agent)(/|$)", line) is not None)


clean = computer("clean", DISK)
with subtest("a clean Debian, looked at twice, is the same"):
    up(clean)
    look(clean, "before")
    same(clean, "again", "it changes by itself")

with subtest("installed, with an app that runs"):
    try:
        install(clean)
        apps(clean)
    except Exception:
        off()
        raise
    rows = clean.succeed(f"cat {ROWS}")
    look(clean, "installed")
    assert rows and differ(clean, "before", "installed")
    clean.succeed("sync")
    clean.shutdown()
installed = clean.at


def case_app():
    print("an app goes with its data, and what Ana picked stays")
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


def case_everything():
    print("remove everything, while the app runs: the computer is as it was")
    m = computer("everything", installed)
    up(m)
    runs(m)
    print(m.succeed(remove("everything")))
    same(m, "after", "after Remove everything")
    m.shutdown()


def case_link():
    print("a link in the data that leads elsewhere, and a person's file")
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


def case_keep():
    print("keep my data, and installing again finds it")
    m = computer("keep", installed)
    up(m)
    print(m.succeed(remove("keep-data")))
    same(m, "after", "after Keep my data", kept)
    assert m.succeed(f"cat {ROWS}") == rows
    install(m)
    apps(m)
    assert m.succeed(f"cat {ROWS}") == rows
    m.succeed("grep -q 'a film' /home/ana/Films/one")
    print(m.succeed(remove("everything")))
    same(m, "last", "after it was installed twice")
    m.shutdown()


def case_home():
    print("a computer that keeps a home: kept with the data, and gone with everything")
    m = computer("home", installed)
    up(m)
    at = "/var/lib/daedalus-agent/home"
    m.succeed("su - ana -c 'daedalus-agent home start' 2>&1")
    m.wait_until_succeeds("su - ana -c 'daedalus-agent home' 2>&1", timeout=60)
    key = m.succeed(f"sha256sum {at}/authority/*")
    # Without --sure it says what would go, and removes nothing.
    said = m.succeed("daedalus-agent uninstall everything 2>&1 </dev/null || true")
    print(said)
    assert "This computer keeps your home" in said and "who belongs to it" in said
    print(m.succeed(remove("keep-data")))
    m.succeed(f"test -s {at}/private/core.sqlite")
    m.fail(f"test -e {at}/pages")
    assert m.succeed(f"sha256sum {at}/authority/*") == key
    same(m, "after", "after Keep my data of a home", kept)
    install(m)
    m.wait_until_succeeds("su - ana -c 'daedalus-agent home' 2>&1", timeout=60)
    assert m.succeed(f"sha256sum {at}/authority/*") == key
    print(m.succeed(remove("everything")))
    same(m, "last", "after Remove everything of a home")
    m.shutdown()


def case_broken():
    print("Daedalus is broken: no service, no settings, no podman")
    m = computer("broken", installed)
    up(m)
    m.succeed("systemctl stop daedalus-agent.service",
              "echo '= not settings' > /var/lib/daedalus-agent/config.toml",
              "mv /usr/bin/podman /usr/bin/podman.away")
    print(m.succeed(remove("everything")))
    m.succeed("mv /usr/bin/podman.away /usr/bin/podman")
    same(m, "after", "after a broken one")
    m.shutdown()


def case_away():
    print("the home is off: it says that the home still lists this computer")
    m = computer("away", installed)
    up(m)
    m.succeed(f"daedalus-agent pair --key {HOME} --at 10.0.2.77:7788 2>&1")
    assert "If your home cannot be reached" in m.succeed("daedalus-agent uninstall everything 2>&1 </dev/null || true")
    said = m.succeed(remove("everything"))
    print(said)
    assert "It lists this computer until you remove it there" in said
    same(m, "after", "after the home was off")
    m.shutdown()


def case_readonly():
    print("a disk that cannot be written loses nothing, and says so")
    m = computer("readonly", installed)
    up(m)
    m.succeed("systemctl stop daedalus-agent.service")
    m.succeed("sync; echo u > /proc/sysrq-trigger; sleep 2")
    print(m.fail(remove("everything")))
    m.succeed(f"test -s {ROWS}", "test -x /opt/daedalus-agent/bin/daedalus-agent")
    m.crash()


def cut(name, gone):
    """The power goes the moment `gone` is no longer there, with nothing more
    written to the disk; then it is asked once more. The unit tests cut before
    every line of the list, here it is the real one."""
    m = computer(name, installed)
    up(m)
    runs(m)
    m.execute("systemd-run --unit=test-remove --collect sh -c "
              f"'{remove('everything')} & while [ -e {gone} ]; do :; done; echo b > /proc/sysrq-trigger'")
    m.wait_for_shutdown()
    up(m)
    there = m.execute("test -e /opt/daedalus-agent/bin/daedalus-agent")[0] == 0
    print(f"cut when {gone} was gone: the program is {'there' if there else 'gone'}")
    if there:
        print(m.succeed(f"/opt/daedalus-agent/bin/{remove('everything')}"))
    same(m, "after", f"cut when {gone} was gone")
    m.shutdown()


CUTS = [
    "/etc/systemd/system/daedalus-agent.service",
    "/var/lib/systemd/linger/daedalus-apps",
    "/var/lib/daedalus-apps/home",
    "/var/lib/daedalus-apps/apps/board",
    "/var/lib/daedalus-agent/identity.key",
    "/var/lib/daedalus-agent/config.toml",
    "/var/lib/daedalus-agent",
    "/usr/local/bin/daedalus-agent",
]

# Two at a time: each has a computer of its own.
with subtest("everything else, each on its own copy of that computer"), ThreadPoolExecutor(2) as two:
    cases = {c.__name__: two.submit(c) for c in
             [case_everything, case_keep, case_app, case_link, case_home, case_broken, case_away, case_readonly]}
    cases |= {f"cut {at}": two.submit(cut, f"cut{n}", at) for n, at in enumerate(CUTS)}
    for name, case in cases.items():
        if case.exception():
            found.append(f"{name}: {case.exception()!r}"[:3000])
            print("FAILED", found[-1])
        else:
            print("DONE", name)

off()
assert not found, "\n\n".join(found)
