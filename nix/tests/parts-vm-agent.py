import json

NAMES = ["daedalus-board.board", "daedalus-board.cache", "daedalus-board.database"]
OTHER = "daedalus-other.other"
NET = "daedalus-board"
ZONE = "Europe/Lisbon"
WHO = "daedalus-apps"


def podman(words, tool="podman"):
    return (f"cd / && setpriv --reuid={WHO} --regid={WHO} --clear-groups env HOME={HOME} "
            f"XDG_RUNTIME_DIR=/run/user/$(id -u {WHO}) {tool} {words}")


def contain(words):
    return f"daedalus-agent containers {words}"


def status():
    return json.loads(machine.succeed(contain("status")))


def later(plan):
    machine.succeed(f"systemd-run --unit=asked --collect $(command -v daedalus-agent) containers apply {plan}")


def settled():
    """What the next start makes of an apply that was cut."""
    machine.wait_until_succeeds(contain("status"), timeout=120)

    def well(_):
        s = status()
        return not s["problem"] and all(r["running"] for a in s["apps"] for r in a["runs"])

    retry(well, timeout_seconds=240)


with subtest("the parts start in order, each once it is ready"):
    machine.wait_for_unit("images-are-here.service")
    machine.wait_until_succeeds(contain("on"), timeout=30)
    print(machine.succeed(contain(f"apply {BOTH}")))

with subtest("the power goes as soon as it runs: what the first start wrote is there"):
    rows = machine.succeed(f"cat {ROWS}/rows").strip()
    cut()
    settled()
    assert rows and whole() == rows
    as_it_says()

with subtest("another app cannot reach a part"):
    nobody_else(OTHER, NET)
    machine.fail("ss -Hltn | grep -E ':(5432|6379) '")

with subtest("a part that dies comes back alone"):
    each_one_killed(rows)

with subtest("a part stops in its own time"):
    in_its_own_time(podman(f"stop {NAMES[1]}"))
    retry(lambda _: pid(NAMES[1]) is not None, timeout_seconds=120)

with subtest("the power went while podman made a part"):
    half_made(NAMES[1], "systemctl stop agent", "systemctl start agent")

with subtest("the power goes, and all of it starts again in order"):
    cut()
    settled()
    assert whole() == rows

with subtest("the power goes while one part is updated: what ran is whole"):
    later(NEVER)
    machine.wait_until_succeeds(
        podman("container inspect --format '{{.Config.Cmd}}' " + NAMES[2]) + " | grep silent", timeout=120)
    cut()
    settled()
    assert whole() == rows

with subtest("an update whose part never answers goes back whole"):
    said = machine.fail(contain(f"apply {NEVER} 2>&1"))
    assert "does not answer on port 5432" in said and "What ran before runs again" in said, said
    assert whole() == rows

with subtest("the app removed leaves nothing but its data"):
    machine.succeed(contain(f"apply {ALONE}"))
    assert there() == [OTHER], there()
    assert NET not in networks()
    assert machine.succeed(f"cat {ROWS}/rows").strip() == rows

with subtest("the power goes between any two steps of the first start"):
    for step in [f"network exists {NET}"] + [f"container exists {NAMES[i]}" for i in (2, 1, 0)]:
        later(BOTH)
        machine.wait_until_succeeds(podman(step), timeout=120)
        cut()
        settled()
        # Not begun, or all of it.
        if there() == [OTHER]:
            assert NET not in networks()
        else:
            assert whole() == rows
        machine.succeed(contain(f"apply {ALONE}"))
    machine.succeed(contain(f"apply {BOTH}"))
    assert whole() == rows
    machine.succeed(contain("off"))
    assert machine.succeed(f"cat {ROWS}/rows").strip() == rows
