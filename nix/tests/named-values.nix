# A value with a secret in it (lib/plan/assets/named-values.sh): the script run
# in the sandbox (named-values.sh), and a real host's app that asks for some.
# Building its start's script is when shellcheck reads it. No secret and no
# value it is part of is on a command line or in the store: the unit names
# files alone.
{ pkgs, host }:
let
  inherit (pkgs) lib;
  ryot = host.config.fleet.moduleDefinitions.ryot;
  # Ryot, as a file of its own that names these would have it.
  extended = host.extendModules {
    modules = [
      {
        fleet.moduleDefinitions = lib.mkForce (
          host.config.fleet.moduleDefinitions
          // {
            ryot = ryot // {
              secrets = {
                inherit (ryot.secrets) admin;
              };
              resources.keys = {
                text = "admin: \"@secret.admin@\"\n";
                target = "/keys.yml";
              };
              runs.ryot = ryot.runs.ryot // {
                environment = {
                  CACHE = "redis://:@need.database.password@@cache";
                  TRUSTED = "@home.proxy@,::1";
                };
                secrets = [ ];
                mounts = [ "keys" ];
              };
            };
          }
        );
      }
    ];
  };
  changed = extended.config;
  unit = changed.systemd.services.podman-ryot;
  container = changed.virtualisation.oci-containers.containers.ryot;
  starts = lib.splitString "\n" unit.preStart;
  script = lib.elemAt starts 1;
in
# The secret that is made comes first, then the values it is part of.
assert lib.hasSuffix "/bin/ryot-admin-is-here" (lib.head starts);
assert lib.hasSuffix "/bin/ryot-values" script;
assert unit.serviceConfig.User == host.config.fleet.appsUser.user;
assert unit.serviceConfig.RuntimeDirectory == "ryot";
assert unit.unitConfig.StartLimitIntervalSec == 0;
assert lib.last container.environmentFiles == "/run/ryot/values/env";
assert lib.elem "/run/ryot/values/file-keys:/keys.yml:ro" container.volumes;
assert !(container.environment ? CACHE);
assert container.environment.TRUSTED == "${changed.fleet.bridgeSubnets.traefik},::1";
# Named or handed, its database is its database.
assert lib.elem "ryot" changed.fleet.appDatabases.ryot.consumers;
# An app that names no secret has nothing of this.
assert !(lib.hasInfix "-values" (host.config.systemd.services.podman-ryot.preStart or ""));
pkgs.runCommand "named-values" { } ''
  grep -qF "secret database ${changed.fleet.appDatabases.ryot.envFile} POSTGRES_PASSWORD" ${script}
  bash ${./named-values.sh} ${../lib/plan/assets/named-values.sh}
  touch $out
''
