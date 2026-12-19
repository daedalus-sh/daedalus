# Media › Calibre reads the library's OPDS stats through the modules reader
# (D19), over its own pair bridge (Calibre-Web trusts the identity header),
# with the OPDS user and password as Basic.
{
  fleet.daedalus.calls.calibre-web = {
    services.calibre-web = {
      pin = "10.89.244.0/24";
      keys = [
        "CALIBREWEB_USER"
        "CALIBREWEB_PASS"
      ];
      auth.kind = "basic";
    };
    calls.stats = {
      service = "calibre-web";
      path = "/opds/stats";
      fields = [
        "/books"
        "/authors"
        "/categories"
        "/series"
      ];
    };
  };
}
