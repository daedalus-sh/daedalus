import time


def told(what, words):
    print(f"@@ {what}: " + studio.execute(words)[1].strip()[-1500:])


def shows():
    told("ps", podman("ps --all --format '{{.Names}} {{.Status}} {{.Restarts}}'"))
    told("status", "daedalus-agent containers status")


uid = studio.succeed(f"id -u {WHO}").strip()


def back(what, limit=150):
    began = time.monotonic()
    ok = False
    while time.monotonic() - began < limit:
        if studio.execute("curl --silent --fail --max-time 3 http://memos.localhost/healthz")[0] == 0 and "running" in studio.execute(podman(f"container inspect --format '{{{{.State.Status}}}}' {NAMES[0]}"))[1]:
            ok = True
            break
        time.sleep(0.5)
    print(f"@@ {what}: back={ok} after {time.monotonic() - began:.1f} s")
    if not ok:
        shows()
        told("journal", "journalctl -u agent -n 40 --no-pager -o cat")


def pid(n):
    return studio.succeed(podman("container inspect --format '{{.State.Pid}}' " + n)).strip()


told("processes", f"ps -u {uid} -o pid,ppid,cgroup,args --cols 220")
for n in NAMES:
    studio.succeed(f"kill -KILL {pid(n)}")
    time.sleep(2)
    shows()
    back(f"killed {n}")
studio.succeed("pkill -KILL -x conmon")
time.sleep(2)
back("conmon")
told("helpers", f"ps -u {uid} -o pid,args --cols 160")
for h in ["aardvark-dns", "pasta", "slirp4netns", "rootlessport", "dbus-broker", "dbus-daemon"]:
    if studio.execute(f"pkill -KILL -u {uid} -f {h}")[0] == 0:
        time.sleep(1)
        back(h)
studio.succeed("systemctl kill --signal=KILL agent")
back("agent")
studio.succeed(f"systemctl kill --kill-whom=main --signal=KILL user@{uid}")
time.sleep(3)
told("manager", f"systemctl status user@{uid} --no-pager | head -20; ls /run/user/{uid}")
back("user manager", 200)
