# Ryot

A record of what you watch, play and read. Seerr gets a title into the house;
Ryot keeps what was thought of it.

* One container. Everything is in its database, so it has no folder.
* **Read the tags, not the releases.** Its GitHub releases stop at v10.5.0;
  the tags and images go on and carry the security fixes. v11 is a rewrite:
  it migrates the database at start and changes the API.
* **It signs people in twice.** The box's gate is in front, because its API
  has had holes and serves every operation; then Ryot's own client,
  `ryot-app`, signs the person in without a second question. There are no
  passwords. Registration stays on because a first sign-in is one; the
  groups decide who gets that far. The first account is the admin.
  `/auth?autoOidcLaunch=false` shows its page. It reads the sign-in once and
  remembers a failure, so it starts after the sign-in answers.
* Other containers dial `ryot:8000` and do not meet the gate.
* `env.sops` is optional and holds the providers' keys:
  `MOVIES_AND_SHOWS_TMDB_ACCESS_TOKEN` (TMDB's API read token),
  `VIDEO_GAMES_TWITCH_CLIENT_ID` and `VIDEO_GAMES_TWITCH_CLIENT_SECRET` (a
  Twitch application), `MUSIC_SPOTIFY_CLIENT_ID` and
  `MUSIC_SPOTIFY_CLIENT_SECRET`. Without one, that tracker is off. Anime,
  manga, books and other music need none. A host adds Hardcover with a file
  of its own that sets `BOOKS_HARDCOVER_API_KEY`, `Bearer` included.
* Its health path asks the backend too, not the web server alone.
* The manifest and the icons are open at the gate, because a browser fetches
  them without the cookie.
* Which events send mail is each person's own setting. Telemetry is off. With
  no real `SERVER_PRO_KEY` it never calls its licence server.
