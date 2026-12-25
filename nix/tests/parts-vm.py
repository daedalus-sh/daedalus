# What parts-vm.nix asks of the app of three parts, whichever way it runs.
# `podman(words, tool)` is a command for the user whose containers they are, `NAMES`
# the containers of its page, cache and database, in that order.
import time


def ask(words):
    return machine.succeed(podman(words)).strip()


def inside(name, words):
    return ask(f"exec {name} {words}")


def pid(name):
    out = machine.execute(podman("container inspect --format '{{.State.Running}} {{.State.Pid}}' " + name))[1].split()
    return out[1] if out[:1] == ["true"] else None


def there():
    return sorted(ask("ps --all --format '{{.Names}}'").split())


def networks():
    return ask("network ls --format '{{.Name}}'").split()


def whole():
    """The page found both others at its first try, and all three run."""
    machine.wait_until_succeeds(podman(f"exec {NAMES[0]} grep -q page /www/index.html"), timeout=300)
    said = inside(NAMES[0], "cat /www/first")
    assert said.endswith("both"), said
    assert all(pid(n) for n in NAMES), there()
    return said.split()[0]


def as_it_says():
    assert inside(NAMES[1], "cat /www/arguments").split("\n") == ["quick", "--save", "a b"]
    # A small init process, but where the image starts its own.
    first = [inside(n, "cat /proc/1/comm") for n in NAMES]
    assert first[2] == "tini" and first[0] == first[1] and first[0] in ("catatonit", "podman-init"), first
    times = [ask("container inspect --format '{{.Config.StopTimeout}}' " + n) for n in NAMES]
    assert times == ["30", "5", "60"], times
    for n in NAMES:
        assert inside(n, "grep NoNewPrivs /proc/self/status").split()[1] == "1"
        assert "1048576" in inside(n, "df -k /dev/shm"), inside(n, "df -k /dev/shm")
        assert inside(n, "printenv TZ") == ZONE


def each_one_killed(rows):
    for n in NAMES:
        before = {m: pid(m) for m in NAMES}
        machine.succeed(f"kill -KILL {before[n]}")
        retry(lambda _: pid(n) not in (None, before[n]), timeout_seconds=120)
        after = {m: pid(m) for m in NAMES}
        assert [m for m in NAMES if before[m] != after[m]] == [n], (n, before, after)
    for at in ["board-cache:6379/ready", "board-database:5432/rows"]:
        machine.wait_until_succeeds(podman(f"exec {NAMES[0]} wget -qO- http://{at}"), timeout=60)
    assert inside(NAMES[0], "wget -qO- http://board-database:5432/rows") == rows


def nobody_else(stranger, net):
    """`stranger`, a container of another app, finds no way to a part."""
    shape = "container inspect --format '{{(index .NetworkSettings.Networks \"" + net + "\").IPAddress}}' "
    for n, port in [(NAMES[1], 6379), (NAMES[2], 5432)]:
        at = ask(shape + n)
        machine.succeed(podman(f"exec {NAMES[0]} nc -z -w 3 {at} {port}"))
        machine.fail(podman(f"exec {stranger} nc -z -w 3 {at} {port}"))
    for name in ["board-cache", "board-database"]:
        inside(NAMES[0], f"nslookup -type=a {name}")
        machine.fail(podman(f"exec {stranger} nslookup -type=a {name}"))


def half_made(name, off, on):
    """The power went while podman made this one: its name is taken, and podman
    does not know it. buildah makes one just so."""
    image = ask("container inspect --format '{{.Image}}' " + name)
    machine.succeed(off)
    machine.execute(podman(f"rm --force --time=0 {name}"))
    machine.succeed(podman(f"from --pull=never --name {name} {image}", "buildah"))
    machine.fail(podman(f"container exists {name}"))
    machine.succeed(on)
    retry(lambda _: pid(name) is not None, timeout_seconds=120)


def cut():
    machine.crash()
    machine.start()
    machine.wait_for_unit("multi-user.target")


def in_its_own_time(words):
    began = time.monotonic()
    machine.succeed(words)
    took = time.monotonic() - began
    print(f"the part that is deaf to a stop took {took:.1f} s")
    assert 4 < took < 10, took
