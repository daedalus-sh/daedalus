# Grocy

Household inventory, chores and recipes, the linuxserver PHP image.

* PHP refuses to run as root, so `PUID` stays unset and the image's own user
  (911) owns the data. `config/data` and `settingoverrides` are declared too, so
  a fresh restore makes them with that owner.
* Everyone who passes the gate is Grocy's `admin`: its data is shared. The two
  files in `settingoverrides` turn on its reverse-proxy login, over `config.php`.
* `AUTH_CLASS` names a PHP class that moved in v4.7.1 (`Middleware\*` to
  `Middleware\Auth\*`). When it is wrong Grocy answers 500 to every request and
  logs nothing. Before an update, look for it in the new image:
  `podman exec grocy find /app/www -ipath '*iddleware/Auth*'`.
* API clients pass the gate on the `GROCY-API-KEY` header, not on `/api`:
  there, a request without a key gets a 500 and a stack trace.
