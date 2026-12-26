# platform/parts/parts.nix: an app that is several programs. Its parts are on
# a network of the app's own, start in the order the app says, and one that
# says when it is ready is asked. The plan's runner (lib/plan/nixos.nix) fills
# `fleet.appParts` in.
#
# A part that restarts leaves the others running: the order is for a quiet
# first start, so nothing `requires` anything here.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.fleet;
  all = lib.concatMapAttrs (_: a: a.parts) cfg.appParts;
  several = lib.filterAttrs (_: a: lib.length (lib.attrNames a.parts) > 1) cfg.appParts;
  bridge = app: "parts-${app}";
  podman = config.virtualisation.podman.package;
  # Its network's addresses, always the same for one app: a rule names them
  # (../isolation.nix). Two apps at one are refused below; the site's
  # network.json or `fleet.bridgeSubnets` gives one of them another.
  usual =
    app:
    let
      hash = builtins.hashString "sha256" app;
      byte = at: lib.fromHexString (lib.substring at 2 hash);
    in
    "10.${toString (128 + lib.mod (byte 0) 64)}.${toString (byte 2)}.0/24";
  ready = lib.getExe (
    pkgs.writeShellApplication {
      name = "parts-ready";
      runtimeInputs = [
        pkgs.bash
        pkgs.coreutils
        pkgs.util-linux
        podman
      ];
      text = ''
        ANSWERS=${../../lib/plan/assets/answers.sh}
        ${builtins.readFile ./parts-ready.sh}
      '';
    }
  );
  # One part's three words for parts-ready.sh.
  asked =
    name:
    let
      r = all.${name}.ready;
    in
    [
      name
      (lib.optionalString (r != null) (toString r.port))
      (lib.optionalString (r != null) (toString r.path))
    ];
  waitFor = names: "${ready} ${lib.escapeShellArgs (lib.concatMap asked names)}";
in
{
  options.fleet.appParts = lib.mkOption {
    default = { };
    description = "The containers of each app that is only data, and what each waits for.";
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          database = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = "A part of it uses the box's database, which then joins the app's own network.";
          };
          parts = lib.mkOption {
            description = "By container.";
            type = lib.types.attrsOf (
              lib.types.submodule {
                options = {
                  dependsOn = lib.mkOption {
                    type = lib.types.listOf lib.types.str;
                    default = [ ];
                    description = "The containers of the app that answer before this one starts.";
                  };
                  ready = lib.mkOption {
                    default = null;
                    description = "When it answers. Null: as soon as it runs.";
                    type = lib.types.nullOr (
                      lib.types.submodule {
                        options = {
                          port = lib.mkOption {
                            type = lib.types.port;
                            description = "It takes a call here.";
                          };
                          path = lib.mkOption {
                            type = lib.types.nullOr lib.types.str;
                            default = null;
                            description = "And answers a GET of this well.";
                          };
                        };
                      }
                    );
                  };
                };
              }
            );
          };
        };
      }
    );
  };

  config = {
    assertions = lib.mapAttrsToList (app: _: {
      assertion =
        lib.count (s: s == cfg.bridgeSubnets.${bridge app}) (lib.attrValues cfg.bridgeSubnets) == 1;
      message = "The network of ${app}'s parts, ${
        cfg.bridgeSubnets.${bridge app}
      }, is another's too. Give it one of its own: fleet.bridgeSubnets.${bridge app}.";
    }) several;
    fleet.networkRuns = lib.mkMerge (
      lib.mapAttrsToList (
        app: a:
        lib.genAttrs (lib.attrNames a.parts ++ lib.optional a.database "pg") (_: {
          attachments = [ (bridge app) ];
        })
      ) several
    );
    fleet.bridgeSubnets = lib.mapAttrs' (
      app: _:
      lib.nameValuePair (bridge app) (lib.mkDefault (cfg.allocations.subnet (bridge app) (usual app)))
    ) several;
    systemd.services = lib.mkMerge (
      # Its last part gone, so is the network.
      lib.mapAttrsToList (app: _: {
        "podman-network-${bridge app}-net".preStop = ''
          ${podman}/bin/podman network rm ${bridge app}-net || true
        '';
      }) several
      ++ lib.mapAttrsToList (
        name: p:
        lib.optionalAttrs (p.dependsOn != [ ]) {
          "podman-${name}" = rec {
            after = map (d: "podman-${d}.service") p.dependsOn;
            wants = after;
            preStart = lib.mkOrder 900 (waitFor p.dependsOn);
          };
        }
        # A part that never answers is a failed unit. It is one the switch itself
        # starts, at first and when the part changed, so the switch waits, says
        # so and is undone. It asks again until the part does.
        // lib.optionalAttrs (p.ready != null) {
          "${name}-ready" = {
            description = "${name} answers";
            wantedBy = [
              "podman-${name}.service"
              "multi-user.target"
            ];
            restartTriggers = [ config.systemd.units."podman-${name}.service".text ];
            partOf = [ "podman-${name}.service" ];
            after = [ "podman-${name}.service" ];
            path = [ "/run/wrappers" ];
            serviceConfig = {
              Type = "oneshot";
              RemainAfterExit = true;
              User = cfg.appsUser.user;
              Group = cfg.appsUser.group;
              Environment = "XDG_RUNTIME_DIR=${cfg.appsUser.runtimeDir}";
              Restart = "on-failure";
              RestartSec = "15s";
              ExecStart = waitFor [ name ];
            };
          };
        }
      ) all
    );
  };
}
