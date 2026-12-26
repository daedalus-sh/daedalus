# What put-app-vm.nix asks, after memos-on-studio.py.

with subtest("its secret is on that computer, and nowhere else"):
    # The value goes from file to file and is never printed.
    secret = [f for f in studio.succeed(SECRETS).split() if f.endswith('.env')]
    assert len(secret) == 1, secret
    assert studio.succeed(f"stat -c %a {secret[0]}").strip() == "600"
    studio.succeed(f"cut -d= -f2- {secret[0]} | tr -d '\\n' > /tmp/shared/look")
    home.succeed("test $(wc -c < /tmp/shared/look) -ge 16")
    home.fail("grep -rqFf /tmp/shared/look /home /var/lib /run/daedalus-export 2>/dev/null")
    home.fail("journalctl -o cat | grep -qFf /tmp/shared/look")
    studio.fail("journalctl -o cat | grep -qFf /tmp/shared/look")
    studio.succeed("rm /tmp/shared/look")

with subtest("the home goes, and the app runs on, through a power cut of its own"):
    home.crash()
    opens()
    studio.crash()
    studio.start()
    opens()
    assert kept() and there() == NAMES
    home.start()
    up()
    stands("runs")

with subtest("taken off while the computer is away: done when it is back, and its data stays"):
    studio.crash()
    off(False)
    assert row()["now"] == "leaving"
    # The choice outlives the home too.
    home.crash()
    home.start()
    up()
    assert row()["now"] == "leaving"
    studio.start()
    stands("off")
    assert there() == []
    studio.succeed(f"test -n \"$(ls -A {DATA})\"")
    studio.fail("curl --silent --fail --max-time 5 http://memos.localhost/healthz")

with subtest("it runs again with what it kept"):
    put()
    stands("runs")
    opens()
    assert kept()

with subtest("deleted, with the power going on both sides: nothing is left"):
    off(True)
    studio.crash()
    home.crash()
    home.start()
    up()
    studio.start()
    retry(lambda _: row() is None, timeout_seconds=300)
    assert there() == []
    studio.fail(f"test -e {DATA}")
    studio.fail(SECRETS)

with subtest("the power goes at the computer at moments of a first start: it runs there once, whole"):
    for moment in [f"test -e {DATA}"] + [podman(f"container exists {n}") for n in NAMES]:
        put()
        studio.wait_until_succeeds(moment, timeout=120)
        studio.crash()
        studio.start()
        stands("runs")
        assert there() == NAMES, there()
        opens()
        off(True)
        retry(lambda _: row() is None, timeout_seconds=300)

with subtest("a computer whose access ended keeps the app, and the page says so"):
    put()
    stands("runs")
    value("nodes.revoke_node", {"id": ID})
    retry(lambda _: row()["gone"], timeout_seconds=150)
    assert there() == NAMES
    opens()
