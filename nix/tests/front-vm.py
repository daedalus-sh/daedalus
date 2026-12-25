# One app opened through the agent's own front, as NixOS runs it: only the user
# whose program carries the visits gets to it.
NAMES = ["board", "board-cache", "board-database"]
PORT = 18100


def podman(words, tool="podman"):
    return f"su - {USER} -c {shlex.quote(tool + ' ' + words)}"


def page(at="127.0.0.1"):
    return f"curl --silent --fail --max-time 5 http://{at}:{PORT}/index.html"


def as_user(who, words):
    return f"setpriv --reuid={who} --clear-groups {words}"


with subtest("it answers the one user, on this computer alone"):
    machine.wait_for_unit("multi-user.target")
    whole()
    assert "page" in machine.succeed(as_user(USER, page()))
    listens = machine.succeed(f"ss -Hltn 'sport = :{PORT}'").split()
    assert listens[3] == f"127.0.0.1:{PORT}", listens

with subtest("another user of this computer does not reach it"):
    for who in ["nobody", "root"]:
        machine.fail(as_user(who, page()))

with subtest("another app's container does not reach it"):
    lan = machine.succeed("ip -4 -o addr show eth1").split()[3].split("/")[0]
    for n, net in enumerate(["traefik-net", "pasta"]):
        ask(f"run -d --name stranger{n} --network {net} {IMAGE} silent")
        for at in ["host.containers.internal", "127.0.0.1", lan]:
            machine.fail(podman(f"exec stranger{n} wget -q -T 3 -O- http://{at}:{PORT}/index.html"))
        ask(f"rm --force --time=0 stranger{n}")

with subtest("without the guard the app does not run"):
    machine.succeed("systemctl stop daedalus-front-guard")
    assert pid("board") is None
    assert "daedalus-front" not in machine.succeed("iptables -S")
    machine.succeed("systemctl start podman-board")
    machine.wait_until_succeeds(as_user(USER, page()), timeout=60)
    machine.fail(as_user("nobody", page()))

with subtest("the firewall loaded anew leaves the guard where it was"):
    machine.succeed("systemctl reload firewall")
    machine.fail(as_user("nobody", page()))
    machine.succeed("systemctl restart firewall")
    machine.fail(as_user("nobody", page()))
    assert "page" in machine.succeed(as_user(USER, page()))
