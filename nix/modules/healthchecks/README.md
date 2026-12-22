# Healthchecks

Watches scheduled jobs: each must ping on time, and a mail goes out when one
does not. Gatus asks "is it up?", this asks "did it run?". The box's jobs ping
it through `platform/hc-ping`.

* The proxy signs in the person at `X-Forwarded-Email`, so nothing else may
  reach it: it has a bridge of its own, and the database joins that bridge
  rather than the app joining the shared one.
* Pings (`/ping`, by UUID), the API (`/api`, by key) and badges are open at the
  proxy and check themselves. The proxy removes the header there.
* `SECURE_PROXY_SSL_HEADER` tells Django the page is HTTPS; without it every
  form fails the CSRF check.
* `env.sops` holds `SECRET_KEY`. The database keeps everything; `/data` is
  scratch. Migrations run at start, and when the web server or either mail
  sender stops, the container does.
