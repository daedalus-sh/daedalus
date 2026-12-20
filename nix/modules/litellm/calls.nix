# AI › Gateway reads the gateway's own ledger through the modules reader
# (D19), with a virtual key of the reader's own whose user holds LiteLLM's
# read-only admin role (`gatewayKey`): it sees the ledger and the key list,
# may call no model and change nothing. Never the `claude` key, nor the
# master key.
let
  bucket = [
    "metrics"
    "metadata/key_alias"
  ];
  under = prefix: map (f: "${prefix}/${f}") bucket;
in
{
  fleet.daedalus.calls.litellm = {
    services.gateway = {
      app = "litellm";
      gatewayKey = "daedalus-gateway";
      auth.kind = "bearer";
    };
    calls = {
      # Page size bounds the ledger's rows, one per day per key per model,
      # not its days: a thousand is what a fortnight needs.
      activity = {
        service = "gateway";
        path = "/user/daily/activity?start_date={start}&end_date={end}&page_size=1000";
        inputs = {
          start.kind = "date";
          end.kind = "date";
        };
        fields = [
          "/results/*/date"
          "/results/*/metrics"
          "/metadata/has_more"
        ]
        ++ under "/results/*/breakdown/api_keys/*"
        ++ under "/results/*/breakdown/endpoints/*"
        ++ under "/results/*/breakdown/mcp_servers/*"
        ++ under "/results/*/breakdown/model_groups/*"
        ++ under "/results/*/breakdown/model_groups/*/api_key_breakdown/*";
      };
      keys = {
        service = "gateway";
        path = "/key/list?return_full_object=true&size=100";
        fields = [
          "/keys/*/token"
          "/total_pages"
        ];
      };
      # The version is in the schema's `info`, its first object: the head
      # alone, never the whole document.
      openapi = {
        service = "gateway";
        path = "/openapi.json";
        text = 65536;
      };
    };
  };
}
