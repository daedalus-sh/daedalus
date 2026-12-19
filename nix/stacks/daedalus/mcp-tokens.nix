# mcp-tokens — wave 6.9.4: who issues, checks and revokes the /mcp tokens.
# Part of the daedalus stack; never imports its siblings.
#
# `fleet.daedalus.mcpTokens.epoch`:
#   null   (the default) nothing changes: the controller hands every /mcp
#          request to the app with its Authorization header, and Node checks
#          the token against public.mcp_tokens as before.
#   "<id>" the controller reads the token family's owner in its store
#          (agent/store/src/ownership/mcp.rs) on every /mcp POST. While Node
#          owns it, Node still checks; while paused for the handoff, a stored
#          token is answered 503 and the gateway's token still passes; once
#          the controller owns it, the controller checks the token itself,
#          serves the tools Rust owns and hands the rest to Node as a proved
#          identity (x-controller-mcp-delegate). Settings › MCP tokens then
#          mint and revoke in the store.
#
# The epoch names one handoff: `daedalus-mcp-handoff enroll|stage|activate`
# moves the tokens from Postgres into the store under it, `return` moves them
# back. A new epoch is a new handoff. The revocation witness sits outside
# every snapshotted tree, so a token revoked after the last snapshot stays
# refused when the store is restored from it.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; }) mkAgent;
  cfg = config.fleet.daedalus.mcpTokens;
  on = cfg.epoch != null;
  store = "${config.fleet.machineState}/controller/core.sqlite";
  witnessDir = "/var/lib/daedalus-mcp";
  witness = "${witnessDir}/revoked";
  db = config.fleet.appDatabases.daedalus or null;
  dsn = lib.concatStringsSep " " [
    "host=postgres.${config.fleet.baseDomain}"
    "port=5432"
    "dbname=daedalus"
    "user=daedalus"
    "sslmode=verify-full"
    "sslnegotiation=direct"
    "sslrootcert=${config.security.pki.caBundle}"
    "connect_timeout=10"
    "application_name=daedalus-mcp-handoff"
  ];
  handoff = mkAgent {
    name = "daedalus-mcp-handoff";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.gnused
      pkgs.util-linux # setpriv
    ];
    vars = {
      STORE = store;
      WITNESS = witness;
      EPOCH = cfg.epoch;
      OPERATOR = config.fleet.operator.user;
      PSQL = "${pkgs.postgresql}/bin/psql";
      DSN = dsn;
      ENVFILE = if db == null then "" else db.envFile;
    };
    files = [ ./host/mcp-handoff.sh ];
  };
in

{
  options.fleet.daedalus.mcpTokens = {
    epoch = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[A-Za-z0-9-]{1,256}");
      default = null;
      description = ''
        The MCP token handoff's epoch. Null leaves Node the only issuer and
        checker of /mcp tokens. Set, the controller consults its store's
        owner of the token family on every /mcp call, and
        `daedalus-mcp-handoff` moves the tokens between Postgres and the
        store under this epoch. Needs `privateWeb`.
      '';
    };
    gatewayTokenFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = ''
        The env file holding `MCP_GATEWAY_TOKEN`, the gateway's token, which
        the app also reads. The controller accepts it as the `gateway`
        identity with the write scope once it owns the tokens. Null: the
        gateway's token is refused by the controller.
      '';
    };
  };

  config = lib.mkIf (config.fleet.modules.daedalus.enable && on) {
    assertions = [
      {
        assertion = config.fleet.daedalus.privateWeb;
        message = "fleet.daedalus.mcpTokens.epoch needs fleet.daedalus.privateWeb: the controller sees /mcp only there.";
      }
      {
        assertion = db != null;
        message = "fleet.daedalus.mcpTokens.epoch needs the daedalus database (fleet.appDatabases.daedalus).";
      }
    ];
    systemd.tmpfiles.rules = [
      "d ${witnessDir} 0700 ${config.fleet.operator.user} ${config.fleet.operator.group} -"
    ];
    systemd.services.daedalus-controller = {
      environment = {
        DAEDALUS_MCP_TOKEN_EPOCH = cfg.epoch;
        DAEDALUS_MCP_TOKEN_WITNESS = witness;
      }
      // lib.optionalAttrs (cfg.gatewayTokenFile != null) {
        DAEDALUS_MCP_GATEWAY_TOKEN_FILE = cfg.gatewayTokenFile;
      };
      serviceConfig.ReadWritePaths = [ witnessDir ];
    };
    environment.systemPackages = [ handoff ];
  };
}
