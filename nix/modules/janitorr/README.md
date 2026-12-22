# Janitorr

Marks films and shows past their age for removal, through Radarr, Sonarr,
Seerr and Jellyfin. No web page: its log says what it would do.

* It runs dry, twice over: `dry-run` in `assets/application.yml`, and the
  library is mounted read-only. To let it delete, change both, fix the
  leaving-soon links (the header of that file) and check the folder's owner.
* A title tagged `janitorr_keep` in Radarr or Sonarr, or a favourite in
  Jellyfin, is kept for ever.
* Its one library mount is the TV root, so no other data can be reached,
  books included.
* A dry run still writes its leaving-soon previews, so that folder is its own
  and writable, laid over the read-only library.
* It dials Seerr while it starts and exits when nothing answers, so it waits
  for Seerr first.
* The JVM would log one line per jar on every start; `JAVA_TOOL_OPTIONS`
  turns that off.
