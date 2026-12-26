# The first ten minutes of somebody with one computer (card 10.5), by a
# program: a Linux where Daedalus was just installed keeps a home of its own,
# gets an owner with a passkey in a real browser, runs an app and shows it on a
# phone. Nothing here knows this home: no domain, no account, and no internet
# but for the images and the meeting server, which `net` plays.
#
#   whole     the path, ten times from an empty disk, each with its time;
#   nixos     the same screens on a server that NixOS makes (./nixos.nix);
#   stopped   the same with something going wrong at each step, and with
#             somebody else on the network who wants the home first;
#   models    a second computer joins and allows its models: the chat of the
#             first is answered by it (card 11.11);
#   page      the documentation's "Two computers in ten minutes", every step of
#             it, read from the page's own file. A release waits for it
#             (agent/two-computers.sh).
#
# Not flake checks (no VM builds in CI). Run them by hand:
# `nix build --no-link .#vmtest-first-minutes .#vmtest-first-minutes-stopped
# .#vmtest-first-minutes-nixos .#vmtest-first-minutes-models -L`.
{
  pkgs,
  agent,
  meet,
  phone,
  init,
  minimal,
}:
let
  inherit (pkgs) lib;
  names = lib.importJSON ../../../agent/names/names.json;
  starters = (lib.importJSON ../../../agent/src/controller/home/starters.json).apps;

  # The images a new home offers, whole, by the digest it names.
  hashes = {
    stirling-pdf = "sha256-PWfaZ+F/slAAs+/Pii8wY+LEsVTPtyqB2kYrO5FfQCE=";
    metube = "sha256-cx0ke70SU0xzax6dAh2qQCnOjTFtXN9U8q666YZmcOQ=";
    myspeed = "sha256-tw3KU5fT/gQ4Q+8bLuTduweusxdeB/IgnF4Mhl8WNV0=";
    chat = "sha256-3vs5rON8yT3R0zf2CH7MnYWDO7CQ03RSG7lf5bjUSTU=";
  };
  images = map (
    { id, image, ... }:
    {
      name = lib.concatStringsSep "/" (lib.tail (lib.splitString "/" image.repository));
      dir =
        pkgs.runCommand "${id}-image"
          {
            nativeBuildInputs = [ pkgs.skopeo ];
            SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
            outputHashMode = "recursive";
            outputHash = hashes.${id};
          }
          "skopeo copy --insecure-policy --all --preserve-digests --tmpdir $TMPDIR docker://${image.repository}@${image.digest} dir:$out";
    }
  ) starters;

  # The meeting server answers by its real name, with a certificate of this test.
  certificate = pkgs.runCommand "certificate" { nativeBuildInputs = [ pkgs.openssl ]; } ''
    mkdir $out
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 \
      -subj "/CN=Test" -keyout ca.key -out $out/ca.pem
    openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
      -subj "/CN=${names.meeting}" -keyout $out/key.pem -out request.pem
    echo "subjectAltName=DNS:${names.meeting}" >extra
    openssl x509 -req -in request.pem -CA $out/ca.pem -CAkey ca.key -days 3650 \
      -extfile extra -out $out/cert.pem
  '';

  net = {
    imports = [ common ];
    virtualisation = {
      memorySize = 1024;
      diskSize = 8192;
    };
    networking.firewall.enable = false;
    services.dockerRegistry = {
      enable = true;
      listenAddress = "0.0.0.0";
    };
    systemd.services.images-are-here = {
      wantedBy = [ "multi-user.target" ];
      after = [ "docker-registry.service" ];
      wants = [ "docker-registry.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        Restart = "on-failure";
        RestartSec = "1s";
        Environment = "HOME=/root";
        ExecStart = map (
          i:
          "${lib.getExe pkgs.skopeo} copy --insecure-policy --all --preserve-digests --dest-tls-verify=false dir:${i.dir} docker://localhost:5000/${i.name}:1"
        ) images;
      };
    };
    systemd.services.meet = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = "${lib.getExe meet} ${
        pkgs.writeText "meet.json" (
          builtins.toJSON {
            listen = "127.0.0.1:8791";
            url = "https://${names.meeting}";
            homes = [ ];
            rooms_for_all = true;
            address_header = "X-Real-Ip";
          }
        )
      }";
    };
    services.nginx = {
      enable = true;
      virtualHosts.${names.meeting} = {
        onlySSL = true;
        sslCertificate = "${certificate}/cert.pem";
        sslCertificateKey = "${certificate}/key.pem";
        locations."/" = {
          proxyPass = "http://127.0.0.1:8791";
          extraConfig = ''
            proxy_set_header X-Real-Ip $remote_addr;
            proxy_read_timeout 60s;
          '';
        };
      };
    };
  };

  common =
    { nodes, ... }:
    {
      security.pki.certificateFiles = [ "${certificate}/ca.pem" ];
      networking.extraHosts = "${nodes.net.networking.primaryIPAddress} ${names.meeting}";
    };

  # An image of the internet comes from `net`.
  images-from-net =
    { nodes, ... }:
    {
      virtualisation = {
        podman.enable = true;
        containers.registries.settings.registry =
          map
            (prefix: {
              inherit prefix;
              location = "${nodes.net.networking.primaryIPAddress}:5000";
              insecure = true;
            })
            [
              "docker.io"
              "ghcr.io"
            ];
      };
    };

  # A Linux with podman and somebody's account, where Daedalus was just
  # installed: the agent finds its tools where any Linux has them.
  computer =
    { nodes, ... }:
    {
      imports = [
        common
        images-from-net
      ];
      environment.systemPackages = [
        agent
        pkgs.curl
        pkgs.socat
      ];
      users.users.ana = {
        isNormalUser = true;
        uid = 1000;
      };
      users.users.bob.isNormalUser = true;
      # The one port of a home, for its links and its lines. A plain desktop has no
      # firewall that closes it.
      networking.firewall = {
        allowedTCPPorts = [ 7788 ];
        allowedUDPPorts = [ 7788 ];
      };
      systemd.tmpfiles.rules =
        map (t: "L+ /usr/bin/${t} - - - - /run/current-system/sw/bin/${t}") [
          "bash"
          "chown"
          "mkdir"
          "nsenter"
          "setpriv"
          "test"
          "timeout"
        ]
        # What its installer writes: every default, and who installed it.
        ++ [
          "d /var/lib/${names.service} 0755 root root -"
          "f /var/lib/${names.service}/config.toml 0644 root root -"
          ''f /var/lib/${names.service}/session.json 0644 root root - {"user":"ana","uid":1000,"enabled_linger":false}''
        ];
      systemd.services.agent = {
        wantedBy = [ "multi-user.target" ];
        startLimitIntervalSec = 0;
        path = [
          "/run/wrappers"
          "/run/current-system/sw"
        ];
        serviceConfig = {
          ExecStart = "${lib.getExe' agent names.service} run";
          Restart = "always";
          RestartSec = 1;
          ProtectHome = "read-only";
          PrivateTmp = true;
        };
      };
    };

  # The computer that keeps the home, and shows its pages.
  first = {
    imports = [ computer ];
    environment.systemPackages = [ browser ];
    virtualisation = {
      memorySize = 4096;
      diskSize = 10240;
      cores = 4;
    };
  };

  # Stands in for Lemonade: no real model is in any of these tests.
  model-server = {
    networking.firewall.allowedTCPPorts = [ 13305 ];
    systemd.services.model-server = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        ExecStart = "${lib.getExe pkgs.nodejs} ${./model-server.mjs}";
        StateDirectory = "model-server";
      };
    };
  };

  browser = pkgs.writeShellApplication {
    name = "browser";
    runtimeInputs = [ pkgs.nodejs ];
    runtimeEnv = {
      PLAYWRIGHT = "${pkgs.playwright-driver}/index.js";
      FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };
    };
    text = ''
      CHROMIUM=$(echo ${pkgs.playwright-driver.browsers}/chromium-*/chrome-linux64/chrome)
      export CHROMIUM
      exec node ${./browser.mjs} "$@"
    '';
  };

  server = import ./nixos.nix {
    inherit
      pkgs
      lib
      minimal
      init
      ;
    app = "metube";
  };

  test =
    name: script: more: words:
    pkgs.testers.runNixOSTest {
      inherit name;
      skipTypeCheck = true;
      skipLint = true;
      nodes = {
        inherit net;
        desk = first;
        # Somebody else on the same network: a phone, a stranger, a second computer.
        other = {
          imports = [ computer ];
          environment.systemPackages = [ phone ];
          virtualisation.memorySize = 1024;
        };
      }
      // more;
      testScript =
        "AGENT = ${builtins.toJSON names.service}\nHOME = ${builtins.toJSON names.home}\n"
        + "APPS = ${builtins.toJSON (map (a: a.id) starters)}\n"
        + words
        + builtins.readFile ./common.py
        + builtins.readFile script;
    };
in
{
  whole = test "first-minutes" ./whole.py { } "";
  stopped = test "first-minutes-stopped" ./stopped.py { } "";
  models = test "first-minutes-models" ./models.py {
    desk = {
      imports = [
        first
        model-server
      ];
      virtualisation.memorySize = lib.mkForce 5120;
      systemd.services.model-server.wantedBy = lib.mkForce [ ];
    };
    second = {
      imports = [
        computer
        model-server
      ];
      # The least that models need.
      virtualisation = {
        memorySize = 5120;
        diskSize = 8192;
      };
    };
  } "";
  page =
    test "two-computers" ./page.py
      {
        second = {
          imports = [ computer ];
          virtualisation = {
            memorySize = 3072;
            diskSize = 10240;
            cores = 2;
          };
        };
      }
      "import json\nPAGE_OF_DOCS = json.load(open(\"${../../../website/src/data/two-computers.json}\"))\n";
  nixos =
    test "first-minutes-nixos" ./nixos.py
      {
        server = {
          imports = [
            common
            images-from-net
            server.machine
          ];
          users.users.ana.isNormalUser = true;
          environment.systemPackages = [ browser ];
          virtualisation = {
            memorySize = 6144;
            diskSize = 10240;
            cores = 4;
          };
        };
      }
      (
        "USER = ${builtins.toJSON server.user}\nPAGES = ${builtins.toJSON server.pages}\nserver_ip = \"${server.address}\"\nACCOUNT = ${builtins.toJSON server.apps}\nSTATE = ${builtins.toJSON server.state}\nOWN = ${builtins.toJSON server.own}\n"
        + builtins.readFile ../as-apps.py
        + builtins.readFile ./nixos-breakout.py
      );
}
