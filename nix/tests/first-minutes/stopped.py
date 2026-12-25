# The first ten minutes, with something going wrong at every step, and with
# somebody else on the same network who wants to be first.
APP = "metube"
CODE = "0000-0000"

start_all()
net.wait_for_unit("images-are-here.service")
net.wait_for_open_port(443)
other.wait_for_unit("agent.service")


def again():
    """The same computer after its plug was pulled."""
    desk.crash()
    desk.start()
    desk.wait_for_unit("agent.service")
    desk.wait_until_succeeds("ip -4 -o addr show eth1 | grep -q inet", timeout=60)


def kill():
    """The service dies where it stands."""
    desk.succeed("systemctl kill --signal=KILL agent.service")


def look():
    return browse("look")


def stands(app, how, within=300):
    """Until `app` stands that way on the page; what it says then."""
    def there(_):
        nonlocal seen
        seen = look()
        return seen["apps"][app]["stands"] == how
    seen = None
    retry(there, timeout_seconds=within)
    return seen["apps"][app]


def session():
    return json.loads(desk.succeed(ana(f"curl -sS --fail {PAGE}/access/api/session --resolve {HOME}.localhost:80:127.0.0.1")))


def full(leave_mb):
    """Something else fills the disk but for so much, the part kept for root included."""
    desk.succeed("rm -f /var/filler; sync")
    free = int(desk.succeed("echo $(( $(stat -f -c '%f * %S' /var) / 1048576 ))"))
    desk.succeed(f"fallocate -l {free - 64}M /var/filler")
    desk.succeed("dd if=/dev/zero of=/var/filler bs=64k oflag=append conv=notrunc 2>/dev/null || true; sync")
    desk.succeed(f"truncate -s -{leave_mb}M /var/filler; sync")


with subtest("before Start here nothing of a home is there, and nothing listens"):
    fresh()
    desk.fail(f"test -e {HOME_FILES}")
    listens = desk.succeed("ss -Hltn").split("\n")
    assert not [l for l in listens if ":7788" in l], listens

with subtest("a full disk when the home is made: it says so, and goes on by itself"):
    full(0)
    # Whether its settings still find room or not, the person is told.
    said = desk.fail(ana(f"timeout 50 {AGENT} home start 2>&1"))
    print("FULL", said)
    assert "The disk of this computer is full" in said, said
    # Room for the settings, and not for the home.
    desk.succeed("truncate -s -300K /var/filler; sync")
    desk.execute(ana(f"timeout 50 {AGENT} home start"))
    retry(lambda _: "The disk of this computer is full" in (window()["home"]["problem"] or ""), timeout_seconds=60)
    print("FULL", window()["home"])
    desk.succeed("rm /var/filler")
    first = door()

with subtest("killed and without power before there is an owner"):
    kill()
    door()
    again()
    url = door()
    assert not session()["ownerExists"]

with subtest("nobody else becomes the owner"):
    ip = desk.succeed("ip -4 -o addr show eth1").split()[3].split("/")[0]
    # From the network: one port is open, and it is not the page.
    listens = [l.split()[3] for l in desk.succeed("ss -Hltn").strip().split("\n")]
    outside = [l for l in listens if not l.startswith(("127.", "[::1]"))]
    print("LISTENS", listens)
    assert {l.rsplit(":", 1)[1] for l in outside} <= {"7788"}, outside
    other.fail(f"curl -sS -m 5 -H 'Host: {HOME}.localhost' http://{ip}/access/api/session")
    other.fail(f"curl -sS -m 5 -H 'Host: {HOME}.localhost' http://{ip}:7788/access/api/session")
    # Nor behind that port, with the code in hand and a key of its own.
    code = url.split("#")[1]
    knock(f"{ip}:7788", code)
    assert not session()["ownerExists"]
    # From this computer: somebody else's account is shown nothing.
    for who in ["nobody", "bob"]:
        got = desk.succeed(
            f"setpriv --reuid={who} --clear-groups curl -sS -m 5 -o /dev/null -w '%{{http_code}}' "
            f"--resolve {HOME}.localhost:80:127.0.0.1 {PAGE}/access/api/session"
        )
        assert got == "403", (who, got)
        desk.fail(f"su - {who} -s /bin/sh -c '{AGENT} home'")
    # And the person's own browser needs the code of this very home.
    body = json.dumps({"code": CODE, "username": "eve", "password": "a long enough passphrase"})
    got = desk.succeed(ana(
        f"curl -sS --resolve {HOME}.localhost:80:127.0.0.1 -H 'Origin: {PAGE}' -H 'Content-Type: application/json' "
        f"-d {shlex.quote(body)} {PAGE}/access/api/setup"
    ))
    print("REFUSED", got)
    assert "\"ok\":true" not in got, got
    assert not session()["ownerExists"]

with subtest("two windows at once: one owner, and the other one is told"):
    urls = [door(), door()]
    for n, name in enumerate(["Ana", "Ana Two"]):
        desk.succeed(
            f"systemd-run --unit=window{n} --property=User=ana --setenv=HOME=/home/ana --setenv=WITHIN=25 "
            f"--setenv=PROFILE=/home/ana/browser{n} --setenv=PATH=/run/current-system/sw/bin "
            f"--property=StandardOutput=file:/tmp/window{n} --property=StandardError=file:/tmp/window{n} "
            f"--property=RemainAfterExit=yes browser owner {shlex.quote(urls[n])} {shlex.quote(name)}"
        )
    for n in range(2):
        desk.wait_until_succeeds(f"systemctl show -p SubState window{n} | grep -E 'exited|failed'", timeout=90)
    came = [desk.succeed(f"cat /tmp/window{n}") for n in range(2)]
    print("WINDOWS", came)
    won = [n for n in range(2) if '"done"' in came[n]]
    assert len(won) == 1, came
    assert session()["ownerExists"]
    desk.succeed(f"rm -rf /home/ana/browser; mv /home/ana/browser{won[0]} /home/ana/browser")
    # The home's own button now opens the home, with no code in it.
    assert "#" not in door(), door()

with subtest("Start here again, by two at once, changes nothing"):
    before = desk.succeed(f"cat /var/lib/{AGENT}/config.toml {HOME_FILES}/authority/record | sha256sum")
    desk.succeed(ana(f"{AGENT} home start & {AGENT} home start; wait"))
    assert desk.succeed(f"cat /var/lib/{AGENT}/config.toml {HOME_FILES}/authority/record | sha256sum") == before

with subtest("the window closed and the power cut after the owner: nobody is asked again"):
    again()
    door()
    seen = look()
    assert seen["path"] == "/start" and seen["apps"][APP]["stands"] == "offered", seen
    # And without the browser's own memory, the passkey is enough.
    desk.succeed("cp /home/ana/browser/passkeys.json /tmp/keys && rm -rf /home/ana/browser2 && "
                 "install -d -o ana /home/ana/browser2 && install -o ana /tmp/keys /home/ana/browser2/passkeys.json")
    browse("back", profile="browser2")
    # It is one reader with one count: a copy that lags is refused as a stolen one.
    desk.succeed("cp /home/ana/browser2/passkeys.json /home/ana/browser/passkeys.json")

with subtest("no network when the app is picked: said, and it goes on when it is back"):
    desk.block()
    browse("pick", APP)
    retry(lambda _: "again by itself" in look()["apps"][APP]["says"], timeout_seconds=240)
    print("NO NETWORK", look()["apps"][APP]["says"])
    desk.unblock()

with subtest("the service killed and the power cut on the way: it goes on where it was"):
    desk.sleep(2)
    kill()
    door()
    assert look()["apps"][APP]["stands"] in ("coming", "runs")
    again()
    door()
    shown = browse("open", APP, within=300)
    print("CAME BACK", shown)

with subtest("not enough disk: said before anything is downloaded"):
    # The browser that looks needs some room of its own; what is kept for root is nobody's.
    kept = int(desk.succeed("echo $(( ($(stat -f -c '%f - %a' /var)) * $(stat -f -c %S /var) / 1048576 ))"))
    full(kept + 400)
    retry(lambda _: "disk" in look()["apps"]["stirling-pdf"]["says"].lower(), timeout_seconds=60)
    print("NO ROOM", look()["apps"]["stirling-pdf"]["says"])
    desk.succeed("rm /var/filler")
    retry(lambda _: "disk" not in look()["apps"]["stirling-pdf"]["says"].lower(), timeout_seconds=60)

with subtest("two windows pick the same app at once: it comes once"):
    desk.succeed("cp -r /home/ana/browser /home/ana/browser3 && chown -R ana /home/ana/browser3")
    desk.succeed(ana("(browser pick stirling-pdf &) ; PROFILE=/home/ana/browser3 WITHIN=60 browser pick stirling-pdf || true"), timeout=120)
    stands("stirling-pdf", "runs")
    again()
    door()
    assert stands("stirling-pdf", "runs")["stands"] == "runs"
    stands(APP, "runs")

with subtest("a phone, and one that nobody let in"):
    its = phone()
    boot = json.loads(by_phone(its["pages"], its["app"] + "/operations/bootstrap", "-H", f"Authorization: Bearer {its['token']}"))
    assert boot["signedIn"] is True, boot
    ip = desk.succeed("ip -4 -o addr show eth1").split()[3].split("/")[0]
    knock(f"{ip}:7788")
    # The home starts again under it: the phone finds it by itself.
    kill()
    door()
    other.wait_until_succeeds(
        shlex.join(["curl", "-sS", "--fail", "-m", "10", "-p", "-x",
                    f"http://{its['apps']['username']}:{its['apps']['password']}@127.0.0.1:{its['apps']['port']}",
                    f"http://{APP}.localhost/"]), timeout=90)

with subtest("Start here on a computer that belongs to a home already"):
    code = desk.succeed(f"{AGENT} code | grep -oE '[0-9A-Z]{{4}}-[0-9A-Z]{{6}}' | head -1").strip()
    other.succeed(
        f"systemd-run --unit=join --collect --property=StandardOutput=file:/tmp/join --property=StandardError=file:/tmp/join "
        f"--setenv=PATH=/run/current-system/sw/bin sh -c {shlex.quote(f'echo yes | {AGENT} join {code}')}"
    )
    browse("mine", within=90)
    other.wait_until_fails("systemctl is-active join", timeout=60)
    print("JOIN", other.succeed("cat /tmp/join"))
    before = other.succeed(f"sha256sum /var/lib/{AGENT}/config.toml")
    said = other.fail(f"{AGENT} home start 2>&1")
    assert "belongs to a home already" in said, said
    assert other.succeed(f"sha256sum /var/lib/{AGENT}/config.toml") == before
    other.fail(f"test -e {HOME_FILES}")
