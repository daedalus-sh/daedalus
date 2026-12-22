# Calibre-Web

Calibre-Web-Automated in front of the ebook library. Books dropped in the
ingest folder are imported.

* It runs as root in the container, which is the operator outside, the owner
  of its settings, the library and the ingest folder.
* The three mounts stay separate: it refuses one inside another. The library
  is found at `/calibre-library`, whatever the settings page says; the log
  names the `metadata.db` it picked. A file in the ingest folder is deleted
  once imported. The book downloader shares that folder.
* Calibre itself is in the image, so conversion works without an add-on.
* Everybody who passes the box's sign-in uses the one account `libraryUser`.
  Turn on "Allow Reverse Proxy Authentication" in its settings, with the
  header `Remote-User`.
* E-readers (OPDS, Kobo) cannot follow a sign-in page, so `/opds` and `/kobo`
  are open at the proxy and Calibre-Web asks for a password there itself. The
  proxy removes any `Remote-User` a caller sends.
* The health check asks `/opds` with a key: `CALIBREWEB_OPDS_AUTH`, the
  base64 of `user:password`, in the prober's secrets. Without it the answer is
  a 401, which passes and proves nothing, and a warning in the log each minute.
  It is not `/login`, because the checked path is open to POST as well.
