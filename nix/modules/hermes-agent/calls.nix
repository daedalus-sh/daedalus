# The Hermes Agent card reads its own gateway key's policy through the
# modules reader (D19), with a read-only virtual key of the reader's own:
# one row, by alias, and never the token.
{
  fleet.daedalus.calls.hermes-agent = {
    services.gateway = {
      app = "litellm";
      gatewayKey = "daedalus-hermes-agent";
      auth.kind = "bearer";
    };
    calls.key = {
      service = "gateway";
      path = "/key/list?return_full_object=true&size=1&key_alias=hermes-agent";
      fields = [
        "/keys/*/models"
        "/keys/*/rpm_limit"
        "/keys/*/tpm_limit"
        "/keys/*/max_budget"
        "/keys/*/last_active"
        "/keys/*/object_permission/mcp_servers"
      ];
    };
  };
}
