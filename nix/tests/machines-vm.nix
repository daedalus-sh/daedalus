# Two kinds of machine for a VM test, as modules: a home, its controller's own
# unit as `config` (a test host) evaluates it, over empty folders; and any
# Linux with the agent.
{
  pkgs,
  config,
  agent,
}:
let
  inherit (pkgs) lib;
  real = config.systemd.services.daedalus-controller;
  inherit (config.fleet.operator) user uid;
  store = "${config.fleet.machineState}/controller";
  assets = pkgs.runCommand "assets-1" { } "mkdir $out && echo shell > $out/index.html";
in
{
  revision = baseNameOf assets;
  home = {
    virtualisation.memorySize = 2048;
    networking.firewall.enable = false;
    users = import ./accounts.nix config;
    environment = {
      systemPackages = [
        pkgs.curl
        (lib.findFirst (
          p: (p.name or "") == "daedalus-access-setup"
        ) (throw "no setup") config.environment.systemPackages)
      ];
      etc."nixos/site".source = ../../example-host/site;
    };
    systemd = {
      tmpfiles.rules = lib.filter (lib.hasInfix "daedalus") config.systemd.tmpfiles.rules;
      services = {
        state-paths = {
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
          };
          # Its line to its computers is on from the first word of a meeting
          # server; this one had it before the test, which has no internet.
          script = ''
            install -d -m 0700 -o ${user} -g users ${store} ${real.serviceConfig.WorkingDirectory}
            cd ${real.serviceConfig.WorkingDirectory}
            test -s home-line.json ||
              echo "{\"on\":true,\"address_key\":\"$(head -c 32 /dev/urandom | basenc --base64url | tr -d =)\"}" > home-line.json
            chown ${user}:users home-line.json
            # The power goes in these tests: on the disk now, as the agent writes it.
            sync home-line.json
          '';
        };
        daedalus-export-publish = {
          inherit (config.systemd.services.daedalus-export-publish) script serviceConfig;
          wantedBy = [ "multi-user.target" ];
        };
        daedalus-controller = {
          wantedBy = [ "multi-user.target" ];
          after = [
            "state-paths.service"
            "daedalus-export-publish.service"
            "user@${toString uid}.service"
          ];
          wants = [ "state-paths.service" ];
          environment = removeAttrs real.environment [
            "PATH"
            "LOCALE_ARCHIVE"
            "TZDIR"
          ];
          serviceConfig = real.serviceConfig // {
            Environment = map (
              v: if lib.hasPrefix "DAEDALUS_WEB_ASSETS=" v then "DAEDALUS_WEB_ASSETS=${assets}" else v
            ) real.serviceConfig.Environment;
          };
          unitConfig = { inherit (real.unitConfig) StartLimitBurst StartLimitIntervalSec; };
        };
      };
    };
  };
  computer = {
    virtualisation = {
      memorySize = 3072;
      diskSize = 8192;
      cores = 2;
      podman.enable = true;
    };
    networking.firewall.enable = false;
    environment.systemPackages = [
      agent
      pkgs.curl
    ];
    systemd = {
      # The agent finds its tools where a plain Linux has them, and so does
      # what it starts for the apps' user.
      tmpfiles.rules =
        map (t: "L+ /usr/bin/${t} - - - - /run/current-system/sw/bin/${t}") [
          "bash"
          "chown"
          "mkdir"
          "nsenter"
          "setpriv"
          "test"
          "timeout"
        ]
        # The file its installer writes; empty is every default.
        ++ [
          "d /var/lib/daedalus-agent 0755 root root -"
          "f /var/lib/daedalus-agent/config.toml 0600 root root -"
        ];
      services.agent = {
        wantedBy = [ "multi-user.target" ];
        path = [
          "/run/wrappers"
          "/run/current-system/sw"
        ];
        serviceConfig = {
          ExecStart = "${lib.getExe' agent "daedalus-agent"} run";
          Restart = "always";
          ProtectHome = "read-only";
          PrivateTmp = true;
        };
      };
    };
  };
}
