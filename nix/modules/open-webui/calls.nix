# AI › Consumers reads Open WebUI through the modules reader (D19), with the
# dashboard's Open WebUI key: what is generating, its own update check, and
# the models, tools and knowledge it reaches, by name.
{
  fleet.daedalus.calls.open-webui = {
    services.open-webui = {
      keys = [ "OPENWEBUI_KEY" ];
      auth.kind = "bearer";
    };
    calls = {
      usage = {
        service = "open-webui";
        path = "/api/usage";
        fields = [ "/model_ids" ];
      };
      updates = {
        service = "open-webui";
        path = "/api/version/updates";
        fields = [
          "/current"
          "/latest"
        ];
      };
      models = {
        service = "open-webui";
        path = "/api/models";
        fields = [
          "/data/*/id"
          "/data/*/name"
        ];
      };
      knowledge = {
        service = "open-webui";
        path = "/api/v1/knowledge/";
        fields = [
          "/items/*/name"
          "/items/*/file_count"
        ];
      };
      tools = {
        service = "open-webui";
        path = "/api/v1/tools/";
        fields = [
          "/*/name"
          "/*/meta/description"
        ];
      };
    };
  };
}
