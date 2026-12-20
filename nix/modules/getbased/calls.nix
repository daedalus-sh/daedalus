# Health › Record reads the knowledge base's health through the modules
# reader (D19), over its own pair bridge. No key: the answer is two figures.
{
  fleet.daedalus.calls.getbased = {
    services.rag = {
      app = "getbased-rag";
      pin = "10.89.245.0/24";
    };
    calls.health = {
      service = "rag";
      path = "/health";
      fields = [
        "/rag_ready"
        "/chunks"
      ];
    };
  };
}
