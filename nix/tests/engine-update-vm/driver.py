"""Fail readiness in three distinct ways. Never submit a run twice."""
import json
import re
from typing import Any

operator = "runuser -u fixture -- "
git = operator + "git -C /srv/fixture "
verbs = "/var/lib/daedalus-verbs"
status = verbs + "/engine-update-status.json"
ready = "/run/daedalus-controller/engine-ready"
current = "readlink -f /run/current-system"
ctl = "daedalus-controller.service"
receipt = (
    'echo "$(cat /proc/sys/kernel/random/boot_id) '
    '$(systemctl show --value -p InvocationID daedalus-controller.service) '
    '$(systemctl show --value -p MainPID daedalus-controller.service)"'
)
machine.wait_for_unit("multi-user.target")
machine.wait_for_unit(ctl)
machine.wait_for_unit("vm-health.service")
machine.wait_until_succeeds(receipt + " | cmp - " + ready, timeout=25)
machine.succeed(operator + "vm-setup")
# The store's first writer. The controller waits for the file, then takes the
# update family by itself, as on a fresh host.
machine.succeed(operator + "engine-vm-session seed")
machine.wait_until_succeeds(operator + "vm-call owner | grep -Fx rust", timeout=60)
machine.succeed(operator + "vm-call runs | grep -Fx '[]'")
old = machine.succeed(current)
new = machine.succeed("readlink -f /run/booted-system/specialisation/candidate")
assert old != new
client = "curl -fsS --cacert /run/vm-health/cert https://controller.example.org/health"
pending = "jq -e '.[-1].state==\"uncertain\"'"
initial = machine.succeed(git + "rev-parse HEAD").strip()
cases = [
    "store unavailable",
    "ack withheld",
    "startup failure",
    "pinned build fails",
    "guard unavailable",
    "hook rejects the commit",
    "healthy",
]
seen: list[dict[str, Any]] = []
for case, name in enumerate(cases, 1):
    with subtest(name):
        before = machine.succeed(receipt)
        base = machine.succeed(git + "rev-parse HEAD").strip()
        activating = case <= 3 or case == 7
        machine.succeed(f"echo {case} >/run/vm-case; : >/run/vm-proof")
        machine.succeed(operator + f"engine-vm-session open {case}")
        run = machine.succeed(operator + "vm-call start").strip()
        assert re.fullmatch("[0-9a-f-]+", run), run
        print("submitted", case, run)
        unit = f"daedalus-engine-update@{run}.service"
        journal = f"{verbs}/maintenance/engine/maintenance-{run}.jsonl"
        terminal = f"jq -e '.id==\"{run}\" and (.state==\"done\" or .state==\"failed\")' {status}"
        machine.wait_until_succeeds(f"grep -Fx switch:2 /run/vm-proof || {terminal}", timeout=75)
        if case == 2:
            machine.wait_until_succeeds(f"test $({current}) = {new.strip()}", timeout=20)
            withheld = "/run/daedalus-controller/withheld"
            machine.wait_until_succeeds(receipt + " | cmp - " + withheld, timeout=10)
            machine.succeed(client)
            machine.succeed(f"systemctl is-active {ctl}")
            machine.succeed(f"test $(systemctl show --value -p ActiveState {unit}) = activating")
            assert before != machine.succeed(receipt)
            assert machine.succeed("cat " + ready) == before
            machine.succeed(operator + "vm-call runs | " + pending)
        machine.wait_until_succeeds(terminal, timeout=160)
        if case in (1, 3):
            machine.succeed(f"journalctl -u {ctl} -b -o cat | grep -F 'candidate failure {case}'")
        print(machine.succeed(f"jq '{{state,phase,error}}' {status}"))
        events = machine.succeed("cat /run/vm-proof").splitlines()
        print(events)
        report = machine.succeed(f"jq -r 'select(.watchdogReport) | .watchdogReport.report' {journal}").strip()
        if activating:
            assert before != machine.succeed(receipt)
            assert events[:3] == ["staged", "build:2", "switch:2"], events
        else:
            assert before == machine.succeed(receipt)
            assert report == ""
            assert events == (["staged"] if case == 6 else ["staged", "build:2"]), events
            count = machine.succeed(git + f"rev-list --count {base}..HEAD")
            assert int(count) == (0 if case == 6 else 2)
            machine.succeed(operator + f"engine-vm-session revoke {case}")
        if case == 7:
            assert report == "healthy", report
            assert len(events) == 3
            assert machine.succeed(current) == new
            machine.succeed("jq -e '.version==2 and .annotations=={} and .roles=={}' /srv/fixture/site/infrastructure.json")
            assert machine.succeed(git + "rev-parse HEAD") == machine.succeed(git + "rev-parse origin/main")
            machine.succeed('test "$(jq -r .nodes.daedalus.locked.rev /srv/fixture/flake.lock)" = "$(' + operator + 'git -C /home/fixture/engine rev-parse HEAD)"')
        else:
            if activating:
                assert report == "unhealthy" or (case in (1, 3) and report == "switch-failed"), report
                assert events[3:] in (["build:1", "switch:1"], ["switch:2", "build:1", "switch:1"])
            assert machine.succeed(current) == old
            machine.succeed(git + f"diff --exit-code {initial} HEAD")
            assert machine.succeed(git + "rev-parse origin/main").strip() == initial
        assert machine.succeed(git + "status --porcelain") == ""
        machine.succeed(receipt + " | cmp - " + ready)
        machine.succeed(operator + f"engine-vm-session check {case}")
        state = "applied" if case == 7 else "cancelled"
        # A status read can settle an uncertain run. It must not be needed.
        machine.wait_until_succeeds(
            operator + f"vm-call observe {run} | grep -Fx {state}",
            timeout=45,
        )
        machine.wait_until_succeeds(
            operator + f"vm-call runs | jq -e 'length == {case} and .[-1].state==\"{state}\"'",
            timeout=10,
        )
        rows = json.loads(machine.succeed(operator + "vm-call runs"))
        assert len(rows) == case and rows[:-1] == seen, rows
        assert rows[-1]["operation"] == "engine-update"
        assert rows[-1]["state"] == state, rows
        seen = rows
        assert rows == json.loads(machine.succeed(operator + "vm-call runs"))
        machine.succeed(f"test $(ls {verbs}/maintenance/engine/maintenance-*.jsonl | wc -l) = {case}")
