# shelfmark — Hardcover is OFF here (this stack's second file; it reads the
# one switch declared in shelfmark.nix).
#
# Shelfmark once read Hardcover two ways: a Want to Read sync with
# auto-download (2026-11-04, gone on 2026-11-05 when reading moved to Ryot
# and every download became a manual one, through an MCP server or the UI), and
# Hardcover as its metadata provider. The provider went too, the same day,
# after a security review: Shelfmark runs AUTH_METHOD=none, and its settings
# API hands any password field back in plaintext to whoever asks — any
# reader with API access. The former host publication is gone.
# Shelfmark searches Open Library instead, declared
# in shelfmark.nix (nothing picks it for you: from 2026-11-05 to 11-06 the
# stored provider stayed Hardcover and every search failed). Ryot is now
# the token's only reader.
#
# ── why every variable is written, none left out ───────────────────────
#
# Shelfmark copies env into its own config on every start and never removes
# a key (shelfmark.nix has the detail), so an absent variable leaves the
# last value it was given in force. Each switch is written `false`, and
# HARDCOVER_API_KEY is written EMPTY: an empty variable still counts as set
# (settings_registry reads `os.environ.get(...) is not None`), so it
# overwrites the key Shelfmark stored and its settings API has none to show.
#
# What the sync left behind is inert: the `hardcover-sync` admin user that
# owned its requests, and the requests themselves (pending ones stay
# pending; Shelfmark answers no request route while AUTH_METHOD=none).

{
  config,
  lib,
  ...
}:

{
  config = lib.mkIf config.fleet.modules.shelfmark.enable {
    virtualisation.oci-containers.containers.shelfmark.environment = {
      HARDCOVER_ENABLED = "false";
      HARDCOVER_API_KEY = "";
      HARDCOVER_SYNC_ENABLED = "false";
      AUTO_DOWNLOAD_ENABLED = "false";
      HARDCOVER_AUTO_REMOVE_ON_DOWNLOAD = "false";
    };
  };
}
