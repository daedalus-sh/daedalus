# Local, per-host run IDs. Resolve declared endpoints without granting
# access, publishing ports or introducing systemd dependency edges.
{ lib }:
let
  inherit (import ./fleet-lib.nix { inherit lib; }) bridgeOf;
  inherit (lib) mkOption types;
  name = types.strMatching "[a-zA-Z0-9_][a-zA-Z0-9_.-]*";
  keyed = options: types.attrsOf (types.submodule { inherit options; });
  unique = xs: lib.length xs == lib.length (lib.unique xs);
in
{
  type = keyed {
    attachments = mkOption {
      type = types.listOf types.str;
      default = [ ];
      description = "Ordered bridge specs including any alias or fixed address.";
    };
    priority = mkOption {
      type = types.listOf name;
      default = [ ];
      description = "Bridge order for contributions from multiple modules. Absent bridges stay absent.";
    };
    observeOutbound = mkOption {
      type = types.nullOr (keyed {
        address = mkOption {
          type = types.addCheck types.str (
            s:
            let
              parts = lib.splitString "." s;
            in
            lib.length parts == 4
            && lib.all (x: builtins.match "0|[1-9][0-9]{0,2}" x != null && lib.toInt x <= 255) parts
          );
        };
        protocol = mkOption {
          type = types.enum [
            "tcp"
            "udp"
          ];
        };
        port = mkOption { type = types.ints.between 1 65535; };
      });
      default = null;
      description = "Optional named destinations to compare with routed IPv4 traffic. Empty counts every new packet. No enforcement.";
    };
    endpoints = mkOption {
      type = keyed {
        bridge = mkOption { type = name; };
        port = mkOption { type = types.ints.between 1 65535; };
        protocol = mkOption {
          type = types.enum [
            "tcp"
            "udp"
          ];
        };
      };
      default = { };
    };
    peers = mkOption {
      type = keyed {
        run = mkOption { type = name; };
        endpoint = mkOption { type = name; };
        optional = mkOption {
          type = types.bool;
          default = false;
        };
      };
      default = { };
    };
  };

  resolve =
    runs:
    let
      compile =
        id: run:
        let
          inherit (run) priority endpoints;
          nets = map bridgeOf run.attachments;
          # Preserve suffixes and keep the order of a single declaration.
          attachments =
            if priority == [ ] then
              run.attachments
            else
              let
                byName = lib.genAttrs nets (b: lib.findFirst (s: bridgeOf s == b) null run.attachments);
              in
              map (b: byName.${b}) (lib.filter (b: builtins.hasAttr b byName) priority);
          peer =
            p:
            let
              target = runs.${p.run}.endpoints.${p.endpoint} or null;
              reason =
                if !(builtins.hasAttr p.run runs) then
                  "missing run"
                else if target == null then
                  "missing endpoint"
                else if !builtins.elem target.bridge nets then
                  "no shared bridge"
                else
                  null;
            in
            p
            // {
              inherit reason;
              address = if reason == null then target // { host = p.run; } else null;
            };
        in
        {
          inherit id attachments endpoints;
          inherit (run) observeOutbound;
          peers = lib.mapAttrs (_: peer) run.peers;
        };
      records = lib.mapAttrs compile runs;
      validate =
        id: r:
        let
          run = runs.${id};
          nets = map bridgeOf run.attachments;
          check = assertion: message: {
            inherit assertion;
            message = "network run ${id}: ${message}";
          };
        in
        [
          (check (unique nets) "duplicate bridge attachment")
          (check (
            unique run.priority && (run.priority == [ ] || lib.all (n: builtins.elem n run.priority) nets)
          ) "priority must order every attached bridge exactly once")
        ]
        ++ lib.mapAttrsToList (
          key: ep: check (builtins.elem ep.bridge nets) "endpoint ${key} has no attachment to ${ep.bridge}"
        ) r.endpoints
        ++ lib.mapAttrsToList (
          key: p:
          check (p.optional || p.reason == null) "peer ${key} (${p.run}/${p.endpoint}): ${toString p.reason}"
        ) r.peers;
    in
    {
      inherit records;
      assertions = lib.concatLists (lib.mapAttrsToList validate records);
    };
}
