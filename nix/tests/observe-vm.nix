{ pkgs }:
let
  image = pkgs.dockerTools.buildImage {
    name = "sample";
    tag = "latest";
    copyToRoot = [ pkgs.busybox ];
    config.Cmd = [
      "sleep"
      "3600"
    ];
  };
  observer = import ../platform/lib/observe.nix {
    inherit pkgs;
    plan.worker = {
      network = "source-net";
      destinations.api = {
        address = "192.0.2.1";
        protocol = "tcp";
        port = 8080;
      };
    };
  };
in
pkgs.testers.runNixOSTest {
  name = "observe-routed";
  nodes.machine = {
    virtualisation.memorySize = 2048;
    # TEST-NET stands in for an internet destination, inside the VM.
    networking.interfaces.lo.ipv4.addresses = [
      {
        address = "192.0.2.1";
        prefixLength = 32;
      }
    ];
    networking.firewall.allowedTCPPorts = [
      8080
      8081
    ];
    systemd.services.web = {
      wantedBy = [ "multi-user.target" ];
      script = ''
        mkdir -p /run/web
        cd /run/web
        echo ok >ok
        ${pkgs.busybox}/bin/httpd -p 8080
        exec ${pkgs.busybox}/bin/httpd -f -p 8081
      '';
    };
    networking.defaultGateway = "192.168.1.254";
    virtualisation.podman.enable = true;
    users.users.alice = {
      isNormalUser = true;
      uid = 1000;
      linger = true;
      autoSubUidGidRange = true;
    };
    environment.systemPackages = [
      pkgs.nftables
      observer
    ];
  };
  testScript = ''
    machine.wait_for_unit("user@1000.service")
    def run(command):
        return machine.succeed("su - alice -c '" + command + "'")
    def sample():
        output = run("observe-routed-ipv4")
        assert "observer_up 1" in output
        return [int(line.split()[-1]) for line in output.splitlines() if "worker" in line]
    run("podman load -i ${image}")
    run("podman network create --subnet 10.1.1.0/24 source-net")
    run("podman run -d --name worker --network source-net sample")
    def server(name, network, address):
        run(f'podman run -d --name {name} --network {network} --ip {address} sample sh -c "mkdir -p /www && echo ok >/www/ok && cd /www && httpd -p 8080 && httpd -f -p 8081"')
    server("local", "source-net", "10.1.1.9")
    def get(ip, port):
        run(f"podman exec worker wget -q -T 3 -O /dev/null http://{ip}:{port}/ok")
    machine.wait_for_unit("web.service")
    get("192.0.2.1", 8080)
    first = sample()
    assert first[:2] == [0,0], first
    get("10.1.1.9", 8080)
    assert sample() == first
    get("192.0.2.1", 8080)
    allowed = sample()
    assert allowed[0] > 0 and allowed[1] == 0 and allowed[2] == first[2], allowed
    get("192.0.2.1", 8081)
    missed = sample()
    assert missed[1] > 0 and missed[2] == first[2], missed
    run("sleep 1 && podman restart -t 1 worker")
    reset = sample()
    assert reset[:2] == [0,0] and reset[2] > missed[2], reset
    run("sleep 1 && podman unshare --rootless-netns nft flush set ip daedalus_observe live")
    resumed = sample()
    assert resumed[2] > reset[2]
    run("sleep 1 && podman unshare --rootless-netns nft flush chain ip daedalus_observe forward")
    assert sample()[2] > resumed[2]
    run("podman stop -t 1 worker")
    machine.fail("su - alice -c observe-routed-ipv4")
  '';
}
