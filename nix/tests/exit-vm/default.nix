# Local-only VPN peer. The VM generates disposable keys at boot.
{ pkgs }:
let
  exporter = pkgs.dockerTools.pullImage {
    imageName = "ghcr.io/thecfu/gluetun-exporter";
    imageDigest = "sha256:bafeabb2a9638bf6b0800c2d3d47d49c6236d879bd01eec8caea45dfca2b50c5";
    finalImageTag = "test";
    hash = "sha256-6TV5IPb09howfSmoRkeHdh8MrgXcAsvlmw7Cs1Wo8JI=";
  };
  auth = pkgs.writeText "config.toml" ''
    [[roles]]
    name = "readonly"
    routes = ["GET /v1/publicip/ip", "GET /v1/vpn/status", "GET /v1/openvpn/portforwarded", "GET /v1/portforward"]
    auth = "none"
  '';
  gluetun = pkgs.dockerTools.pullImage {
    imageName = "qmcgaw/gluetun";
    imageDigest = "sha256:63bcecbd48be2db742440f366231b5fe72e657fcbde02c7285e606e51c147cff";
    finalImageTag = "test";
    hash = "sha256-F/LX8hBZU0THV2eBsmGyKa6Hn7vjrd8TdUaZiZtyYUM=";
  };
  policy = import ../../platform/lib/exit-policy.nix { inherit pkgs; } {
    name = "exit";
    runtimeDrain = true;
    networks = {
      a-local-net = "10.1.1.2";
      proxy-net = "10.1.2.2";
      dashboard-net = "10.1.3.2";
      bucket-net = "10.1.6.2";
      storage-net = "10.1.5.2";
      monitor-net = "10.1.4.2";
    };
    inbound = [
      {
        address = "10.1.2.4";
        port = 3000;
      }
      {
        address = "10.1.3.4";
        port = 8000;
      }
      {
        address = "10.1.4.4";
        port = 8001;
      }
    ];
    outbound = [
      {
        address = "10.1.6.3";
        port = 3900;
      }
      {
        address = "10.1.5.3";
        port = 5432;
      }
      {
        address = "10.1.1.3";
        port = 8080;
      }
      {
        address = "169.254.1.2";
        port = 5433;
      }
      {
        address = "169.254.1.2";
        port = 3900;
      }
    ];
    tenants = [
      "client"
      "metrics"
    ];
  };
  sample = pkgs.dockerTools.buildImage {
    name = "sample";
    tag = "latest";
    copyToRoot = [ pkgs.busybox ];
    config.Cmd = [
      "sleep"
      "3600"
    ];
  };
  echoSource = pkgs.writeText "echo-source.py" ''
    from http.server import BaseHTTPRequestHandler, HTTPServer
    class Echo(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(self.client_address[0].encode())
    HTTPServer(("198.51.100.1", 8080), Echo).serve_forever()
  '';
in
pkgs.testers.runNixOSTest {
  name = "exit-bridge";
  nodes.machine = {
    virtualisation.memorySize = 3072;
    virtualisation.podman.enable = true;
    networking.defaultGateway = "192.168.1.254";
    networking.interfaces.lo.ipv4.addresses =
      map
        (address: {
          inherit address;
          prefixLength = 32;
        })
        [
          "192.0.2.1"
          "198.51.100.1"
        ];
    networking.firewall.allowedUDPPorts = [ 51820 ];
    networking.firewall.allowedTCPPorts = [ 8080 ];
    networking.firewall.interfaces.vpn.allowedUDPPorts = [ 53 ];
    networking.firewall.interfaces.vpn.allowedTCPPorts = [ 53 ];
    users.users.alice = {
      isNormalUser = true;
      uid = 1000;
      linger = true;
      autoSubUidGidRange = true;
    };
    environment.systemPackages = [
      pkgs.wireguard-tools
      pkgs.nftables
      pkgs.curl
    ];
    systemd.services.fixture = {
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      path = [
        pkgs.wireguard-tools
        pkgs.iproute2
        pkgs.coreutils
      ];
      script = ''
        umask 077
        mkdir -p /run/mock
        cd /run/mock
        wg genkey > server
        wg genkey > client
        ip link add vpn type wireguard
        ip addr add 10.66.0.1/24 dev vpn
        ip addr add 192.0.2.53/32 dev vpn
        wg set vpn private-key server listen-port 51820 peer "$(wg pubkey < client)" allowed-ips 10.66.0.2/32
        ip link set vpn up
        {
          echo '[Interface]'
          echo "PrivateKey = $(cat client)"
          echo 'Address = 10.66.0.2/32'
          echo '[Peer]'
          echo "PublicKey = $(wg pubkey < server)"
          echo 'AllowedIPs = 0.0.0.0/0'
          echo 'Endpoint = 192.0.2.1:51820'
        } > /home/alice/wg0.conf
        chown alice /home/alice/wg0.conf
        ${pkgs.dnsmasq}/bin/dnsmasq --log-queries --log-facility=/run/mock/queries --no-resolv --no-hosts --bind-interfaces --interface=vpn --except-interface=lo --address=/fixture.example.org/198.51.100.1 --user=nobody --group=nogroup
        mkdir /run/storage
        echo storage > /run/storage/ok
        ${pkgs.busybox}/bin/httpd -h /run/storage -p 5433
        ${pkgs.busybox}/bin/httpd -h /run/storage -p 3900
        exec ${pkgs.python3}/bin/python3 ${echoSource}
      '';
    };
  };
  testScript = ''
    drain = "${builtins.head policy.ownerService.serviceConfig.ExecStartPre.content}"
    loader = "${pkgs.lib.getExe policy.load}"
    exporter = "${exporter}"
    auth = "${auth}"
    gluetun = "${gluetun}"
    sample = "${sample}"
  ''
  + builtins.readFile ./test.py;
}
