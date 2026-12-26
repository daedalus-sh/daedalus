# Whose the apps are — the account that owns every container, its images, its
# state and the secrets it reads.
#
# Two people's worth of trust, kept apart: `fleet.operator` is the person (the
# checkout, the keys, commits, sessions, `sudo`), and this is an account that
# can sign in to nothing. An app that breaks out of its container is this
# account on the host. If it were the person's, it would be the owner of the
# machine.
#
# A host names the account in one line:
#
#   fleet.appsUser.user = "daedalus-apps";
#
# and the rest is made here: no password, no shell, not in `wheel`, a group and
# a home of its own. A host that says nothing keeps its apps under the person,
# with the same owners as before. Moving one that has data is a step taken with
# the apps stopped, because every file they own changes hands.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.fleet.appsUser;
  inherit (config.fleet) operator statePaths;

  owned = by: lib.filter (p: statePaths.${p}.owner == by) (lib.attrNames statePaths);
  inTheirs = lib.filter (p: lib.any (a: lib.hasPrefix "${a}/" p) (owned "apps")) (owned "operator");
in
{
  options.fleet.appsUser = {
    user = lib.mkOption {
      type = lib.types.str;
      default = operator.user;
      defaultText = lib.literalExpression "config.fleet.operator.user";
      description = "The account every container runs under. Another name than the operator's makes that account.";
    };

    separate = lib.mkOption {
      type = lib.types.bool;
      readOnly = true;
      default = cfg.user != operator.user;
      defaultText = lib.literalExpression "config.fleet.appsUser.user != config.fleet.operator.user";
      description = "Whether the apps have an account of their own.";
    };

    # Fixed, because evaluation needs it: the runtime directory, the user
    # manager and the control groups are named after it. Outside what NixOS
    # reserves (below 400), and it never gives a new account a number a host
    # declares.
    uid = lib.mkOption {
      type = lib.types.int;
      default = if cfg.separate then 900 else operator.uid;
      defaultText = lib.literalExpression "if separate then 900 else config.fleet.operator.uid";
      description = "That account's uid, and its group's gid when it is made here. Container uid 0 maps to it.";
    };

    group = lib.mkOption {
      type = lib.types.str;
      default = if cfg.separate then cfg.user else operator.group;
      defaultText = lib.literalExpression "if separate then config.fleet.appsUser.user else config.fleet.operator.group";
      description = "Its primary group: container gid 0.";
    };

    home = lib.mkOption {
      type = lib.types.str;
      default = if cfg.separate then "/var/lib/${cfg.user}" else operator.home;
      defaultText = lib.literalExpression ''if separate then "/var/lib/''${config.fleet.appsUser.user}" else config.fleet.operator.home'';
      description = "Its home, where podman keeps the images. The apps' own files are under `fleet.stateRoot`.";
    };

    runtimeDir = lib.mkOption {
      type = lib.types.str;
      default = if cfg.separate then "/run/user/${toString cfg.uid}" else operator.runtimeDir;
      defaultText = lib.literalExpression ''"/run/user/''${toString config.fleet.appsUser.uid}"'';
      description = "Its XDG_RUNTIME_DIR, where rootless podman keeps its sockets. Exists at boot because the account lingers.";
    };

    userService = lib.mkOption {
      type = lib.types.str;
      default = if cfg.separate then "user@${toString cfg.uid}.service" else operator.userService;
      defaultText = lib.literalExpression ''"user@''${toString config.fleet.appsUser.uid}.service"'';
      description = "Its systemd user manager, which every container unit orders after.";
    };

    operatorInside = lib.mkOption {
      type = lib.types.int;
      readOnly = true;
      # A uid outside a user namespace's map is shown in it as the kernel's
      # overflow uid.
      default = if cfg.separate then 65534 else 0;
      defaultText = lib.literalExpression "if separate then 65534 else 0";
      description = ''
        The uid a container sees the operator as, on the other end of a
        socket: container root when the containers are theirs, nobody it
        knows when they are not. The directory the socket is in is what
        admits the operator alone.
      '';
    };

    shared = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      readOnly = true;
      default = {
        mode = if cfg.separate then "0640" else "0600";
        dirMode = if cfg.separate then "0750" else "0700";
      };
      defaultText = lib.literalMD "readable by the group when the apps have an account of their own, else by the owner alone";
      description = "Modes of a file of the apps' (and of its directory) that the operator's processes read too, through the apps' group: a token a container presents to the control plane.";
    };
  };

  config = lib.mkIf cfg.separate {
    assertions = [
      {
        assertion = cfg.uid != operator.uid && cfg.uid != 0;
        message = "fleet.appsUser.uid: ${toString cfg.uid} is somebody else's.";
      }
      {
        assertion =
          !(lib.hasPrefix "${operator.home}/" "${config.fleet.stateRoot}/")
          && !(lib.hasPrefix "${operator.home}/" "${cfg.home}/");
        message = "The apps have an account of their own, which cannot enter ${operator.home}: put fleet.stateRoot outside it.";
      }
      {
        # An account can put another directory in the place of one inside its own.
        assertion = inTheirs == [ ];
        message = "fleet.statePaths: the operator's ${lib.concatStringsSep ", " inTheirs} would be inside a directory of the apps'.";
      }
      {
        assertion =
          let
            its = config.users.users.${cfg.user};
          in
          !(lib.elem "wheel" its.extraGroups) && !(lib.elem cfg.user config.users.groups.wheel.members);
        message = "fleet.appsUser: ${cfg.user} must not be in wheel.";
      }
    ];

    users.users.${cfg.user} = {
      isSystemUser = true;
      description = "Runs the apps, signs in to nothing";
      inherit (cfg) uid group home;
      createHome = true;
      homeMode = "0700";
      linger = true;
    };
    environment.systemPackages = [
      (pkgs.writeShellApplication {
        name = "apps-podman";
        text = ''
          APPS_USER=${lib.escapeShellArg cfg.user}
          APPS_HOME=${lib.escapeShellArg cfg.home}
          APPS_RUNTIME_DIR=${lib.escapeShellArg cfg.runtimeDir}
          PODMAN=${lib.getExe config.virtualisation.podman.package}
          ${builtins.readFile ./assets/apps-podman.sh}
        '';
      })
    ];
    # The person reads what the apps' group may, a status file or a shared
    # token; never the other way round.
    users.users.${operator.user}.extraGroups = [ cfg.group ];
    users.groups.${cfg.group}.gid = cfg.uid;
  };
}
