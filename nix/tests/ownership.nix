# Whose is each unit (lib/manifest/ownership.nix): the file that writes it.
{ lib }:
let
  at = file: value: { inherit file value; };
  option = defs: { definitionsWithLocations = defs; };
  engine = "/nix/store/x-source/nix";
  os = "/nix/store/y-source/nixos/modules/services/networking";
  runs = {
    script = "true";
  };
  starts.serviceConfig = {
    _type = "if";
    condition = true;
    content.ExecStart = "/bin/true";
  };
  services = {
    podman-web = { };
    podman-app-notes = { };
    app-notes-deploy = { };
    app-notes-task-tidy = { };
    app-db-web-bootstrap = { };
    app-db-notes-bootstrap = { };
    sso-stray-env-render = { };
    controller = { };
    resolver = { };
    sshd = { };
    "mail@" = { };
    by-hand.startAt = [ "daily" ];
  };
  out = import ../lib/manifest/ownership.nix { inherit lib; } {
    definitions = {
      web.name = "Web";
      platform-apps = { };
    };
    config = {
      fleet.apps.notes = { };
      fleet.site.moduleVault = ./fixtures/vault;
      virtualisation.oci-containers.containers = {
        web = { };
        app-notes = { };
      };
      systemd = { inherit services; };
      fleet.lanInterface = "lan0";
      networking = {
        nameservers = [ "127.0.0.1" ];
        firewall = {
          enable = true;
          allowedTCPPorts = [ 80 ];
          trustedInterfaces = [
            "lo"
            "wg0"
          ];
          extraInputRules = "";
          interfaces = {
            lan0.allowedUDPPorts = [ 53 ];
            br0.allowedTCPPortRanges = [
              {
                from = 6000;
                to = 6007;
              }
            ];
          };
        };
      };
      services = {
        openssh.enable = true;
        samba.enable = false;
        nfs.server.enable = true;
      };
    };
    options = {
      fleet = {
        appDatabases = option [ (at "${engine}/modules/web/web.nix" { web = { }; }) ];
        ssoClients = option [ (at "/etc/box/custom/clients.nix" { stray = { }; }) ];
      };
      services = {
        resolver.enable = option [ (at "${engine}/modules/web/web.nix" true) ];
        openssh.enable = option [
          (at "${os}/ssh.nix" false)
          (at "/etc/box/configuration.nix" true)
        ];
        nfs.server.enable = option [ (at "${engine}/platform/zfs.nix" true) ];
      };
      networking.nameservers = option [
        (at "/etc/box/configuration.nix" [ "127.0.0.1" ])
        (at "${engine}/modules/web/web.nix" [ "127.0.0.1" ])
      ];
      virtualisation.oci-containers.containers = option [
        (at "${engine}/modules/web/web.nix" { web.image = "web:1"; })
        (at "${engine}/modules/platform-apps/apps.nix" { app-notes.image = "notes:1"; })
        # Another module only adds to it.
        (at "${engine}/modules/platform-apps/apps.nix" { web.environment = { }; })
      ];
      systemd.sockets = option [
        (at "${engine}/stacks/daedalus/root-helper.nix" { door = { }; })
        (at "/etc/box/custom/hand.nix" { by-hand = { }; })
      ];
      systemd.timers = option [
        (at "${os}/trim.nix" { trim = { }; })
        (at "${os}/systemd.nix" { by-hand = { }; })
      ];
      systemd.services = option [
        (at "${os}/oci.nix" {
          podman-web = runs;
          podman-app-notes = runs;
        })
        (at "${engine}/modules/app-db/db.nix" { app-db-web-bootstrap = runs; })
        (at "${engine}/stacks/daedalus/controller.nix" {
          controller = starts;
          sso-stray-env-render = runs;
        })
        (at "${engine}/modules/web/web.nix" { controller.environment = { }; })
        (at "${os}/ssh.nix" {
          sshd = starts;
          resolver = starts;
        })
        (at "${engine}/platform/mail/default.nix" { "mail@" = runs; })
        (at "/etc/box/custom/hand.nix" { by-hand = runs; })
      ];
    };
  };
in
assert
  out.units == {
    podman-web = "module:web";
    podman-app-notes = "app:notes";
    app-notes-deploy = "app:notes";
    app-notes-task-tidy = "app:notes";
    app-db-web-bootstrap = "module:web";
    app-db-notes-bootstrap = "app:notes";
    # Its registry entry has no module: the generator's.
    sso-stray-env-render = "daedalus";
    controller = "daedalus";
    resolver = "module:web";
    sshd = "os";
    "mail@" = "daedalus";
    # by-hand is written outside any module: no owner.
  };
assert
  out.containers == {
    web = "module:web";
    app-notes = "app:notes";
  };
assert
  out.starters == {
    "door.socket" = "daedalus";
    "trim.timer" = "os";
  };
assert out.afterDeploy == [ "app-notes-deploy" ];
# A folder of keys no module owns is the control plane's; a file is not one.
assert
  out.keys == [
    "daedalus"
    "module:web"
  ];
assert out.names == { web = "Web"; };
# Who decides each setting; one that is off is not named.
assert
  out.settings == {
    dns = "module:web";
    ssh = "host";
    nfs = "daedalus";
  };
# Every opening, on every way in or on one; a trusted way in is open whole.
assert out.firewall.on && !out.firewall.extra;
assert
  map (d: [
    d.interface
    d.home
    d.udp
    d.from
    d.to
  ]) out.firewall.open == [
    [
      null
      false
      false
      80
      80
    ]
    [
      "br0"
      false
      false
      6000
      6007
    ]
    [
      "lan0"
      true
      true
      53
      53
    ]
    [
      "wg0"
      false
      false
      0
      65535
    ]
    [
      "wg0"
      false
      true
      0
      65535
    ]
  ];
true
