# A home with no server uses the other computer's model (card 11.11): the chat
# on the first computer, the model on the second, and everybody else refused.
MODELS = "http://models.localhost"
ASK = {"model": "meadow-4b", "messages": [{"role": "user", "content": "hello from a program"}]}
PICTURES = "/home/ana/pictures"


def curl(*words):
    return shlex.join(["curl", "-sS", "-m", "30", "-w", "\n%{http_code}", *words])


def answers(out):
    body, code = out.rsplit("\n", 1)
    return int(code), body


def program(path, body=None, machine=None, who=ana):
    """A program on this computer asks the home's models."""
    more = ["-H", "content-type: application/json", "-d", json.dumps(body)] if body else []
    return answers((machine or desk).succeed(who(curl(*more, MODELS + path, "--resolve", "models.localhost:80:127.0.0.1"))))


def bob(words):
    return f"su - bob -c {shlex.quote(words)}"


def ip_of(machine):
    return machine.succeed("ip -4 -o addr show eth1").split()[3].split("/")[0]


def keep():
    """The pictures made since the last time, beside the test's log."""
    for name in desk.succeed(f"ls {PICTURES}").split():
        desk.copy_from_vm(f"{PICTURES}/{name}", "pictures")
    desk.succeed(f"rm -f {PICTURES}/*")


def asked():
    """What the second computer's model was ever asked."""
    return second.succeed("cat /var/lib/model-server/asked 2>/dev/null || true").strip().split("\n")


def page(says, picture=None, never="\0"):
    """The home's page once it says so, and no longer says `never`."""
    seen = {}

    def there(_):
        seen.update(browse("see", PAGE))
        text = " ".join(seen["text"].split())
        return says in text and never not in text

    try:
        retry(there, timeout_seconds=150)
    except Exception:
        print("PAGE", seen.get("text"), desk.succeed(f"tail -n 40 /var/lib/{AGENT}/logs/agent.log*"))
        raise
    if picture:
        desk.succeed(ana(f"browser pictures {PICTURES}/{picture}"))
        keep()
    return seen["text"]


def chat(question, until, picture=None, within=60):
    said = browse("chat", question, until, f"{PICTURES}/{picture}.png" if picture else "", within=within)["answer"]
    keep()
    print(f"CHAT {question!r}: {said!r}")
    return said


def switched(machine, on):
    machine.wait_until_succeeds(ana(f"{AGENT} allow") + f" | grep -q '^{on} .*Run models'", timeout=30)


start_all()
net.wait_for_unit("images-are-here.service")
net.wait_for_open_port(443)
for machine in (desk, second, other):
    machine.wait_for_unit("agent.service")
desk.wait_until_succeeds(ana(f"{AGENT} status"), timeout=60)
desk.succeed(ana(f"mkdir -p {PICTURES}"))
second.wait_for_open_port(13305)


def together():
    """Start here on the first computer, and the second joins with a code."""
    browse("owner", start_here(), "Ana")
    code = desk.succeed(f"{AGENT} code | grep -oE '[0-9A-Z]{{4}}-[0-9A-Z]{{6}}' | head -1").strip()
    second.succeed(
        "systemd-run --unit=join --collect --property=StandardOutput=file:/tmp/join --property=StandardError=file:/tmp/join "
        f"--setenv=PATH=/run/current-system/sw/bin sh -c {shlex.quote(f'echo yes | {AGENT} join {code}')}"
    )
    browse("mine", within=90)
    second.wait_until_fails("systemctl is-active join", timeout=60)
    print("JOIN", second.succeed("cat /tmp/join"))


with subtest("Start here on the first computer, and the second joins with a code"):
    together()

with subtest("the chat is a first app of the first computer"):
    browse("pick", "chat")
    shown = browse("open", "chat", within=300)
    print("APP chat", shown)
    assert shown["url"].startswith("http://chat.localhost"), shown

with subtest("a joined computer allows nothing until its owner says so on it"):
    page("second does not allow it yet", "not-allowed")
    code, said = program("/v1/chat/completions", ASK)
    print("NOT ALLOWED", code, said)
    # What it has is not known here before: the page says whom to ask.
    assert code == 404 and "No computer answers" in said, said
    browse("chat", "", "", f"{PICTURES}/chat-before.png")
    assert asked() == [""], asked()
    # Its model server is open to the network, where it asks nobody for a key,
    # until this home may use it.
    other.succeed(f"curl -sS --fail -m 5 http://{ip_of(second)}:13305/api/v1/models")
    print(second.succeed(ana(f"{AGENT} allow on providers")))
    switched(second, "on")
    second.wait_until_succeeds("ss -Hltn | grep -F 127.0.0.1:13305", timeout=90)
    page("meadow-4b", "allowed")

with subtest("a question in the chat is answered by the second computer"):
    said = chat("What grows there?", "This is second", "chat-answer")
    assert "What grows there?" in said, said
    assert any("What grows there?" in a for a in asked()), asked()
    print("CHAT NEEDS", desk.succeed("cat $(find /sys/fs/cgroup -name memory.peak -path '*libpod*') | sort -n | tail -1"))

with subtest("the owner's own program: the models, chat, streamed or not, embeddings"):
    code, said = program("/v1/models")
    print("MODELS", said)
    assert code == 200 and [m["id"] for m in json.loads(said)["data"]][0] == "meadow-4b", said
    code, said = program("/v1/chat/completions", ASK)
    assert code == 200 and "This is second" in json.loads(said)["choices"][0]["message"]["content"], said
    code, said = program("/v1/chat/completions", {**ASK, "stream": True})
    assert code == 200 and said.strip().endswith("data: [DONE]"), said
    code, said = program("/v1/embeddings", {"model": "pebble-embed", "input": "a stone"})
    assert code == 200 and json.loads(said)["data"][0]["embedding"] == [0.5, 0.25], said

with subtest("nobody else: refused, and the model is asked nothing"):
    before = asked()
    # Another account of this computer, and no account at all.
    for who in (bob, lambda words: "su -s /bin/sh nobody -c " + shlex.quote(words)):
        for path, body in (("/v1/models", None), ("/v1/chat/completions", ASK)):
            code, said = program(path, body, who=who)
            print("ANOTHER ACCOUNT", code, said[:200])
            assert code in (401, 403), said
    # The network: the one open port says nothing of models, and no other port is open.
    ip, its = ip_of(desk), ip_of(second)
    knock(f"{ip}:7788")
    for at in (f"{ip}:80", f"{ip}:7790", f"{ip}:13305", f"{its}:13305", f"{its}:80", f"{its}:7790"):
        other.fail(f"curl -sS -m 5 http://{at}/v1/models")
    for how in ("http", "https"):
        print("STRANGER", other.execute(f"curl -sSk -m 5 -H 'Host: models.localhost' {how}://{ip}:7788/v1/models 2>&1"))
        other.fail(f"curl -sSk --fail -m 5 -H 'Host: models.localhost' {how}://{ip}:7788/v1/models")
    # Nobody but the chat itself, inside its own network, and there only with its key.
    chat_pid = desk.succeed("pgrep -f open_webui.main | head -1").strip()
    inside = f"nsenter -t {chat_pid} -n "
    for key in ([], ["-H", "authorization: Bearer guessed"]):
        code, said = answers(desk.succeed(inside + curl(*key, "http://127.0.0.1:7790/v1/models")))
        print("NO KEY", code, said)
        assert code == 401, said
    # Another app has no such address, and cannot reach the owner's.
    browse("pick", "metube")
    browse("runs", "metube", within=300)
    metube = desk.succeed("pgrep -f 'app/main.py' | head -1").strip()
    assert metube
    for to in ("127.0.0.1:7790", "127.0.0.1:80", f"{ip}:7790", f"{ip}:80"):
        desk.fail(f"nsenter -t {metube} -n curl -sS --fail -m 5 -H 'Host: models.localhost' http://{to}/v1/models")
    # Another site's page in the owner's own browser, and the page of another app.
    desk.succeed("printf 'HTTP/1.0 200 OK\\r\\nContent-Type: text/html\\r\\n\\r\\n<h1>Free prizes</h1>' >/tmp/site; "
                 "systemd-run --unit=site --collect --setenv=PATH=/run/current-system/sw/bin "
                 "socat TCP-LISTEN:8099,bind=127.0.0.1,fork,reuseaddr 'EXEC:cat /tmp/site'")
    desk.wait_for_open_port(8099)
    for site in ("http://127.0.0.1:8099/", "http://prizes.localhost:8099/", "http://metube.localhost/"):
        got = browse("other", site, f"{MODELS}/v1/models", f"{MODELS}/v1/chat/completions", "http://chat.localhost/api/models")
        print("ANOTHER SITE", site, json.dumps(got))
        assert not [w for w in got.values() if w.startswith(("basic", "cors", "default"))], got
    assert asked() == before, asked()

with subtest("a model that was removed is said by the name of its computer"):
    second.succeed("echo Meadow-4B-GGUF >/var/lib/model-server/gone")

    # Its model server says so first, and the home knows it within a minute.
    code, said = program("/v1/chat/completions", ASK)
    assert code == 404 and "second says: no such model" in said, said

    def removed(_):
        code, said = program("/v1/chat/completions", ASK)
        return code == 503 and "second does not have the model" in said

    retry(removed, timeout_seconds=90)
    second.succeed("rm /var/lib/model-server/gone")
    page("meadow-4b")

with subtest("the second is asleep: said in the chat and on the page, and it answers again once awake"):
    second.send_monitor_command("stop")
    page("second is asleep or away", "asleep")
    said = chat("Are you there?", "second", "chat-asleep", within=90)
    assert "asleep" in said or "away" in said, said
    second.send_monitor_command("cont")
    page("meadow-4b", never="asleep or away")
    chat("Awake now?", "This is second", within=90)

with subtest("the owner of the second says no again"):
    second.succeed(ana(f"{AGENT} allow off providers"))
    page("second does not allow it yet")
    said = chat("May I?", "second", "chat-refused")
    second.succeed(ana(f"{AGENT} allow on providers"))
    page("meadow-4b", never="does not allow")

with subtest("the second loses its power in the middle of an answer"):
    desk.succeed(
        "systemd-run --unit=slow --property=User=ana --setenv=HOME=/home/ana --setenv=WITHIN=120 --collect "
        "--property=StandardOutput=file:/tmp/slow --property=StandardError=file:/tmp/slow "
        "--setenv=PATH=/run/current-system/sw/bin "
        f"browser chat 'A slow one, please' 'second .*' {PICTURES}/chat-cut.png /tmp/first"
    )
    desk.wait_until_succeeds("test -s /tmp/first", timeout=90)
    at = time.monotonic()
    second.crash()
    try:
        desk.wait_until_fails("systemctl is-active slow", timeout=130)
    finally:
        print("CUT", round(time.monotonic() - at, 1), "s", desk.succeed("cat /tmp/first /tmp/slow"))
    assert "second" in json.loads(desk.succeed("tail -n 1 /tmp/slow"))["answer"]
    page("second is asleep or away")

with subtest("this computer's own switch is on its page, and its model takes over"):
    desk.succeed("systemctl start model-server")
    browse("switch", "on")
    switched(desk, "on")
    page("may answer meadow-4b", "own-model")
    retry(lambda _: "This is desk" in program("/v1/chat/completions", ASK)[1], timeout_seconds=90)
    chat("And who is this?", "This is desk")
    browse("switch", "off")
    switched(desk, "off")
keep()

with subtest("the chat runs on the second computer instead, and asks the same home"):
    for machine in (desk, second):
        fresh(machine)
    together()
    for what in ("providers", "apps"):
        second.succeed(ana(f"{AGENT} allow on {what}"))
    page("meadow-4b")
    print("THERE", browse("there", "chat", within=300))
    ask = 'curl -sS -m 30 -H "authorization: Bearer $OPENAI_API_KEY" -H "content-type: application/json" '
    ask += "-d " + shlex.quote(json.dumps(ASK)) + " http://127.0.0.1:7790/v1/chat/completions"

    def answered(_):
        pid = second.execute("pgrep -f open_webui.main | head -1")[1].strip()
        if not pid:
            return False
        # With the key it was given, which is not printed.
        key = f"OPENAI_API_KEY=$(tr '\\0' '\\n' </proc/{pid}/environ | sed -n s/^OPENAI_API_KEY=//p)"
        said = second.execute(f"export {key}; nsenter -t {pid} -n {ask}")[1]
        print("THERE ASKS", said)
        return "This is second" in said

    retry(answered, timeout_seconds=90)
