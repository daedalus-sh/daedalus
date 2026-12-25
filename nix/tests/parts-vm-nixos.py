NAMES = ["board", "board-cache", "board-database"]
NET = "parts-board-net"
ZONE = "Etc/UTC"


def podman(words, tool="podman"):
    return f"su - {USER} -c {shlex.quote(tool + ' ' + words)}"


def switch(to):
    return machine.execute(f"{to}/bin/switch-to-configuration test 2>&1", timeout=600)


with subtest("the parts start in order, each once it is ready"):
    machine.wait_for_unit("multi-user.target")
    rows = whole()
    as_it_says()
    machine.wait_for_unit("board-database-ready.service")
    machine.succeed("sync")

with subtest("another app cannot reach a part"):
    ask(f"run -d --name stranger --network traefik-net {IMAGE} silent")
    nobody_else("stranger", NET)
    ask("rm --force --time=0 stranger")

with subtest("a part that dies comes back alone"):
    each_one_killed(rows)

with subtest("a part stops in its own time"):
    in_its_own_time("systemctl stop podman-board-cache")
    machine.succeed("systemctl start podman-board-cache")

with subtest("the power went while podman made a part"):
    half_made(NAMES[1], "systemctl stop podman-board-cache", "systemctl start podman-board-cache")

with subtest("the power goes between any two steps of the start"):
    cut()
    machine.wait_until_succeeds(podman(f"network exists {NET}"), timeout=240)
    for name in ["board-database", "board-cache", "board"]:
        cut()
        machine.wait_until_succeeds(podman(f"container exists {name}"), timeout=240)
    cut()
    assert whole() == rows

with subtest("a part that never answers fails the switch, and going back is whole"):
    base = machine.succeed("readlink -f /run/current-system").strip()
    code, said = switch(f"{base}/specialisation/never")
    print(said)
    assert code != 0 and "board-database-ready" in said, said
    assert "does not answer after three minutes" in machine.succeed("journalctl -u board-database-ready")
    code, said = switch(base)
    assert code == 0, said
    machine.wait_for_unit("board-database-ready.service", timeout=240)
    machine.succeed("systemctl restart podman-board")
    assert whole() == rows

with subtest("the app removed leaves nothing but its data"):
    code, said = switch(f"{base}/specialisation/gone")
    assert code == 0, said
    assert there() == [], there()
    assert NET not in networks()
    left = machine.succeed("systemctl list-units --all --plain --no-legend 'podman-board*' 'board-*' '*parts-board*'")
    # A bare name another unit is ordered after is no unit.
    left = [u for u in left.splitlines() if u.split()[1:3] != ["not-found", "inactive"]]
    assert left == [], left
    assert machine.succeed(f"cat {ROWS}/rows").strip() == rows
