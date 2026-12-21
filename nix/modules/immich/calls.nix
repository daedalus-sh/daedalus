# Home › Photos reads Immich through the modules reader (D19): these GETs,
# with the dashboard's Immich key, and only the fields below come back.
# The controller fills the page with them (`home.photos.immich`).
{
  fleet.daedalus.calls.immich = {
    services.immich = {
      keys = [ "IMMICH_API_KEY" ];
      auth = {
        kind = "header";
        name = "x-api-key";
      };
    };
    calls = {
      statistics = {
        service = "immich";
        path = "/api/server/statistics";
        fields = [
          "/photos"
          "/videos"
          "/usage"
          "/usagePhotos"
          "/usageVideos"
          "/usageByUser/*/userName"
          "/usageByUser/*/photos"
          "/usageByUser/*/videos"
          "/usageByUser/*/usage"
          "/usageByUser/*/quotaSizeInBytes"
        ];
      };
      version = {
        service = "immich";
        path = "/api/server/version";
        fields = [
          "/major"
          "/minor"
          "/patch"
        ];
      };
    };
  };
}
