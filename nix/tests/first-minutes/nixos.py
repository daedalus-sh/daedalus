# A server that NixOS makes, from its first start.
APP = "metube"
OVER = {"home": f"https://{PAGES}", "machine": server}


def on(machine, who, words):
    return machine.succeed(f"su - {who} -c {shlex.quote(words)}")


def door_answers():
    server.wait_until_succeeds(f"curl -sk --fail https://{PAGES}/access/api/session", timeout=120)


start_all()
net.wait_for_unit("images-are-here.service")
net.wait_for_open_port(443)
server.wait_for_unit("daedalus-controller.service")
door_answers()
begun = time.monotonic()

with subtest("nobody on the network can become its owner"):
    knocked = other.fail(f"phone --knock {server_ip}:7788 {HOME}.localhost aaaaaaaa-aaaaaaaa-aaaaaaaa-aaaaaaaa 2>&1")
    print("KNOCK " + knocked)
    # Its page is there for the whole network, as on every server, and takes no owner without the code.
    ask = shlex.join(["curl", "-sk", "-m", "10", "-o", "/dev/null", "-w", "%{http_code}", "--resolve", f"{PAGES}:443:{server_ip}",
        "-H", f"origin: https://{PAGES}", "-H", "sec-fetch-site: same-origin", "-H", "content-type: application/json",
        "--data", json.dumps({"code": "aaaaaaaa-aaaaaaaa-aaaaaaaa-aaaaaaaa", "username": "bob", "password": "a long enough passphrase"}),
        f"https://{PAGES}/access/api/setup"])
    said = other.succeed(ask)
    assert said.startswith("4"), said

with subtest("the owner, with the code of this computer"):
    code = on(server, USER, "daedalus-access-setup").strip().split("\n")[-1].strip()
    browse("owner", f"https://{PAGES}/access/setup#{code}", "Ana", "a long enough passphrase", **OVER)
    owner = time.monotonic()

with subtest("an app is picked, and its controller dies at once"):
    browse("pick", APP, **OVER)
    server.succeed("systemctl kill -s KILL daedalus-controller")
    server.wait_until_succeeds("systemctl is-active daedalus-controller", timeout=60)
    door_answers()
    browse("runs", APP, within=300, **OVER)
    runs = time.monotonic()
    seen = browse("look", **OVER)
    assert seen["path"] == "/start" and seen["onlyHere"] == 1, seen
    browse("pictures", "/tmp/server-start", **OVER)
    for look in ["wide-light", "wide-dark", "narrow-light", "narrow-dark"]:
        server.copy_from_machine(f"/tmp/server-start-{look}.png", "pictures")
    log = on(server, USER, "git -C /etc/nixos log --format=%s")
    print("LISTENS " + server.succeed("ss -Hltn | awk '{print $4}' | sort | tr '\\n' ' '"))
    assert len(log.strip().split("\n")) == 2, log

with subtest("the app answers nobody but Daedalus"):
    port = server.succeed("ss -Hltn | grep -o '127.0.0.1:181[0-9]*'").strip()
    server.fail(f"setpriv --reuid=nobody --clear-groups curl -s -m 5 http://{port}/")
    other.fail(f"curl -s -m 5 http://{server_ip}:{port.split(':')[1]}/")

with subtest("it opens on a phone, and so do the home's pages"):
    its = phone(**OVER)
    page = by_phone(its["apps"], f"http://{APP}.localhost/")
    assert "<html" in page.lower(), page[:400]
    home = json.loads(by_phone(its["pages"], its["app"] + "/operations/bootstrap", "-H", f"Authorization: Bearer {its['token']}"))
    assert home["signedIn"] is True and home["begins"] is False, home

took = [round(t - begun, 1) for t in (owner, runs, time.monotonic())]
print("RUN server: " + json.dumps(took))

with subtest("it is the same after the power went"):
    server.crash()
    server.wait_for_unit("daedalus-controller.service")
    door_answers()
    server.succeed("/run/booted-system/specialisation/picked/bin/switch-to-configuration test")
    browse("runs", APP, within=300, **OVER)
