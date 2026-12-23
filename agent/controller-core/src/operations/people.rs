use super::{
    read, write,
    Access::{OwnProfile, Owner, SignIn},
    Action,
};

pub(super) const ACTIONS: &[Action] = &[
    read("identity.me", Owner)
        .phone("GET", "/me"),
    // The rail's account button, on every page.
    read("profile.account", OwnProfile)
        .answers("Account | null")
        .browser("profile", "fetchAccount")
        .keep(),
    // The Linux account the box runs as, for the Profile page's one card about this
    // machine.
    read("profile.operator", Owner)
        .answers("OperatorAccount")
        .browser("profile", "fetchOperator"),
    read("profile.profile", OwnProfile)
        .answers("ProfileRead")
        .browser("profile", "fetchProfile")
        .keep(),
    write("profile.reset_profile_picture", Owner)
        .answers("{ ok: true }")
        .browser("profile", "resetProfilePictureFn"),
    write("profile.save_profile", Owner)
        .takes("Partial<Pick<Profile, 'displayName' | 'username' | 'firstName' | 'lastName' | 'email'>>")
        .answers("ProfileRead")
        .browser("profile", "saveProfileFn"),
    write("profile.upload_profile_picture", Owner)
        .takes("{ contentType: 'image/png' | 'image/jpeg'; base64: string }")
        .answers("{ ok: true }")
        .browser("profile", "uploadProfilePictureFn"),
    // How the controller link stands, for the shell's banner.
    read("shell.controller_link", Owner)
        .answers("ControllerLink")
        .browser("shell", "fetchControllerLinkFn"),
    // The document around /login: the palette and the identity, and no rail.
    read("shell.login_shell", SignIn)
        .answers("{ theme: ThemeChoice; site: Site }")
        .browser("shell", "fetchLoginShell"),
    // What the ⌘K palette can jump to beyond the pages the rail already knows.
    read("shell.palette", Owner)
        .answers("{ apps: string[]; machines: { id: string; name: string }[]; logs: LogSource[] }")
        .browser("shell", "fetchPaletteFn")
        .keep(),
    // The rail's dots, by module id.
    read("shell.rail_badges", Owner)
        .answers("RailBadges")
        .browser("shell", "fetchRailBadgesFn")
        .keep(),
    read("shell.shell", Owner)
        .answers("{ theme: ThemeChoice; modules: ModuleManifest[]; site: Site; engineOverride: boolean }")
        .browser("shell", "fetchShell")
        .keep(),
];
