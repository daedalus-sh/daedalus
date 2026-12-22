# Run the command in README.md from the engine root with the pinned package set.
# Disposable engine upgrade and rollback. A manual VM proof, never a CI build.
{ pkgs }:
let
  inherit (pkgs) lib;
  agent = pkgs.callPackage ../../pkgs/daedalus-agent.nix { };
  session = agent.overrideAttrs (old: {
    pname = "engine-vm-session";
    postPatch = (old.postPatch or "") + ''
      mkdir -p store/src/bin
      cp ${./session.rs} store/src/bin/engine-vm-session.rs
    '';
    cargoBuildFeatures = [ ];
    cargoBuildFlags = [
      "-p"
      "daedalus-store"
      "--bin"
      "engine-vm-session"
    ];
    meta = {
      mainProgram = "engine-vm-session";
    };
  });
  operator = {
    uid = 1234;
    user = "fixture";
    home = "/home/fixture";
    group = "users";
    gitName = "VM operator";
    gitEmail = "vm@example.org";
  };
  controller = (pkgs.formats.toml { }).generate "controller.toml" {
    mode = "controller";
    data_dir = "/var/lib/engine-vm";
    telemetry = "minimal";
    controller = {
      api_socket = "/run/daedalus-controller/api.sock";
      root_socket = "/run/daedalus-root/root.sock";
      listen = "127.0.0.1:43991";
      updates.verbs_dir = "/var/lib/daedalus-verbs";
    };
  };
  assets = pkgs.runCommand "vm-web" { } ''
    mkdir -p "$out"
    echo ready > "$out/index.html"
  '';
  fleet = {
    inherit operator;
    modules.daedalus.enable = true;
    modules.monitoring.enable = false;
    daedalus = {
      claudeCheckOnly = false;
      privateWeb = true;
    };
    config.repo = "/srv/fixture";
    site.path = "/srv/fixture/site";
    mail.sender = operator.gitEmail;
    apps.daedalus = {
      hostname = "controller.example.org";
      auth.healthPath = "/health";
    };
    lanIp = "127.0.0.1";
    rebuildLock = "/run/lock/fixture.lock";
    upgradeGuard.package = pkgs.writeShellScriptBin "fleet-switch-guard" ''
      test "$(</run/vm-case)" != 5
    '';
  };
  rebuild = pkgs.writeShellScriptBin "nixos-rebuild" ''
    export PATH="/run/current-system/sw/bin:$PATH"
    ${builtins.readFile ./rebuild.sh}
  '';
  setup = pkgs.writeShellScriptBin "vm-setup" ''
    exec ${pkgs.bash}/bin/bash ${./setup.sh} ${../../../agent/updates/src/site-files.json}
  '';
  launch = pkgs.writeShellScript "controller" ''
    if [ -n "''${VM_CANDIDATE-}" ]; then
      ${pkgs.jq}/bin/jq -e '.version==2 and .annotations=={}' /srv/fixture/site/dispatch.json >/dev/null || exit 1
      case "$(</run/vm-case)" in
        1) echo "candidate failure 1, deny store"; export DAEDALUS_CONTROLLER_STORE=/root/denied.sqlite ;;
        2) export DAEDALUS_ENGINE_READY=/run/daedalus-controller/withheld ;;
        3) echo "candidate failure 3, deny startup"; export DAEDALUS_AGENT_DATA_DIR=/root/denied ;;
      esac
    elif [ -e /srv/fixture/site/dispatch.json ]; then
      ${pkgs.jq}/bin/jq -e '.version==1 and (has("annotations")|not)' /srv/fixture/site/dispatch.json >/dev/null || exit 1
    fi
    exec ${lib.getExe agent} run
  '';
  command = pkgs.writeShellScriptBin "vm-call" ''
    exec ${pkgs.python3}/bin/python3 ${./call.py} "$@"
  '';
in
pkgs.testers.runNixOSTest {
  name = "engine-update-vm";
  nodes.machine = { config, lib, ... }: {
    imports = [
      ../../stacks/daedalus/root-helper.nix
      (
        {
          config,
          lib,
          pkgs,
          ...
        }:
        import ../../stacks/daedalus/engine-update.nix {
          inherit lib;
          # Retain the production probe count and shorten just its interval.
          pkgs = pkgs // {
            writeShellApplication =
              args:
              pkgs.writeShellApplication (
                args
                // lib.optionalAttrs (args.name == "daedalus-engine-update") {
                  text =
                    lib.replaceStrings [ "PROBE_DELAY=5" "SWITCH_DELAY=20" ] [ "PROBE_DELAY=0.04" "SWITCH_DELAY=0.2" ]
                      args.text;
                }
              );
          };
          config = config // {
            system = config.system // {
              build = config.system.build // {
                nixos-rebuild = rebuild;
              };
            };
          };
        }
      )
      (_: {
        options.fleet = {
          # One option each: `rootVerbs`, which root-helper.nix declares, is
          # defined where `privateWeb` says.
          daedalus = lib.genAttrs (builtins.attrNames fleet.daedalus) (
            _: lib.mkOption { type = lib.types.raw; }
          );
          monitoredJobs = lib.mkOption { type = lib.types.attrs; };
        }
        // lib.genAttrs (lib.remove "daedalus" (builtins.attrNames fleet)) (
          _: lib.mkOption { type = lib.types.raw; }
        );
      })
    ];
    inherit fleet;
    networking.hosts."127.0.0.1" = [ "controller.example.org" ];
    users.users.fixture = {
      inherit (operator) uid home group;
      isNormalUser = true;
    };
    virtualisation = {
      memorySize = 2400;
      diskSize = 4096;
      writableStore = true;
    };
    nix.settings = {
      experimental-features = [
        "nix-command"
        "flakes"
      ];
      substituters = lib.mkForce [ ];
      flake-registry = "";
    };
    environment.systemPackages = [
      pkgs.git
      pkgs.jq
      command
      session
      setup
    ];
    systemd.tmpfiles.rules = [
      "d /run/daedalus-controller 0700 fixture users -"
      "d /run/daedalus-workspaces 0755 fixture users -"
      "d /var/lib/daedalus-verbs 0755 root root -"
      "d /var/lib/daedalus-verbs/maintenance 0700 root root -"
      "d /var/lib/engine-vm 0700 fixture users -"
      "d /srv/fixture 0755 fixture users -"
      "L+ /var/lib/engine-vm/config.toml - - - - ${controller}"
    ];
    specialisation.candidate.configuration.systemd.services.daedalus-controller.environment.VM_CANDIDATE =
      "1";
    systemd.services."daedalus-engine-update@".environment.CURL_CA_BUNDLE = "/run/vm-health/cert";
    systemd.services.vm-health = {
      wantedBy = [ "multi-user.target" ];
      preStart = ''
        ${pkgs.openssl}/bin/openssl req -x509 -nodes -newkey rsa:2048 -subj /CN=controller.example.org \
          -addext subjectAltName=DNS:controller.example.org -days 1 \
          -keyout /run/vm-health/key -out /run/vm-health/cert 2>/dev/null
      '';
      serviceConfig = {
        RuntimeDirectory = "vm-health";
        ExecStart = "${pkgs.python3}/bin/python3 ${./server.py}";
      };
    };
    systemd.services.daedalus-controller = {
      wantedBy = [ "multi-user.target" ];
      environment = {
        DAEDALUS_AGENT_DATA_DIR = "/var/lib/engine-vm";
        DAEDALUS_CONTROLLER_STORE = "/var/lib/engine-vm/core.sqlite";
        DAEDALUS_UPDATES_REQUIRE_STORE = "1";
        DAEDALUS_ENGINE_READY = "/run/daedalus-controller/engine-ready";
        DAEDALUS_EDGE_UID = toString operator.uid;
        DAEDALUS_WEB_HOST = fleet.apps.daedalus.hostname;
        DAEDALUS_WEB_CSP = "default-src 'self'";
        DAEDALUS_WEB_SOCKET = "/run/daedalus-controller/web.sock";
        DAEDALUS_WEB_ASSETS = assets;
        DAEDALUS_WEB_LEGACY = "/run/daedalus-controller/unused.sock";
      };
      serviceConfig = {
        User = operator.user;
        Group = operator.group;
        ExecStart = launch;
        Restart = "no";
      };
    };
  };
  testScript = builtins.readFile ./driver.py;
}
