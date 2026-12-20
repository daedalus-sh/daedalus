# Converge the LiteLLM break-glass admin: a database user, role
# proxy_admin, whose password is UI_BREAKGLASS_PASSWORD from env.sops.
#
# Piped into `podman exec -i litellm python3 -` by litellm.nix, with the
# two secrets as value-less `-e` passthroughs (nothing on argv) — the same
# shape as sync-keys.py, for the same reasons.
#
#   LITELLM_MASTER      the admin credential the API calls present
#   BREAKGLASS_PASSWORD the password to install
#
# The password is written on EVERY run. LiteLLM stores it scrypt-hashed
# with a random salt, so "is it already this password" is not answerable
# without logging in (which mints a session key); an unconditional update
# is cheap and is what makes a rotation in env.sops land.

import json
import os
import time
import urllib.error
import urllib.request

BASE = "http://127.0.0.1:4000"
MASTER = os.environ["LITELLM_MASTER"]
PASSWORD = os.environ["BREAKGLASS_PASSWORD"]
USER_ID = os.environ.get("BREAKGLASS_USER", "breakglass")


def api(method, path, body=None):
    req = urllib.request.Request(
        BASE + path,
        data=None if body is None else json.dumps(body).encode(),
        method=method,
        headers={
            "Authorization": f"Bearer {MASTER}",
            "Content-Type": "application/json",
        },
    )
    with urllib.request.urlopen(req, timeout=20) as res:
        return json.loads(res.read() or b"null")


# A rebuild or boot that restarts the gateway starts this unit while it is still
# booting; a refused connection or a 5xx then is not a failure, so wait for the
# API to answer (up to two minutes) instead of failing, mailing and restarting.
# The same wait as sync-keys.py, on a route that exists whoever the user is.
for _ in range(40):
    try:
        api("GET", "/key/list?size=1")
        break
    except (urllib.error.URLError, ConnectionError, TimeoutError):
        time.sleep(3)

# The password login looks the user up by `user_email`, not `user_id` —
# so the email IS the login name, and it is set to the same bare word.
user = {
    "user_id": USER_ID,
    "user_email": USER_ID,
    "user_role": "proxy_admin",
}

try:
    api("GET", f"/user/info?user_id={USER_ID}")
    exists = True
except urllib.error.HTTPError as err:
    if err.code != 404:
        raise
    exists = False

if not exists:
    # No personal key: the user exists to log in, and a UI login mints its
    # own short-lived session key. /user/new's request model has no
    # `password` field and drops it silently, so the password is only ever
    # set by the update below.
    api("POST", "/user/new", {**user, "auto_create_key": False})
    print(f"{USER_ID}: created")

api("POST", "/user/update", {**user, "password": PASSWORD})
print(f"{USER_ID}: password and role converged")
