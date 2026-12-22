# Seerr

Requests and discovery in front of Jellyfin, Radarr and Sonarr.

* The three are connected on its own settings page: Jellyfin at
  `http://jellyfin:8096`; Radarr and Sonarr at `host.containers.internal`
  on 7878 and 8989, a name the downloads module points at the private link.
* `LOG_LEVEL` is `info`: the default logs a line for every scheduled job,
  each minute.
* `assets/redact-stderr.cjs` is loaded before the app. When Seerr cannot
  reach Radarr or Sonarr it prints the whole failed request, about 150 lines
  with their API keys in the URL and the headers. The file turns that into one
  line and removes anything that looks like a key.
