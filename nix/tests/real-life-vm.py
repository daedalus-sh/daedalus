# What real-life-vm.nix asks, after memos-on-studio.py.
import time

uid = studio.succeed(f"id -u {WHO}").strip()
DATABASE, MEMOS = NAMES


def well(limit, what):
    """It opens and its database answers, within `limit` seconds."""
    began = time.monotonic()
    page = "curl --silent --fail --max-time 3 http://memos.localhost/healthz"
    asks = podman(f"exec {DATABASE} psql -U memos -d memos -tAc 'select count(*) from the_test'")
    studio.wait_until_succeeds(f"{page} && test \"$({asks} 2>/dev/null)\" = 1", timeout=limit)
    print(f"@@ {what}: well after {time.monotonic() - began:.0f} s")


def pid(name):
    return studio.succeed(podman("container inspect --format '{{.State.Pid}}' " + name)).strip()


def kill(name):
    studio.succeed(f"kill -KILL {pid(name)}")


def on_line(limit, what):
    began = time.monotonic()
    retry(lambda _: any(n["id"] == ID and n["connected"] for n in value("machines.machine_nodes")), timeout_seconds=limit)
    print(f"@@ {what}: on its line after {time.monotonic() - began:.0f} s")


def here():
    """What a person at studio reads."""
    return json.loads(studio.wait_until_succeeds("daedalus-agent containers status", timeout=60))


def home_reads():
    """The same at the home: the words of the problem, or None."""
    return value("machine.report", {"id": ID})["status"]["containers"]["problem"]


def says(words, limit=80):
    """Both say it (or, with None, that nothing is wrong)."""
    def so(at):
        said = at()
        return said is None if words is None else words in (said or "")
    for at in [lambda: here()["problem"], home_reads]:
        retry(lambda _: so(at), timeout_seconds=limit)


with subtest("each part is killed, and comes back alone"):
    for name in NAMES:
        kill(name)
        time.sleep(1)
        well(20, f"{name} killed")
    # With its helper dead too, podman says for ever that it runs.
    helper = studio.succeed(f"ps -o ppid= -p {pid(MEMOS)}").strip()
    studio.succeed(f"kill -KILL {helper} && kill -KILL {pid(MEMOS)}")
    time.sleep(1)
    well(40, "a part and podman's helper killed")
    studio.succeed(f"systemctl kill --kill-whom=main --signal=KILL user@{uid}")
    time.sleep(1)
    well(60, "the apps' manager killed, and everything with it")
    was = pid(DATABASE)
    studio.succeed("systemctl kill --signal=KILL agent")
    time.sleep(1)
    well(20, "the agent killed")
    on_line(30, "the agent killed")
    assert pid(DATABASE) == was
    home.succeed("systemctl kill --signal=KILL daedalus-controller")
    up()
    on_line(60, "the home's controller killed")
    assert pid(DATABASE) == was

with subtest("one that keeps crashing rests, is said, and holds up nothing else"):
    was = pid(DATABASE)
    studio.succeed("systemd-run --quiet --unit=crash --setenv=PATH=/run/current-system/sw/bin bash -c 'while sleep 0.1; do pkill -KILL -x memos && echo killed; done'")
    retry(lambda _: "keeps stopping" in (here()["apps"][0]["waiting"] or ""), timeout_seconds=40)
    killed = lambda: int(studio.succeed("journalctl -u crash -o cat | grep -c killed"))
    before = killed()
    time.sleep(40)
    print(f"@@ killed {before} times until it rested, {killed()} in the 40 s after")
    assert killed() - before <= 2
    assert pid(DATABASE) == was
    studio.succeed("systemctl stop crash")
    well(80, "it no longer crashes")
    retry(lambda _: here()["apps"][0]["waiting"] is None, timeout_seconds=20)

for disk, at in {"The disk with the apps' data": "/var/lib/daedalus-apps", "This computer's disk": "/var/lib/daedalus-agent"}.items():
    with subtest(f"full: {disk}"):
        # To the last block, those kept for root too.
        studio.execute(f"fallocate -l $(( $(stat -f --format='%a*%S' {at}) - 4096*1024 )) {at}/fill; cat /dev/zero > {at}/fill2")
        print("@@", studio.succeed(f"df -k {at}"))
        says("is full. Make room on it")
        assert here()["problem"].startswith(disk), here()["problem"]
        print("@@", here()["problem"])
        well(5, "its disk is full")
        studio.succeed("systemctl kill --signal=KILL agent")
        well(30, "the agent killed with no room")
        says("is full. Make room on it")
        studio.crash()
        studio.start()
        retry(lambda _: "is full" in (here()["problem"] or ""), timeout_seconds=120)
        studio.succeed(f"rm {at}/fill {at}/fill2")
        well(90, "room again after a power cut")
        says(None)
        assert there() == NAMES

with subtest("asleep for nine hours, and awake on another network"):
    was = [pid(n) for n in NAMES]
    studio.send_monitor_command("stop")
    home.succeed("date -s '+9 hours'")
    retry(lambda _: not any(n["id"] == ID and n["connected"] for n in value("machines.machine_nodes")), timeout_seconds=60)
    studio.send_monitor_command("cont")
    studio.succeed("date -s '+9 hours'; ip address add 192.168.1.77/24 dev eth1; ip address del $(ip -4 -o address show eth1 | awk 'NR==1 {print $4}') dev eth1")
    on_line(30, "awake")
    well(5, "awake")
    assert [pid(n) for n in NAMES] == was
    says(None, 20)
    assert row()["now"] == "runs", row()

with subtest("the power goes on both sides while several things change at once"):
    write = (f"while true; do for s in light dark; do setpriv --reuid={USER} --regid=users --clear-groups curl -sf -o /dev/null --unix-socket /run/daedalus-web/web.sock "
             f"-H 'host: {SITE}' -H 'origin: https://{SITE}' -H 'sec-fetch-site: same-origin' -H 'content-type: application/json' -H {shlex.quote('cookie: ' + cookie)} "
             f"--data '{{\"id\":\"settings.save_theme\",\"version\":1,\"revision\":\"{REVISION}\",\"requestId\":\"00000000-0000-4000-8000-000000000002\",\"input\":{{\"presetId\":\"graphite\",\"scheme\":\"'$s'\"}}}}' "
             f"http://{SITE}/operations/settings.save_theme && echo saved; done; done")
    value("settings.save_theme", {"presetId": "graphite", "scheme": "dark"})
    for seconds in [0.5, 2, 5]:
        off(False)
        stands("off")
        home.succeed(f"systemd-run --quiet --unit=write --setenv=PATH=/run/current-system/sw/bin bash -c {shlex.quote(write)}")
        put()
        time.sleep(seconds)
        assert int(home.succeed("journalctl --boot --unit=write -o cat | grep -c saved")) > 1
        studio.crash()
        home.crash()
        home.start()
        studio.start()
        up()
        stands("runs")
        well(60, f"cut {seconds} s after the order")
        assert there() == NAMES, there()
        theme = value("settings.theme")
        print("@@", theme)
        assert theme["presetId"] == "graphite" and theme["scheme"] in ["light", "dark"], theme
