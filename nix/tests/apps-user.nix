# Whose the apps are (platform/apps-user.nix) on the host `init` writes: every
# container, its files and its secrets belong to an account that signs in to
# nothing, and a host that names none keeps them under the person. What an app
# that got out reaches is proven in a VM (first-minutes/nixos-breakout.py).
{ lib, host }:
let
  # A rendered secret with no owner is root's.
  users =
    c:
    lib.unique (
      lib.mapAttrsToList (_: x: x.podman.user) c.virtualisation.oci-containers.containers
      ++ lib.remove null (lib.mapAttrsToList (_: t: t.owner) c.sops.templates)
    );
  inherit (host) config;
  inherit (config.fleet) operator appsUser;
  its = config.users.users.${appsUser.user};

  together =
    (host.extendModules {
      modules = [
        (
          { config, ... }:
          {
            fleet.appsUser.user = lib.mkForce config.fleet.operator.user;
          }
        )
      ];
    }).config;
in
assert appsUser.separate && appsUser.user != operator.user;
assert users config == [ appsUser.user ];
assert its.isSystemUser && !its.isNormalUser;
assert its.shell.shellPath == "/bin/nologin";
assert its.extraGroups == [ ] && its.group == appsUser.group;
assert its.hashedPassword == null && its.password == null && its.initialPassword == null;
assert its.openssh.authorizedKeys.keys == [ ] && its.openssh.authorizedKeys.keyFiles == [ ];
assert its.uid != config.users.users.${operator.user}.uid;
assert !(lib.hasPrefix "${operator.home}/" "${config.fleet.stateRoot}/");

assert !together.fleet.appsUser.separate;
assert users together == [ operator.user ];
assert !(together.users.users ? ${appsUser.user});
true
