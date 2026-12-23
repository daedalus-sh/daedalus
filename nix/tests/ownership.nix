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
    by-hand = { };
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
    };
    options = {
      fleet = {
        appDatabases = option [ (at "${engine}/modules/web/web.nix" { web = { }; }) ];
        ssoClients = option [ (at "/etc/box/custom/clients.nix" { stray = { }; }) ];
      };
      services.resolver.enable = option [ (at "${engine}/modules/web/web.nix" true) ];
      virtualisation.oci-containers.containers = option [
        (at "${engine}/modules/web/web.nix" { web.image = "web:1"; })
        (at "${engine}/modules/platform-apps/apps.nix" { app-notes.image = "notes:1"; })
        # Another module only adds to it.
        (at "${engine}/modules/platform-apps/apps.nix" { web.environment = { }; })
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
assert out.afterDeploy == [ "app-notes-deploy" ];
# A folder of keys no module owns is the control plane's; a file is not one.
assert
  out.keys == [
    "daedalus"
    "module:web"
  ];
assert out.names == { web = "Web"; };
true
