# An app that got out of its container, on a new NixOS. `ACCOUNT` is the account
# the apps run as (../as-apps.py), USER the person, STATE the server's
# own state, OWN the control plane's own files.
CHECKOUT = "/etc/nixos"


def got_out(app, words):
    """A command as the container's root, in the container's own user namespace, with the server's files before it."""
    pid = server.succeed(as_apps(f"podman inspect --format '{{{{.State.Pid}}}}' {app}")).strip()
    assert int(pid) > 1, pid
    return f"nsenter --target {pid} --user --setuid 0 --setgid 0 -- env -C / {words}"


def not_the_owner(app):
    apps = ACCOUNT["user"]
    uid = server.succeed(f"id -u {apps}").strip()

    # It signs in to nothing, and becomes nobody else.
    login = server.succeed(f"getent passwd {apps}").strip().split(":")
    assert login[-1].endswith("/nologin"), login
    assert server.succeed(f"getent shadow {apps}").split(":")[1][:1] in ["!", "*"], "it has a password"
    assert "wheel" not in server.succeed(f"id -Gn {apps}").split()
    server.fail(f"su - {apps} -c true")
    server.fail(as_apps("/run/wrappers/bin/sudo -n true"))

    # What an owner has: a key of theirs, the checkout, the settings' key.
    server.succeed(
        f"install -d -m 0700 -o {USER} -g users /home/{USER}/.ssh",
        f"echo private | install -m 0644 -o {USER} -g users /dev/stdin /home/{USER}/.ssh/id_test",
        "install -d -m 0755 /var/lib/sops-nix",
        "echo AGE-SECRET-KEY | install -m 0600 /dev/stdin /var/lib/sops-nix/key.txt",
    )
    store = server.succeed(f"find {STATE}/controller -type f -size +0 | head -1").strip()
    theirs = [
        f"/home/{USER}/.ssh/id_test",
        f"{CHECKOUT}/flake.nix",
        f"{CHECKOUT}/custom/host.nix",
        "/var/lib/sops-nix/key.txt",
        "/etc/shadow",
        store,
        f"{OWN}/identity.key",
    ]
    for path in theirs:
        server.succeed(f"test -s {path}")
    # As the container's root, as the account with every id it holds, and as
    # the account itself.
    ways = {
        "container": lambda words: got_out(app, words),
        "unshare": lambda words: as_apps(f"podman unshare {words}"),
        "account": as_apps,
    }
    for name, out in ways.items():
        # It is really out, among the server's files, and is that account.
        assert USER in server.succeed(out("cat /etc/passwd"))
        server.succeed(out(f"touch /tmp/out-{name}"))
        assert server.succeed(f"stat -c %u /tmp/out-{name}").strip() == uid
        for path in theirs:
            server.fail(out(f"cat {path}"))
        for folder in [f"/home/{USER}", CHECKOUT, f"{STATE}/controller", OWN]:
            server.fail(out(f"ls {folder}"))
            server.fail(out(f"touch {folder}/planted"))
        # Nor the controller's door to root.
        server.fail(out("test -w /run/daedalus-root/root.sock"))
        print(f"BREAKOUT {name}: is uid {uid}, reads none of {len(theirs)}")
