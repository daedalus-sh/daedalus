# `ACCOUNT` is the account the apps run as: { user, group, home, run }.


def as_apps(words):
    """A command as the account the apps run as, which nobody can sign in to."""
    return (
        f"setpriv --reuid={ACCOUNT['user']} --regid={ACCOUNT['group']} --init-groups "
        f"env -C / HOME={ACCOUNT['home']} XDG_RUNTIME_DIR={ACCOUNT['run']} {words}"
    )


