"""Count new routed IPv4 packets. Never add a forwarding decision."""
import hashlib
import ipaddress
import json
import re
import subprocess
import sys
import time


def call(*args, data=None):
    return subprocess.run(args, input=data, text=True, stdout=subprocess.PIPE,
                          timeout=15, check=True).stdout


def inventory(plan):
    # Project only network identity. Container config and env stay in Podman.
    template = '{{.Name}}|{{.Id}}|{{.State.StartedAt}}|{{.State.Running}}|{{json .NetworkSettings.Networks}}'
    lines = call("podman", "inspect", "--type", "container", "--format", template,
                 "--", *plan).splitlines()
    rows = {}
    for line in lines:
        name, cid, started, running, nets = line.split("|", 4)
        networks = json.loads(nets)
        if running != "true" or list(networks) != [plan[name]["network"]]:
            raise ValueError("inactive run or changed attachments")
        entry = networks[plan[name]["network"]]
        if entry.get("GlobalIPv6Address"):
            raise ValueError("dual-stack observation is unsupported")
        rows[name] = dict(id=cid, started=started, ip=str(ipaddress.IPv4Address(entry["IPAddress"])),
                          destinations=plan[name]["destinations"])
    if rows.keys() != plan.keys():
        raise ValueError("incomplete inventory")
    return rows


TABLE = "ip daedalus_observe"


def compile_rules(rows):
    lines = []
    for index, (name, row) in enumerate(sorted(rows.items())):
        if not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]*", name):
            raise ValueError("invalid run ID")
        source = ipaddress.IPv4Address(row["ip"])
        dev = json.loads(call("ip", "-j", "route", "get", str(source)))[0]["dev"]
        if not re.fullmatch(r"[a-zA-Z0-9_.-]+", dev):
            raise ValueError("invalid bridge")
        chain = f"run_{index}"
        lines += [
            f"add chain {TABLE} {chain}",
            f'add rule {TABLE} forward iifname "{dev}" oifname != "{dev}" '
            f'ip saddr {source} ip saddr @live ct direction original ct state new '
            f'ct status & dnat == 0 jump {chain}',
            f"add rule {TABLE} {chain} counter",
        ]
        for dest in row["destinations"].values():
            address = ipaddress.IPv4Address(dest["address"])
            proto, port = dest["protocol"], dest["port"]
            if proto not in ("tcp", "udp") or not 1 <= int(port) <= 65535:
                raise ValueError("invalid endpoint")
            lines.append(f"add rule {TABLE} {chain} ip daddr {address} {proto} dport {int(port)} return")
        lines.append(f"add rule {TABLE} {chain} counter")
    return lines


def read_table():
    tables = json.loads(call("nft", "-j", "list", "tables", "ip"))["nftables"]
    if not any(x.get("table", {}).get("name") == "daedalus_observe" for x in tables):
        return []
    return json.loads(call("nft", "-j", "list", "table", "ip", "daedalus_observe"))["nftables"]


def observe(rows):
    rules = compile_rules(rows)
    identity = json.dumps([rows, rules], sort_keys=True).encode()
    key = "epoch_" + hashlib.sha256(identity).hexdigest()[:24] + "_"
    entries = read_table()
    epochs = [x["chain"]["name"] for x in entries if x.get("chain", {}).get("name", "").startswith(key)]
    alive = next((x["set"].get("elem", []) for x in entries if x.get("set", {}).get("name") == "live"), [])
    sources = sorted(set(r["ip"] for r in rows.values()))
    if len(sources) != len(rows):
        raise ValueError("ambiguous source address")
    refresh = f"add element {TABLE} live {{ " + ", ".join(sources) + " }"
    # A stopped collector leaves no active matches after the lease. An
    # expired lease, new namespace, policy edit or restart starts a new epoch.
    expected_rules = sum(line.startswith("add rule ") for line in rules)
    actual_rules = sum("rule" in item for item in entries)
    if len(epochs) != 1 or len(alive) != len(rows) or actual_rules != expected_rules:
        epoch = int(time.time())
        batch = [
            f"destroy table {TABLE}",
            f"add table {TABLE}",
            f"add set {TABLE} live {{ type ipv4_addr; flags timeout; timeout 150s; }}",
            f"add chain {TABLE} {key}{epoch}",
            f"add chain {TABLE} forward {{ type filter hook forward priority -10; policy accept; }}",
            *rules, refresh,
        ]
        call("nft", "-f", "-", data="\n".join(batch) + "\n")
        entries = read_table()
    else:
        epoch = int(epochs[0][len(key):])
        call("nft", "-f", "-", data=f"flush set {TABLE} live\n{refresh}\n")

    if sum("rule" in item for item in entries) != expected_rules:
        raise ValueError("incomplete observation rules")
    for index, name in enumerate(sorted(rows)):
        counts = [expr["counter"]["packets"] for x in entries
                  if x.get("rule", {}).get("chain") == f"run_{index}"
                  for expr in x["rule"]["expr"] if "counter" in expr]
        total, missed = counts
        for metric, value in (("new_packets_total", total), ("would_refuse_packets_total", missed),
                              ("epoch_seconds", epoch)):
            print(f'daedalus_routed_ipv4_{metric}{{name="{name}"}} {value}')


if __name__ == "__main__":
    if sys.argv[1] == "--inside":
        observe(json.load(sys.stdin))
    else:
        with open(sys.argv[1]) as stream:
            plan = json.load(stream)
        snapshot = inventory(plan)
        metrics = call("podman", "unshare", "--rootless-netns", sys.executable,
                       __file__, "--inside", data=json.dumps(snapshot))
        if inventory(plan) != snapshot:
            raise ValueError("run changed during observation")
        print(metrics, end="")
        print("daedalus_routed_ipv4_observer_up 1")
        print("daedalus_routed_ipv4_sample_seconds", int(time.time()))
