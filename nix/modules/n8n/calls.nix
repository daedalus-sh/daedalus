# AI › Consumers reads n8n's executions and workflows through the modules
# reader (D19), with the dashboard's n8n key. The executions are paged: the
# page after the first is asked with the cursor n8n handed back.
let
  execution = [
    "/data/*/workflowId"
    "/data/*/status"
    "/data/*/startedAt"
    "/data/*/stoppedAt"
    "/nextCursor"
  ];
in
{
  fleet.daedalus.calls.n8n = {
    services.n8n = {
      keys = [ "N8N_API_KEY" ];
      auth = {
        kind = "header";
        name = "x-n8n-api-key";
      };
    };
    calls = {
      executions = {
        service = "n8n";
        path = "/api/v1/executions?limit=250";
        fields = execution;
      };
      executions-after = {
        service = "n8n";
        path = "/api/v1/executions?limit=250&cursor={cursor}";
        inputs.cursor.kind = "token";
        fields = execution;
      };
      workflows = {
        service = "n8n";
        path = "/api/v1/workflows?limit=250";
        fields = [
          "/data/*/id"
          "/data/*/name"
          "/data/*/active"
          "/data/*/isArchived"
          "/data/*/versionId"
          "/data/*/activeVersionId"
        ];
      };
    };
  };
}
