# Run locally with nix build .#vmtest-fence. The VM supplies every endpoint,
# including a TEST-NET address for the internet path. No outside traffic.
{ pkgs }:
let
  inherit (pkgs) lib;
  inherit (import ../../platform/lib/fleet-lib.nix { inherit lib; }) containerServiceConfig;
  owner = (import ../../platform/lib/fence.nix { inherit pkgs; }).mkOwner {
    name = "guard";
    tenants = [ "client" ];
    policy.members = [
      {
        uid = 101;
        peers = [
          {
            address = {
              bridge = "db-net";
              field = "gateway";
            };
            port = 8080;
          }
          {
            address = {
              bridge = "db-net";
              field = "subnet";
            };
            port = 5432;
          }
        ];
        internet = true;
      }
      { uid = 102; }
    ];
  };
  client = pkgs.dockerTools.buildImage {
    name = "client";
    tag = "latest";
    copyToRoot = [ pkgs.busybox ];
    config.Cmd = [
      "sleep"
      "3600"
    ];
  };
  base = {
    path = [ "/run/wrappers" ];
    after = [ "user@1000.service" ];
    wants = [ "user@1000.service" ];
    serviceConfig = containerServiceConfig // {
      RestartSec = lib.mkForce "2s";
    };
  };
in
pkgs.testers.runNixOSTest {
  name = "network-fence";
  nodes.machine = {
    virtualisation.memorySize = 2048;
    virtualisation.podman.enable = true;
    users.users.alice = {
      isNormalUser = true;
      uid = 1000;
      linger = true;
      autoSubUidGidRange = true;
    };
    environment.systemPackages = [
      pkgs.nftables
      pkgs.curl
    ];
    virtualisation.oci-containers = {
      backend = "podman";
      containers.guard = owner.container // {
        extraOptions = owner.container.extraOptions ++ [ "--network=none" ];
        podman.user = "alice";
      };
      containers.client = {
        image = "client:latest";
        imageFile = client;
        podman.user = "alice";
        dependsOn = [ "guard" ];
        extraOptions = [ "--network=container:guard" ];
      };
    };
    systemd.services.podman-guard = lib.mkMerge [
      base
      owner.ownerService
      {
        serviceConfig.ExecStartPost = lib.mkBefore [ "${pkgs.coreutils}/bin/test -e /run/policy-ready" ];
      }
    ];
    systemd.services.podman-client = lib.mkMerge [
      base
      owner.tenantService
    ];
    systemd.services.fixture = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${pkgs.python3}/bin/python -m http.server 8080 --bind 0.0.0.0";
    };
    networking.firewall.allowedTCPPorts = [ 8080 ];
  };
  testScript = ''
    machine.wait_for_unit("multi-user.target")
    machine.wait_for_unit("fixture.service")
    pod = "su - alice -c 'podman "
    machine.fail("systemctl is-active podman-client")
    machine.fail(pod + "container exists client'")
    machine.succeed(pod + "network create --subnet 10.1.1.0/24 db-net'")
    machine.succeed("touch /run/policy-ready")
    machine.succeed("systemctl reset-failed podman-guard podman-client")
    machine.succeed("systemctl restart podman-guard")
    machine.wait_for_unit("podman-client.service", timeout=60)

    def run_checks():
        pid = machine.succeed(pod + "inspect --format \"{{.State.Pid}}\" guard'").strip()
        inside = f"nsenter -t {pid} -n "
        machine.succeed(inside + "nft list table inet daedalus_fence")
        machine.fail(pod + "exec -u 101 client wget -T 2 -O /dev/null http://10.1.1.1:8080/'")
        machine.succeed(f"ip link add fixture type veth peer name testpeer netns {pid}")
        machine.succeed("ip link set fixture up")
        for ip in ["10.1.1.1/24", "10.1.1.3/32", "192.0.2.1/32"]:
            machine.succeed(f"ip addr add {ip} dev fixture")
        machine.succeed(inside + "ip link set dev testpeer up")
        machine.succeed(inside + "ip addr add 10.1.1.2/24 dev testpeer")
        machine.succeed(inside + "ip route add default via 10.1.1.1")
        machine.succeed("curl -fsS http://10.1.1.3:8080/ >/dev/null")
        def request(uid, ip):
            return pod + f"exec -u {uid} client wget -T 3 -O /dev/null http://{ip}:8080/'"
        machine.succeed(request(101, "10.1.1.1"))
        machine.succeed(request(101, "192.0.2.1"))
        machine.fail(request(101, "10.1.1.3"))
        machine.fail(request(102, "10.1.1.1"))
        machine.fail(request(102, "192.0.2.1"))
        machine.succeed("ip link delete fixture")

    run_checks()
    previous = machine.succeed(pod + "ps --filter name=client -q'").strip()
    machine.succeed("systemctl restart podman-guard")
    machine.wait_for_unit("podman-client.service", timeout=60)
    assert previous and previous != machine.succeed(pod + "ps --filter name=client -q'").strip()
    run_checks()
    previous = machine.succeed(pod + "ps --filter name=client -q'").strip()
    machine.succeed(pod + "kill guard'")
    machine.wait_until_succeeds(pod + "ps --filter name=client -q' | grep -vx " + previous, timeout=60)
    machine.wait_for_unit("podman-client.service", timeout=60)
    run_checks()
  '';
}
