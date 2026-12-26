# What both tests of the first ten minutes do, step by step.
import json
import re
import shlex
import time

HOME_FILES = f"/var/lib/{AGENT}/home"
PAGE = f"http://{HOME}.localhost"


def ana(words, on=None):
    """A command of the person whose computer this is."""
    return f"su - ana -c {shlex.quote(words)}"


def browse(step, *args, within=60, machine=None, profile=None, home=None):
    """One window, opened, used and closed."""
    env = f"WITHIN={within} " + (f"PROFILE=/home/ana/{profile} " if profile else "") + (f"HOME_PAGE={home} " if home else "")
    words = " ".join(shlex.quote(str(a)) for a in args)
    out = (machine or desk).succeed(ana(f"{env}browser {step} {words}"), timeout=within + 60)
    return json.loads(out.strip().split("\n")[-1])


def link(said):
    return re.search(r"http://\S+", said).group(0)


def start_here():
    """What the button in the window asks for, and the page it then opens."""
    return link(desk.succeed(ana(f"{AGENT} home start")))


def door():
    try:
        return link(desk.wait_until_succeeds(ana(f"{AGENT} home"), timeout=60))
    except Exception:
        print("LOG", desk.execute(f"tail -n 60 /var/lib/{AGENT}/logs/agent.log*; ls -laR {HOME_FILES}; ss -Hltnp")[1])
        raise


def fresh(machine=None):
    """The computer as it was on the day it was bought."""
    desk = machine or globals()["desk"]
    if desk.booted:
        desk.crash()
    for disk in desk.state_dir.glob("*.qcow2"):
        disk.unlink()
    desk.start()
    desk.wait_for_unit("agent.service")
    desk.wait_until_succeeds(ana(f"{AGENT} status"), timeout=60)


def comes(code, name):
    """The phone reads the picture, and says that the home is its own."""
    other.succeed("systemctl stop phone 2>/dev/null || true; rm -f /tmp/phone")
    other.succeed(
        "systemd-run --unit=phone --collect --setenv=PATH=/run/current-system/sw/bin "
        "--property=StandardOutput=file:/tmp/phone --property=StandardError=journal sh -c "
        + shlex.quote(f"tail -f /dev/null | phone {shlex.quote(code)} {shlex.quote(name)}")
    )


def phone(name="Ana's phone", machine=None, home=None, password=""):
    """A phone comes by the code on the page; what it was given is the answer."""
    desk = machine or globals()["desk"]
    desk.succeed("rm -f /tmp/code; systemctl reset-failed; true")
    desk.succeed(
        "systemd-run --unit=code --property=User=ana --setenv=HOME=/home/ana --setenv=WITHIN=90 "
        f"--setenv=HOME_PAGE={home or PAGE} "
        "--collect --setenv=PATH=/run/current-system/sw/bin "
        f"browser phone /tmp/code {shlex.quote(password)}"
    )
    desk.wait_until_succeeds("test -s /tmp/code", timeout=60)
    code = desk.succeed("cat /tmp/code").strip()
    comes(code, name)
    try:
        other.wait_until_succeeds("test -s /tmp/phone", timeout=60)
    except Exception:
        # The page says itself where it stopped once its time is over.
        print("MEETING", desk.execute(f"sleep 40; journalctl -u code --no-pager | tail -n 60; tail -n 60 /var/lib/{AGENT}/logs/agent.log*")[1])
        print("MEETING", other.execute("journalctl -u phone --no-pager | tail; ip -4 -o addr; ss -tnp")[1])
        raise
    desk.wait_until_fails("systemctl is-active code", timeout=60)
    return json.loads(other.succeed("cat /tmp/phone"))


def knock(address, *code):
    """Somebody without a pass calls a home's one open port. The home answers, and lets nothing in."""
    said = other.fail(shlex.join(["phone", "--knock", address, f"{HOME}.localhost", *code]) + " 2>&1")
    print("KNOCK", said)
    assert "GET /access/api/session: " in said, said


def by_phone(door, url, *more):
    """What the phone gets at `url`, through one of its two ways."""
    way = f"http://{door['username']}:{door['password']}@127.0.0.1:{door['port']}"
    return other.succeed(
        shlex.join(["curl", "-sS", "--fail", "-m", "20", "-p", "-x", way, *more, url])
    )


def window(on=None):
    """What the Daedalus window on this computer has to show."""
    ask = shlex.quote(json.dumps({"id": 1, "m": "dashboard", "p": {}}))
    out = (on or desk).succeed(ana(f"echo {ask} | socat -t 5 - UNIX-CONNECT:/var/lib/{AGENT}/run/agent.sock"))
    said = json.loads(out)
    assert "ok" in said, said
    return said["ok"]
