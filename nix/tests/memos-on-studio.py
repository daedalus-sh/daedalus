# How the tests with Memos on studio begin (put-app-vm.nix, real-life-vm.nix): a home, a
# computer that joined it, and an app with a database that a person put there.
import json
import shlex

WHO = "daedalus-apps"
APPS_HOME = "/var/lib/daedalus-apps/home"
DATA = "/var/lib/daedalus-apps/apps/memos"
PASSWORD = "a long enough passphrase"
NAMES = ["daedalus-memos.database", "daedalus-memos.memos"]
SECRETS = "find /var/lib/daedalus-apps /var/lib/daedalus-agent -path '*secret*' -type f | grep memos"
cookie = None


def ask(path, body=None):
    """A request of the owner's browser to the home."""
    more = f"-H {shlex.quote('cookie: ' + cookie)} " if cookie else ""
    if body is not None:
        more += f"--data {shlex.quote(json.dumps(body))} "
    return home.succeed(
        f"setpriv --reuid={USER} --regid=users --clear-groups curl -sS -i --max-time 30 "
        f"--unix-socket /run/daedalus-web/web.sock -H 'host: {SITE}' -H 'origin: https://{SITE}' "
        f"-H 'sec-fetch-site: same-origin' -H 'content-type: application/json' {more} http://{SITE}{path}"
    ).replace("\r", "")


def value(id, data=None):
    out = ask(f"/operations/{id}", {
        "id": id, "version": 1, "revision": REVISION,
        "requestId": "00000000-0000-4000-8000-000000000001", "input": data})
    head, body = out.split("\n\n", 1)
    assert " 200" in head.split("\n", 1)[0], out
    return json.loads(body)["value"]


def up():
    home.wait_for_unit("daedalus-controller")
    home.wait_until_succeeds(
        f"setpriv --reuid={USER} --regid=users --clear-groups curl -sS --unix-socket /run/daedalus-web/web.sock"
        f" -H 'host: {SITE}' http://{SITE}/access/api/session", timeout=60)


def podman(words):
    return (f"cd / && setpriv --reuid={WHO} --regid={WHO} --clear-groups env USER={WHO} HOME={APPS_HOME} "
            f"XDG_RUNTIME_DIR=/run/user/$(id -u {WHO}) podman {words}")


def there():
    return sorted(studio.succeed(podman("ps --format '{{.Names}}'")).split())


def put():
    """Taken at once, but in the seconds after it was deleted there: the computer's
    last word still names it."""
    def taken(_):
        did = value("apps.put", {"app": "memos", "computer": ID, "values": {}})
        assert did["ok"] or "runs on studio already" in did["reason"], did
        return did["ok"]
    retry(taken, timeout_seconds=30)


def off(delete):
    did = value("apps.take_off", {"app": "memos", "delete": delete})
    assert did["ok"], did


def row():
    return next((p for p in value("apps.placed") if p["app"] == "memos"), None)


def stands(now, timeout=300):
    """Until it stands so; every change on the way is printed."""
    last = []

    def well(_):
        r = row()
        if [r] != last:
            last[:] = [r]
            print(r)
        return (r and r["now"]) == now
    retry(well, timeout_seconds=timeout)
    return last[0]


def opens():
    studio.wait_until_succeeds("curl --silent --fail --max-time 10 http://memos.localhost/healthz", timeout=120)


def sql(words):
    return studio.succeed(podman(f"exec {NAMES[0]} psql -U memos -d memos -tAc {shlex.quote(words)}")).strip()


def kept():
    """What this test wrote in its database, which no other has."""
    return sql("select count(*) from the_test") == "1"


with subtest("the first owner signs in, and lets the computer in"):
    up()
    code = home.succeed(f"su - {USER} -c daedalus-access-setup").strip().split("\n")[-1].strip()
    out = ask("/access/api/setup", {"code": code, "username": "alice", "password": PASSWORD})
    assert " 200" in out.split("\n", 1)[0], out
    cookie = next(l for l in out.split("\n") if l.lower().startswith("set-cookie:")).split(":", 1)[1].split(";")[0].strip()
    key = value("machine.list")["controller"]["fingerprint"]
    studio.wait_for_unit("images-are-here.service")
    studio.wait_until_succeeds("daedalus-agent containers status", timeout=60)
    print(studio.succeed(f"daedalus-agent pair --key {key} --at home:{PORT}"))

    def waiting():
        return [m["pending"] for m in value("machine.list")["machines"] if m["pending"]]

    retry(lambda _: waiting() != [], timeout_seconds=60)
    new = waiting()[0]
    ID = new["id"]
    out = ask("/access/api/machine/approve", {"id": ID, "publicKey": new["public_key"], "password": PASSWORD})
    assert " 200" in out.split("\n", 1)[0], out
    retry(lambda _: any(n["id"] == ID and n["connected"] for n in value("machines.machine_nodes")), timeout_seconds=60)


def choice():
    all = value("apps.places", {"app": "memos"})["computers"]
    return next((c for c in all if c["id"] == ID), {"why": "not there yet", "reached": False})


with subtest("nothing runs there before its owner lets it"):
    retry(lambda _: "run apps" in (choice()["why"] or "").lower(), timeout_seconds=150)
    studio.succeed("daedalus-agent containers on")
    retry(lambda _: choice()["why"] is None and choice()["reached"], timeout_seconds=150)

with subtest("Run Memos on studio"):
    put()
    r = stands("runs")
    assert r["computerName"] == "studio" and r["data"], r
    assert there() == NAMES, there()

with subtest("it opens by its name"):
    opens()
    page = studio.succeed("curl --silent --fail http://memos.localhost/")
    assert "<title>" in page and "emos" in page, page

    def addresses():
        front = (value("machine.report", {"id": ID})["status"].get("front") or {}).get("apps", [])
        return [a["address"] for a in front if a["id"] == "memos"]

    retry(lambda _: addresses() == ["http://memos.localhost"], timeout_seconds=150)
    sql("create table the_test as select 1")
    assert kept()
