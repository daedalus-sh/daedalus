# Media › Wanted reads Seerr through the modules reader (D19), with the
# dashboard's Seerr key: the status, the request counts, the latest
# requests and who asked, and each request's title (one call per title,
# its kind and TMDB id checked before they are put in the path).
{
  fleet.daedalus.calls.seerr = {
    services.seerr = {
      keys = [ "SEERR_API_KEY" ];
      auth = {
        kind = "header";
        name = "x-api-key";
      };
    };
    calls = {
      status = {
        service = "seerr";
        path = "/api/v1/status";
        fields = [
          "/version"
          "/commitsBehind"
        ];
      };
      count = {
        service = "seerr";
        path = "/api/v1/request/count";
        fields = [
          "/total"
          "/pending"
          "/approved"
          "/processing"
          "/available"
          "/declined"
        ];
      };
      requests = {
        service = "seerr";
        path = "/api/v1/request?take=8&sort=added";
        fields = [
          "/results/*/type"
          "/results/*/status"
          "/results/*/createdAt"
          "/results/*/media/tmdbId"
          "/results/*/media/status"
          "/results/*/requestedBy/displayName"
          "/results/*/requestedBy/username"
        ];
      };
      users = {
        service = "seerr";
        path = "/api/v1/user?take=20&sort=requests";
        fields = [
          "/results/*/displayName"
          "/results/*/username"
          "/results/*/requestCount"
        ];
      };
      title = {
        service = "seerr";
        path = "/api/v1/{kind}/{id}";
        inputs = {
          kind = {
            kind = "enum";
            values = [
              "movie"
              "tv"
            ];
          };
          id.kind = "int";
        };
        fields = [
          "/title"
          "/name"
          "/releaseDate"
          "/firstAirDate"
        ];
      };
    };
  };
}
