# The same ten minutes on a server (./nixos.py): what `init` writes for a new
# NixOS, with the controller, the root helper, the Apply, the guard and the
# app's own unit word for word as that host has them. Without a domain, which
# is how it begins.
#
# What is not the real host: `nixos-rebuild` and `nix` choose between two
# systems made beforehand, with and without the app, because a system is not
# built without the internet; nginx has the proxy's place, with a certificate
# no browser knows, as the proxy has without a domain; and the containers that
# the path does not need are absent.
{
  pkgs,
  lib,
  minimal,
  init,
  app,
}:
let
  address = "192.168.1.4";
  # First on the runner's path, so its `nix` answers as well.
  rebuild =
    plans:
    pkgs.symlinkJoin {
      name = "nixos-rebuild";
      paths = [
        (pkgs.writeShellScriptBin "nix" ''
          cat ${plans}/"$(${which})"
        '')
        (pkgs.writeShellScriptBin "nixos-rebuild" ''
          to=$(readlink -f /run/booted-system)
          [ "$(${which})" = without ] || to=$(readlink -f "$to/specialisation/picked")
          if [ "$1" = build ]; then echo "$to"; else exec "$to/bin/switch-to-configuration" test; fi
        '')
      ];
    };
  # What the settings ask for now.
  which = lib.getExe (
    pkgs.writeShellApplication {
      name = "which-system";
      runtimeInputs = [ pkgs.jq ];
      text = ''
        jq -r 'if .modules["${app}"].enabled then "picked" else "without" end' /etc/nixos/site/modules.json
      '';
    }
  );
  host =
    picked: plans:
    (minimal.extendModules {
      modules = [
        {
          fleet = {
            lanIp = lib.mkForce address;
            lanInterface = lib.mkForce "eth1";
            modules.${app}.enable = lib.mkForce picked;
          };
          system.build.nixos-rebuild = lib.mkForce (rebuild plans);
        }
      ];
    }).config;
  planOf = c: builtins.toJSON c.fleet.plans.${c.networking.hostName};
  # A plan does not depend on what carries it out.
  plans = pkgs.linkFarm "plans" {
    without = pkgs.writeText "without" (planOf (host false pkgs.emptyDirectory));
    picked = pkgs.writeText "picked" (planOf (host true pkgs.emptyDirectory));
  };
  without = host false plans;
  picked = host true plans;

  unit = c: n: {
    inherit (c.systemd.units.${n}) text;
    wantedBy = lib.mkForce c.systemd.units.${n}.wantedBy;
  };
  begins = [
    "daedalus-controller.service"
    "daedalus-root.socket"
    "daedalus-root@.service"
    "daedalus-apply@.service"
    "daedalus-apply-reconcile@.service"
    "daedalus-export-publish.service"
    "daedalus-registry-snapshot.service"
    "podman-rootless-ready.service"
    "state-paths.service"
  ];
  comes = [
    "daedalus-front-guard.service"
    "podman-${app}.service"
  ];
  # Where the controller finds its settings, a link per system.
  settings = "/config.toml - - - - ";
  isSettings = lib.hasInfix settings;
  settingsOf =
    c:
    let
      rule = lib.findFirst isSettings (throw "no settings") c.systemd.tmpfiles.rules;
    in
    lib.last (lib.splitString settings rule);
  settingsAt = builtins.unsafeDiscardStringContext (
    lib.removePrefix "L+ " (
      lib.head (lib.splitString " - - - - " (lib.findFirst isSettings "" without.systemd.tmpfiles.rules))
    )
  );
  user = without.fleet.operator.user;
  pages = without.fleet.webApps.daedalus.hostname;
  command =
    name:
    lib.findFirst (p: (p.name or "") == name) (throw "no ${name}") without.environment.systemPackages;
in
{
  inherit address pages user;
  apps = {
    inherit (without.fleet.appsUser) user group home;
    run = without.fleet.appsUser.runtimeDir;
  };
  state = without.fleet.machineState;
  own = "${without.fleet.stateRoot}/apps/daedalus/controller";
  machine = _: {
    networking.interfaces.eth1.ipv4.addresses = lib.mkForce [
      {
        inherit address;
        prefixLength = 24;
      }
    ];
    networking.hosts = without.networking.hosts;
    networking.firewall.allowedTCPPorts = [
      443
      7788
    ];
    users = import ../accounts.nix without;
    systemd.services.linger-users.serviceConfig.RemainAfterExit = true;
    environment.systemPackages = [
      pkgs.git
      pkgs.jq
      (command "daedalus-access-setup")
    ];
    systemd.tmpfiles.rules = lib.filter (
      r: lib.hasInfix "daedalus" r && !isSettings r
    ) without.systemd.tmpfiles.rules;
    systemd.tmpfiles.settings.controller.${settingsAt}."L+".argument = settingsOf without;
    # The one command: its files, kept in git, as the owner's.
    systemd.services.first-site = {
      wantedBy = [ "multi-user.target" ];
      before = [ "daedalus-controller.service" ];
      path = [
        pkgs.git
        init
      ];
      environment.HOME = "/home/${user}";
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        [ ! -e /etc/nixos/.git ] || exit 0
        daedalus-init files /etc/nixos --name home --address ${address} --interface eth1 \
          --owner ${user} --timezone Etc/UTC --uid 1000 \
          --machine-key age1${lib.fixedWidthString 58 "m" ""} \
          --recovery-key age1${lib.fixedWidthString 58 "r" ""}
        chown -R ${user}:users /etc/nixos
        run() { ${pkgs.util-linux}/bin/setpriv --reuid=${user} --regid=users --init-groups git -C /etc/nixos "$@"; }
        run init -q -b main
        run config user.name Alice
        run config user.email alice@example.org
        run add -A
        run commit -qm "The first settings"
      '';
    };
    systemd.units = lib.genAttrs begins (unit without);
    specialisation.picked.configuration.systemd = {
      units =
        lib.genAttrs comes (unit picked)
        // lib.genAttrs begins (n: {
          text = lib.mkForce picked.systemd.units.${n}.text;
        });
      tmpfiles.settings.controller.${settingsAt}."L+".argument = lib.mkForce (settingsOf picked);
    };
    # The proxy, which here reads the page's socket as its owner.
    services.nginx = {
      enable = true;
      inherit user;
      group = "users";
      virtualHosts.${pages} = {
        default = true;
        onlySSL = true;
        sslCertificate = "/run/nginx/cert";
        sslCertificateKey = "/run/nginx/key";
        locations."/" = {
          proxyPass = "http://unix:/run/daedalus-web/web.sock";
          extraConfig = "proxy_set_header Host $host;";
        };
      };
    };
    systemd.services.nginx.preStart = lib.mkBefore ''
      ${lib.getExe pkgs.openssl} req -x509 -nodes -newkey rsa:2048 -days 2 -subj /CN=proxy \
        -keyout /run/nginx/key -out /run/nginx/cert 2>/dev/null
    '';
  };
}
