# Recyclarr

Syncs TRaSH Guides custom formats and quality profiles into Radarr and
Sonarr. No web page.

* `assets/recyclarr.yml` is the one source: a merged 2160p to 1080p profile
  per service. It only adds; it never moves an existing title to a profile.
* The image runs a server with its own schedule (midnight, local time), an
  API on :7982 and health and metrics on :7983. It does not sync at start and
  skips syncs it missed. To apply a change now, as the operator:
  `podman exec recyclarr recyclarr sync`.
* The server refuses to start without `RECYCLARR_API_KEY`, which the box
  makes, and when any file under `/config/configs` is invalid. That folder is
  live state, so a stray template there takes the container down.
* `env.sops` holds `RADARR_API_KEY` and `SONARR_API_KEY`. The downloads
  module gives it its private link to both.
