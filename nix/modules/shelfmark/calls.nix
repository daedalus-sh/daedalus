# Media › Downloaders reads Shelfmark's queue through the modules reader
# (D19), dialled over the reader's private link into the VPN exit's
# namespace. Keyed by state, then by job: only titles and progress come back.
{
  fleet.daedalus.calls.shelfmark = {
    services.shelfmark.exit = true;
    calls.status = {
      service = "shelfmark";
      path = "/api/status";
      fields = [
        "/*/*/title"
        "/*/*/progress"
      ];
    };
  };
}
