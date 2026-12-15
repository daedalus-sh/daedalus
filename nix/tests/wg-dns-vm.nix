# Fresh install in a disposable VM. No production routes or credentials.
{ pkgs }:
let
  image = pkgs.dockerTools.pullImage {
    imageName = "ghcr.io/wg-easy/wg-easy";
    imageDigest = "sha256:071f79a639e9361123a5e57733107320207b844ddbbd92dfa6962f541fe8aac8";
    finalImageTag = "test";
    hash = "sha256-pNH5hGZg/kFgiE/gqj8jyqtWHvL6Z2iXMYt25Fh2ACA=";
  };
  dns = ../modules/wg-easy/client-dns.sh;
in
pkgs.testers.runNixOSTest {
  name = "wg-client-dns";
  nodes.machine = {
    virtualisation.memorySize = 2048;
    virtualisation.podman.enable = true;
    boot.kernelModules = [
      "wireguard"
      "nf_nat"
      "nft_chain_nat"
    ];
    environment.systemPackages = [
      pkgs.wireguard-tools
      pkgs.openssl
      pkgs.dig
      pkgs.dnsmasq
    ];
    networking.interfaces.lo.ipv4.addresses = [
      {
        address = "192.0.2.53";
        prefixLength = 32;
      }
    ];
    networking.firewall.allowedUDPPorts = [ 53 ];
    networking.firewall.allowedTCPPorts = [ 53 ];
  };
  testScript = ''
    machine.wait_for_unit("multi-user.target")
    machine.succeed("dnsmasq --no-hosts --no-resolv --bind-interfaces --listen-address=192.0.2.53 --address=/fixture.example.org/198.51.100.7 --user=nobody --group=nogroup")
    machine.succeed("podman load -i ${image}")
    machine.succeed("mkdir /run/alternatives; for t in iptables ip6tables; do ln -s /usr/sbin/$t-nft /run/alternatives/$t; done")
    machine.succeed("podman run -d --name wg-easy --cap-add NET_ADMIN --cap-add NET_RAW --sysctl net.ipv4.ip_forward=1 --sysctl net.ipv4.conf.all.src_valid_mark=1 -v /run/alternatives:/etc/alternatives:ro -e INIT_ENABLED=true -e INIT_HOST=vpn.example.org -e INIT_PORT=51820 -e INIT_DNS=10.8.0.1 -e INIT_USERNAME=alice -e INIT_PASSWORD=$(openssl rand -hex 24) -e DISABLE_IPV6=true ghcr.io/wg-easy/wg-easy:test")
    wg = "podman exec wg-easy "
    setup = "podman exec -i wg-easy sh -s -- 10.8.0.1 192.0.2.53 < ${dns}"
    machine.wait_until_succeeds(wg + "wg show wg0 public-key >/dev/null", timeout=60)
    machine.fail(wg + "iptables-nft -t nat -S PREROUTING | grep 'dport 53 '")
    machine.succeed(setup)
    machine.succeed(setup)
    table = wg + "iptables-nft -t nat -S PREROUTING"
    before = machine.succeed(table)
    machine.fail(setup.replace("192.0.2.53", "192.0.2.54"))
    assert machine.succeed(table) == before, "conflict changed existing rules"
    machine.succeed(wg + "iptables-nft -t nat -D PREROUTING -d 10.8.0.1/32 -i wg0 -p tcp -m tcp --dport 53 -j DNAT --to-destination 192.0.2.53:53")
    machine.succeed(setup)
    assert machine.succeed(table) == before, "did not restore missing TCP rule"
    machine.succeed(wg + "iptables-nft -t nat -S PREROUTING | grep -c 'dport 53 ' | grep -x 2")
    machine.succeed("umask 077; wg genkey >/run/client; ip link add client type wireguard; ip address add 10.8.0.2/24 dev client; ip link set client up")
    machine.succeed(wg + "wg set wg0 peer $(wg pubkey </run/client) allowed-ips 10.8.0.2/32")
    machine.succeed("wg set client private-key /run/client peer $(podman exec wg-easy wg show wg0 public-key) allowed-ips 10.8.0.1/32 endpoint $(podman inspect -f '{{.NetworkSettings.IPAddress}}' wg-easy):51820")
    for attempt in range(2):
        for protocol in ["+notcp", "+tcp"]:
            machine.succeed("dig +time=3 +tries=2 +short " + protocol + " @10.8.0.1 fixture.example.org | grep -Fx 198.51.100.7")
        if attempt == 0:
            machine.succeed("ip link set client down; ip link set client up")
  '';
}
