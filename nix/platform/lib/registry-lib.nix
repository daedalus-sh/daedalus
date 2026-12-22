# The ONE mapper from a registry entry to a `fleet.apps.<name>` value.
#
# modules/apps/declarations.nix reads every app in site/apps.json through it
# (fleet.registry.file); checks.example-host in flake.nix maps every entry of the
# example host's site/apps.json through it too. The mapping lives here, once, next to the list of
# schema versions it understands.
#
# A `*-lib.nix` file: never listed in a module import list (same
# convention as its neighbour gluetun-lib.nix), imported by path. It is pure
# JSON→attrset: no config reads.
#
# NOT in here: `environmentFiles`. Operator secrets are keyed by the presence
# of a tracked `site/vault/apps/<name>-env.sops` and resolve through
# `config.sops.secrets` — a config read. declarations.nix layers that on.

{ lib }:

{
  # Kept in lockstep with the writer (agent/controller-core/src/render/
  # registry.rs, this same repository): ONE version, not a
  # range. Writer and reader ship in one engine rev, so a version flip is one
  # commit (writer + reader + example-host/site/apps.json), never a
  # migration window. The day a writer can run ahead of its reader this
  # becomes a RANGE. A list only so the assertion message can print it.
  #
  # v2 added `deploy: { enable }` per entry — the freeze switch.
  acceptedSchemaVersions = [ 2 ];

  # JSON → the `fleet.apps.<name>` submodule. Every field is emitted
  # unconditionally where the option's default matches the exported value, so
  # the mapping stays uniform; only genuinely optional shapes (image override,
  # egress, auth paths) are conditional, because setting them to null is not
  # the same as leaving them unset.
  mkApp =
    a:
    {
      inherit (a) stage;

      postgres.enable = a.postgres;
      # `or` like `mail` below: an apps.json written before the field still
      # evaluates.
      objectStorage.enable = a.objectStorage or false;
      litellm.enable = a.litellm;
      prometheus.enable = a.prometheus;
      # `or` like `resources` below: an apps.json written before the field
      # still evaluates.
      mail.enable = a.mail or false;

      auth = {
        inherit (a.auth) mode;
      }
      // lib.optionalAttrs (a.auth.healthPath or null != null) {
        inherit (a.auth) healthPath;
      }
      // lib.optionalAttrs (a.auth.allowedGroups or null != null) {
        inherit (a.auth) allowedGroups;
      }
      // lib.optionalAttrs (a.auth.bypassRule or null != null) {
        authBypassRule = a.auth.bypassRule;
      }
      // lib.optionalAttrs (a.auth.isolated or false) {
        inherit (a.auth) isolated;
      };

      presentation = {
        inherit (a.presentation) description;
      };

      # cgroup caps. Read with `or` defaults so an apps.json predating this
      # field still evaluates — the file is under git and a revert of it alone
      # is a legitimate recovery move.
      resources = {
        cpus = a.resources.cpus or null;
        memoryMb = a.resources.memoryMb or null;
        pids = a.resources.pids or null;
      };

      # Scheduled tasks. Same `or` default as `resources`, for the same
      # reason: an apps.json predating the field still evaluates, and a
      # revert of that file alone stays a legitimate recovery move. The
      # per-field shapes (id charset, unique ids, non-empty command,
      # positive timeout) are asserted in apps.nix, where the message can
      # name the app; `timeoutSec` is left to the option's own default when
      # the entry omits it.
      tasks = a.tasks or [ ];

      # `env` is a LIST of {key, value, note} rather than an attrset: the note is
      # the reason a flag is set the way it is, and would otherwise be lost in
      # the round-trip through the database. daedalus renders it next to the
      # value; nix only needs the pair.
      env = lib.listToAttrs (map (e: lib.nameValuePair e.key e.value) a.env);
    }
    // lib.optionalAttrs (a ? deploy) {
      deploy.enable = a.deploy.enable or true;
    }
    // lib.optionalAttrs (a.hostname or null != null) {
      inherit (a) hostname;
    }
    // lib.optionalAttrs (a.image != null) {
      inherit (a) image;
    }
    // lib.optionalAttrs (a.egress != null) {
      egress = {
        inherit (a.egress) container hostPort;
      };
    };
}
