# Cleanuparr

Watches the live download queue: removes stalled, failed and malware grabs and
searches again. Janitorr cleans the library, this cleans the queue. Replaces
Decluttarr and Huntarr.

* Its settings live in its own UI (SQLite in `/config`): the *arrs and
  qBittorrent at `http://host.containers.internal:<port>`, which `downloads`
  maps to the VPN owner's private address.
* qBittorrent has no user for it and lets it in by its exact address, the one
  entry in the whitelist `modules/tv/qbittorrent-auth.nix` converges. To drop
  that entry, enter the WebUI password in Settings › Download Clients first.
* Books: the queue cleaner and the content blocker only see Sonarr and Radarr.
  The Download Cleaner (off) sweeps qBittorrent by category: before turning it
  on, exclude category `books`, tag `shelfmark`.
* Sign-in is its own OIDC client. The pair is pasted once into Settings ›
  Account, where Exclusive Mode refuses the local password. Keep its
  local-address bypass off: the proxy's requests would count as local.
