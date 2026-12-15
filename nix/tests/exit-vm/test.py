import json
import shlex
from datetime import timedelta

machine.wait_for_unit("user@1000.service")
machine.wait_for_unit("fixture.service")


def pod(args: str) -> str:
    return machine.succeed("su - alice -c " + shlex.quote("podman " + args)).strip()


drain_cmd = "su - alice -c " + shlex.quote(drain)
machine.succeed(drain_cmd)
pod("load -i " + sample)
pod("load -i " + gluetun)
pod("load -i " + exporter)
pod("network create --subnet 10.1.1.0/24 a-local-net")
pod(
    "run -d --name peer --network a-local-net --ip 10.1.1.3 sample sh -c 'mkdir /www && cd /www && echo ok > ok && httpd -p 8081 && httpd -f -p 8080'"
)
for index, role in enumerate(("proxy", "dashboard", "monitor"), start=2):
    pod(f"network create --internal --subnet 10.1.{index}.0/24 {role}-net")
    pod(f"run -d --name {role} --network {role}-net --ip 10.1.{index}.4 sample")
pod("run -d --name reference sample")
pod("network create --internal --subnet 10.1.5.0/24 storage-net")
pod(
    "run -d --name storage --network storage-net --ip 10.1.5.3 sample sh -c 'mkdir /www && cd /www && echo storage > ok && httpd -f -p 5432'"
)
pod("network create --internal --subnet 10.1.6.0/24 bucket-net")
pod(
    "run -d --name bucket --network bucket-net --ip 10.1.6.3 sample sh -c 'mkdir /www && cd /www && echo bucket > ok && httpd -f -p 3900'"
)
direct = "exec reference wget -q -T 3 -O - http://198.51.100.1:8080/"
assert pod(direct) != "10.66.0.2"
machine.succeed("wg set vpn listen-port 51821")
pod(
    "run -d --name exit --network a-local-net:ip=10.1.1.2 "
    "--network proxy-net:ip=10.1.2.2 --network dashboard-net:ip=10.1.3.2 "
    "--network bucket-net:ip=10.1.6.2 --add-host garage:10.1.6.3 "
    "--network storage-net:ip=10.1.5.2 --add-host pg:10.1.5.3 "
    "--network monitor-net:ip=10.1.4.2 --add-host localpeer:10.1.1.3 "
    f"-v {auth}:/gluetun/auth/config.toml:ro "
    "-p 3100:3000 -p 18000:8000 -p 18001:8001 "
    "--cap-add NET_ADMIN --device /dev/net/tun "
    "-v /home/alice/wg0.conf:/gluetun/wireguard/wg0.conf:ro "
    "-e VPN_SERVICE_PROVIDER=custom -e VPN_TYPE=wireguard "
    "-e FIREWALL_INPUT_PORTS=3000,8000,8001 "
    "-e FIREWALL_OUTBOUND_SUBNETS=10.1.5.3/32,10.1.6.3/32,10.1.1.3/32,169.254.1.2/32 "
    "-e DNS_UPSTREAM_RESOLVER_TYPE=plain -e DNS_UPSTREAM_PLAIN_ADDRESSES=192.0.2.53:53 "
    "-e BLOCK_MALICIOUS=off -e DNS_BLOCK_MALICIOUS=off -e PUBLICIP_ENABLED=off -e VERSION_INFORMATION=off "
    "-e HEALTH_TARGET_ADDRESSES=198.51.100.1:8080 "
    "qmcgaw/gluetun:test"
)


def cmd(args: str) -> str:
    return "su - alice -c " + shlex.quote("podman " + args)


def blocked(args: str) -> None:
    status, _ = machine.execute("timeout 6 " + cmd(args))
    assert status in (1, 4), (args, status)


def admitted() -> None:
    machine.succeed("su - alice -c " + shlex.quote(loader))


def paths(label: str) -> None:
    assert pod("exec client wget -q -T 4 -O - http://198.51.100.1:8080/") == "10.66.0.2"
    assert pod("exec client wget -q -T 4 -O - http://garage:3900/ok") == "bucket"
    assert pod("exec client wget -q -T 4 -O - http://pg:5432/ok") == "storage"
    assert pod("exec client wget -q -T 4 -O - http://localpeer:8080/ok") == "ok"
    blocked("exec client wget -q -T 2 -O - http://localpeer:8081/ok")
    assert (
        pod(f"exec client wget -q -T 4 -O - http://{label}.fixture.example.org:8080/")
        == "10.66.0.2"
    )
    machine.succeed(
        f"grep -F 'query[A] {label}.fixture.example.org from 10.66.0.2' /run/mock/queries"
    )
    assert pod("exec proxy wget -q -T 3 -O - http://10.1.2.2:3000/ok") == "hello"
    assert json.loads(pod("exec dashboard wget -q -T 3 -O - http://exit:8000/v1/vpn/status"))["status"] == "running"
    blocked("exec proxy wget -q -T 2 -O - http://10.1.2.2:8000/v1/vpn/status")
    blocked("exec dashboard wget -q -T 2 -O - http://10.1.3.2:3000/ok")
    blocked("exec monitor wget -q -T 2 -O - http://10.1.4.2:3000/ok")
    # Old paths must remain usable while the bridge is introduced.
    for port in (5433, 3900):
        assert (
            pod(
                f"exec client wget -q -T 4 -O - http://host.containers.internal:{port}/ok"
            )
            == "storage"
        )
    assert (
        machine.succeed("curl -fsS --max-time 3 http://127.0.0.1:3100/ok").strip()
        == "hello"
    )
    assert (
        json.loads(
            machine.succeed(
                "curl -fsS --max-time 3 http://127.0.0.1:18000/v1/vpn/status"
            )
        )["status"]
        == "running"
    )
    blocked("exec peer wget -q -T 2 -O - http://10.1.1.2:3000/ok")
    assert (
        json.loads(
            pod("exec client wget -q -T 3 -O - http://127.0.0.1:8000/v1/vpn/status")
        )["status"]
        == "running"
    )
    machine.wait_until_succeeds(
        cmd(
            "exec client wget -q -T 3 -O - http://127.0.0.1:8001/metrics | grep -Fx 'gluetun_vpn_status 1'"
        ),
        timeout=timedelta(seconds=30),
    )
    assert "gluetun_vpn_status 1" in pod("exec monitor wget -q -T 3 -O - http://exit:8001/metrics")
    machine.succeed(
        "curl -fsS --max-time 3 http://127.0.0.1:18001/metrics | grep -Fx 'gluetun_vpn_status 1'"
    )


assert pod("exec peer wget -q -T 2 -O - http://10.1.1.3:8081/ok") == "ok"
machine.sleep(timedelta(seconds=3))
blocked("exec exit wget -t 1 -q -T 2 -O - http://198.51.100.1:8080/")
machine.succeed("wg set vpn listen-port 51820")
admitted()
pod(
    "run -d --name client --network container:exit sample sh -c 'mkdir -p /www && cd /www && echo hello > ok && httpd -f -p 3000'"
)
pod(
    "run -d --name metrics --network container:exit -e GLUETUN_URL=http://localhost:8000 -e EXPORTER_PORT=8001 -e EXPORTER_INTERVAL=2 ghcr.io/thecfu/gluetun-exporter:test"
)
paths("first")
machine.succeed("wg set vpn listen-port 51821")
blocked("exec client wget -q -T 3 -O - http://198.51.100.1:8080/")
blocked("exec client wget -q -T 3 -O - http://down.fixture.example.org:8080/")
assert pod(direct) != "10.66.0.2"
machine.succeed("wg set vpn listen-port 51820")
machine.wait_until_succeeds(
    cmd("exec client wget -q -T 2 -O - http://198.51.100.1:8080/"),
    timeout=timedelta(seconds=100),
)
pod("restart -t 2 metrics")
paths("recovered")
pod("stop -t 1 metrics client")
pod("restart -t 2 exit")
admitted()
pod("start client metrics")
paths("renewed")

# An old member absent from the new plan must still drain. Stopped
# containers hold the dependency until Podman actually removes them.
pod("run -d --name moved --network container:exit sample")
pod("run -d --name unrelated --network container:reference sample")
pod("rm -f -t 1 client metrics")
assert machine.execute("timeout 3 " + drain_cmd)[0] == 124
pod("stop -t 1 moved")
assert machine.execute("timeout 3 " + drain_cmd)[0] == 124
pod("rm moved")
machine.succeed("timeout 8 " + drain_cmd)
