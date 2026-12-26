# The page "Two computers in ten minutes", from top to bottom: each of its
# steps is one here, in its order. Pressed and read are the page's own words.
# What the window of the app shows is done by the command that asks for the same.
FIRST, SECOND = "metube", "stirling-pdf"
steps = [s for part in PAGE_OF_DOCS["parts"] for s in part["steps"]]
its = {}  # what the phone and the codes gave


def screen(text):
    """The words of a line that are on a screen."""
    return re.findall(r"\*\*(.+?)\*\*", text)


def computer(step, press=True, **more):
    """Does the step in the browser of the first computer, and sees what the page says is there."""
    words = [w for line in step.get("do", []) for w in screen(line)] if press else []
    ask = {"press": words, "see": screen(step["see"]), **more}
    said = json.loads(desk.succeed(
        f"curl -sS --data-raw {shlex.quote(json.dumps(ask))} http://127.0.0.1:9100",
        timeout=more.get("within", 60) * 4 + 30))
    assert "wrong" not in said, f"{step['id']}: {said['wrong']}\n{said['text']}"
    return said


def joins(says, within=60):
    """What the second computer says of its joining."""
    try:
        second.wait_until_succeeds(f"grep -q {shlex.quote(says)} /tmp/join", timeout=within)
    except Exception:
        print("JOIN", second.execute(f"cat /tmp/join; tail -n 40 /var/lib/{AGENT}/logs/agent.log*")[1])
        raise


def opens_on_phone(app):
    def there(_):
        try:
            return "<html" in by_phone(its["apps"], f"http://{app}.localhost/").lower()
        except Exception:
            return False

    retry(there, timeout_seconds=60)


def installed(machine):
    machine.wait_until_succeeds(ana(f"{AGENT} status"), timeout=60)
    assert window(machine)["home"]["can"] is True, window(machine)["home"]


def start(step):
    url = start_here()
    desk.succeed(
        "systemd-run --unit=window --property=User=ana --setenv=HOME=/home/ana --setenv=WITHIN=120 "
        "--collect --setenv=PATH=/run/current-system/sw/bin "
        f"browser stay {shlex.quote(url)} 9100"
    )
    desk.wait_for_open_port(9100, timeout=60)


def open_app(step):
    tab = computer(step, inside=f'[data-app="{FIRST}"]', opens=True)["tab"]
    assert tab["url"].startswith(f"http://{FIRST}.localhost") and tab["status"] == 200, tab


def phone_code(step):
    its["link"] = computer(step)["link"]


def phone_joined(step):
    computer(step)
    other.wait_until_succeeds("test -s /tmp/phone", timeout=60)
    its.update(json.loads(other.succeed("cat /tmp/phone")))


def second_code(step):
    its["code"] = re.search(rf"{AGENT} join (\S+?)\.?\s", computer(step)["text"]).group(1)


def second_join(step):
    second.succeed(
        "touch /tmp/say; systemd-run --unit=join --collect --setenv=PATH=/run/current-system/sw/bin "
        "--property=StandardOutput=file:/tmp/join --property=StandardError=file:/tmp/join sh -c "
        + shlex.quote(f"tail -f /tmp/say | {AGENT} join {its['code']}")
    )
    joins("This is desk.")


def second_yes(step):
    second.succeed("echo yes >>/tmp/say")
    joins("Now say in")
    computer({"id": step["id"], "see": "**Whose is …?**"})


def second_finish(step):
    second.wait_until_fails(f"pgrep -x -f '{AGENT} join .*'", timeout=60)
    print("JOINED", second.succeed("cat /tmp/join; systemctl stop join 2>/dev/null || true"))


def second_allow(step):
    print(second.succeed(ana(f"{AGENT} allow on apps")))
    second.wait_until_succeeds(ana(f"{AGENT} allow") + " | grep -q '^on .*Run apps'", timeout=60)


def second_put(step):
    computer(step, inside=f'[data-other="{SECOND}"]', within=400, pictures="/tmp/home")
    for size in ("wide", "narrow"):
        for light in ("light", "dark"):
            desk.copy_from_machine(f"/tmp/home-{size}-{light}.png")


def second_open(step):
    opens_on_phone(SECOND)
    ask = ana(f"curl -sS --fail -m 20 -o /dev/null http://{SECOND}.localhost/")
    second.succeed(ask)
    desk.fail(ask)


STEPS = {
    "install": lambda step: installed(desk),
    "start": start,
    "owner": lambda step: computer(step, fill={"Your name": "Ana"}),
    "pick": lambda step: computer(step, inside=f'[data-app="{FIRST}"]', within=300),
    "open": open_app,
    "phone-app": lambda step: other.succeed("command -v phone"),
    "phone-code": phone_code,
    "phone-scan": lambda step: comes(its["link"], "Ana's phone"),
    "phone-yes": lambda step: computer(step, press=False),
    "phone-in": phone_joined,
    "phone-open": lambda step: opens_on_phone(FIRST),
    "second-install": lambda step: installed(second),
    "second-code": second_code,
    "second-join": second_join,
    "second-yes": second_yes,
    "second-in": computer,
    "second-finish": second_finish,
    "second-allow": second_allow,
    "second-put": second_put,
    "second-open": second_open,
}
assert list(STEPS) == [s["id"] for s in steps], "the page and its test have not the same steps"

start_all()
net.wait_for_unit("images-are-here.service")
net.wait_for_open_port(443)
for machine in (desk, second, other):
    machine.wait_for_unit("agent.service")

begun = time.monotonic()
for n, step in enumerate(steps, 1):
    at = time.monotonic()
    with subtest(f"step {n}, {step['id']}"):
        STEPS[step["id"]](step)
    print(f"STEP {n} {step['id']}: {time.monotonic() - at:.1f} s")
took = time.monotonic() - begun
print(f"PAGE {len(steps)} steps in {took:.0f} s")
assert took < 600, "ten minutes, says its title"
