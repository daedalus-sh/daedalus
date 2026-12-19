# Home › House reads Home Assistant through the modules reader's host
# instance (D19): it runs on the host's network, so the loopback is the
# only way in. The states come back as each entity's id, state, name and
# device class alone.
{
  fleet.daedalus.calls.home-assistant = {
    services.home-assistant = {
      onHost = true;
      keys = [ "HASS_API_KEY" ];
      auth.kind = "bearer";
    };
    calls = {
      states = {
        service = "home-assistant";
        path = "/api/states";
        fields = [
          "/*/entity_id"
          "/*/state"
          "/*/attributes/friendly_name"
          "/*/attributes/device_class"
        ];
      };
      config = {
        service = "home-assistant";
        path = "/api/config";
        fields = [
          "/version"
          "/location_name"
          "/country"
          "/time_zone"
          "/state"
          "/components"
        ];
      };
    };
  };
}
