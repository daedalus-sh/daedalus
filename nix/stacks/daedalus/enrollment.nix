# enrollment — the box's own authority over which machines and phones join
# (agent/src/controller/authority.rs, agent/store/src/ownership). Part of the
# daedalus stack, on whenever it is; its siblings enrollment-vpn.nix and
# enrollment-discovery.nix come with the tunnel and with the LAN's DNS.
#
# Three parts must agree before the controller lets anyone in:
#
#   record    /var/lib/daedalus-enrollment/authority/record, root's and
#             world-readable: which site this is and its recovery generation;
#   witness   /var/lib/daedalus-enrollment-witness, the operator's alone: a
#             stamp renewed with every grant and withdrawal;
#   store     the enrollment tables and the same stamp in the controller's
#             database.
#
# The first two sit outside every snapshotted tree, so a database restored
# from a snapshot no longer matches and is refused, instead of letting back in
# whoever was removed since. `daedalus-access-repair` (recovery.nix) is the
# way on from there.
#
# A new box makes all three itself: `ExecStartPre` runs host/first-start.sh as
# root before every start of the controller. It makes them only when none
# exists; when some do, the controller does not start and its log names the
# missing ones (agent/src/controller/first_start.rs).
#
# `daedalus-access-invite` and `daedalus-access-grants` do in a terminal on the
# box what the browser does, for when the browser cannot be reached.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    mkAgent
    accessVars
    enrollmentAuthority
    enrollmentWitness
    enrollmentEnv
    ;
  inherit (config.fleet) operator;
  inputs = [
    pkgs.coreutils
    pkgs.util-linux # setpriv
  ];
  firstStart = mkAgent {
    name = "daedalus-first-start";
    runtimeInputs = inputs;
    vars = accessVars // {
      AUTHORITY = enrollmentAuthority;
    };
    files = [
      ./host/access-agent.sh
      ./host/first-start.sh
    ];
  };
  terminal =
    verb:
    mkAgent {
      name = "daedalus-access-${verb}";
      runtimeInputs = [ pkgs.coreutils ];
      vars =
        removeAttrs accessVars [
          "SITE"
          "OPERATOR"
        ]
        // {
          VERB = verb;
          OPERATOR_UID = operator.uid;
          # The broker's socket, where this box has one (enrollment-vpn.nix).
          VPN = lib.mapAttrsToList (n: v: "${n}=${v}") (
            lib.filterAttrs (
              n: _: verb == "grants" && lib.hasPrefix "DAEDALUS_VPN_" n
            ) config.systemd.services.daedalus-controller.environment
          );
        };
      files = [ ./host/access-terminal.sh ];
    };
in

{
  config = lib.mkIf config.fleet.modules.daedalus.enable {
    systemd.services.daedalus-controller.serviceConfig = {
      Environment = enrollmentEnv;
      ReadWritePaths = [ enrollmentWitness ];
      # `+`: root, outside the unit's sandbox. Only root may write the record.
      ExecStartPre = "+${firstStart}/bin/daedalus-first-start";
    };
    systemd.tmpfiles.rules = [
      "d ${enrollmentWitness} 0700 ${operator.user} ${operator.group} -"
    ];
    environment.systemPackages = [
      (terminal "invite")
      (terminal "grants")
    ];
    fleet.census.checks.enrollment-authority = {
      description = "The enrollment record, the witness and the database are there and agree";
      command = mkAgent {
        name = "census-enrollment-authority";
        runtimeInputs = inputs;
        vars = accessVars;
        files = [
          ./host/access-agent.sh
          ./assets/census-enrollment-authority.sh
        ];
      };
    };
  };
}
