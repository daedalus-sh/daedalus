# Ten new computers, one after the other.
RUNS = 10

start_all()
net.wait_for_unit("images-are-here.service")
net.wait_for_open_port(443)
other.wait_for_unit("agent.service")
took = []

for run in range(RUNS):
    with subtest(f"a new computer, {run + 1} of {RUNS}"):
        fresh()
        app = "metube"
        begun = time.monotonic()
        browse("owner", start_here(), "Ana")
        owner = time.monotonic()
        browse("pick", app)
        shown = browse("open", app, within=300)
        opened = time.monotonic()
        assert shown["url"].startswith(f"http://{app}.localhost"), shown
        seen = browse("look")
        assert seen["path"] == "/start" and seen["onlyHere"] == 1, seen
        its = phone()
        # The app through one way, the home's own page through the other.
        page = by_phone(its["apps"], f"http://{app}.localhost/")
        assert "<html" in page.lower(), page[:400]
        home = json.loads(by_phone(its["pages"], its["app"] + "/operations/bootstrap", "-H", f"Authorization: Bearer {its['token']}"))
        assert home["signedIn"] is True and home["ownHome"] is True, home
        done = time.monotonic()
        took.append([round(t - begun, 1) for t in (owner, opened, done)])
        print(f"RUN {run + 1}: owner {took[-1][0]} s, app open {took[-1][1]} s, on the phone {took[-1][2]} s")

print("TIMES " + json.dumps(took))

# MySpeed is not here: it ends when it does not reach the internet, and this
# network has none.
with subtest("another app beside it"):
    for app in ["stirling-pdf"]:
        browse("pick", app)
        begun = time.monotonic()
        shown = browse("open", app, within=600)
        print(f"APP {app}: {time.monotonic() - begun:.1f} s, {shown}")
    seen = browse("look")
    assert [seen["apps"][a]["stands"] for a in ("metube", "stirling-pdf")] == ["runs"] * 2, seen
    print(desk.succeed("free -m; df -h /; podman stats --no-stream 2>&1 | head -5; true"))
