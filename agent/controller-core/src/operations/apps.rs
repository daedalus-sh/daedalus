use super::{may, need, read, write, Access::Owner, Action, Arg};

const APP: Arg = need(
    "app",
    r#"{"type":"string","minLength":1,"description":"The app name, as the registry spells it."}"#,
);
const LIMIT: Arg = may(
    "limit",
    r#"{"description":"How many rows. Default 25.","type":"integer","minimum":1,"maximum":100}"#,
);

pub(super) const ACTIONS: &[Action] = &[
    write("app.update", Owner)
        .ai(
            17,
            "Change an app's registry fields (the ones its Settings page edits: postgres, objectStorage, litellm, mail, stage, auth, limits…). Lands on the box with the next apply.",
            &[
                APP,
                need("patch", r#"{"type":"object","propertyNames":{"type":"string"},"additionalProperties":{},"description":"Fields to change, by their registry names: postgres, objectStorage, litellm, prometheus, mail (booleans), stage, image, hostname, description, deployEnable, authMode, authHealthPath, limitCpus, limitMemoryMb, limitPids."}"#),
            ],
        ),
    read("apps.get", Owner)
        .takes("{ name: string }")
        .answers("AppDetailData | null")
        .browser("registry", "fetchApp")
        .keep()
        .ai(
            2,
            "One app: its record, drift from nix, and live signals.",
            &[APP],
        ),
    read("apps.list", Owner)
        .answers("AppListData")
        .browser("registry", "fetchApps")
        .keep()
        .phone("GET", "/apps")
        .ai(
            1,
            "List every app in the registry with its live status.",
            &[],
        ),
    read("apps.variable_reveal", Owner)
        .secret()
        .takes("{ key: string; name: string }")
        .answers("{ value: string }")
        .browser("registry", "revealEnvVar"),
    write("deploy.trigger", Owner)
        .takes("string")
        .answers("RootAnswer")
        .browser("registry", "triggerDeploy")
        .ai(
            15,
            "Run an app's deploy unit now instead of at its next timer.",
            &[APP],
        ),
    read("deployments", Owner)
        .ai(
            7,
            "Deploy history for one app, newest first.",
            &[
                APP,
                LIMIT,
            ],
        ),
    // The detail page's own read of one site — its platform asked afresh: the publishes,
    // the domains, and for Vercel the analytics and the firewall.
    read("offbox.get", Owner)
        .takes("{ id: string }")
        .answers("OffboxDetail | null")
        .browser("registry", "fetchOffboxDetail")
        .keep()
        .ai(
            3,
            "One site hosted off the box (GitHub Pages or Vercel), by the id apps.list gives it: publishes, domains, and for Vercel its traffic and firewall.",
            &[need("id", r#"{"type":"string","minLength":1,"description":"The site id, as apps.list names it under external."}"#)],
        ),
    read("registry.app_preflight", Owner)
        .takes("{ name: string; image?: string | null }")
        .answers("AppPreflight")
        .browser("registry", "fetchAppPreflight"),
    read("registry.app_tab", Owner)
        .takes("{ tab: string; accessWindow: '7d' | '30d' | '24h'; name: string }")
        .answers("AppTabData")
        .browser("registry", "fetchAppTab")
        .keep_only(&["tab"], &["overview", "deployments", "database", "tasks"]),
    write("registry.clone_workspace", Owner)
        .takes("{ repo: string }")
        .answers("RootAnswer")
        .browser("registry", "cloneWorkspaceFn"),
    write("registry.create_app", Owner)
        .takes("{ app: Record<string, unknown> }")
        .answers("CreatedApp")
        .browser("registry", "createAppFn"),
    write("registry.delete_app", Owner)
        .takes("{ name: string }")
        .answers("{ ok: true }")
        .browser("registry", "deleteAppFn"),
    // The container registry tab: its own entry point, so it renders as soon as its
    // upstream answers.
    read("registry.images_tab", Owner)
        .answers("ImagesData")
        .browser("registry", "fetchImagesTab")
        .keep(),
    read("registry.new_app_options", Owner)
        .answers("NewAppOptions")
        .browser("registry", "fetchNewAppOptions"),
    // One discovered site, from the cached list.
    read("registry.offbox_site", Owner)
        .takes("{ id: string }")
        .answers("(ExternalApp & { hasIcon: boolean }) | null")
        .browser("registry", "fetchOffboxSite")
        .keep(),
    // The npm registry tab.
    read("registry.packages_tab", Owner)
        .answers("PackagesData")
        .browser("registry", "fetchPackagesTab")
        .keep(),
    write("registry.remove_app_secret", Owner)
        .takes("{ key: string; name: string }")
        .answers("RootAnswer")
        .browser("registry", "removeAppSecretFn"),
    // Retry the step a new app stopped at: its register, its first build, or the Apply
    // that sets it up.
    write("registry.retry_app_setup", Owner)
        .takes("{ name: string }")
        .answers("Result<null>")
        .browser("registry", "retryAppSetupFn"),
    // Run one of an app's scheduled tasks now, rather than at its next elapse.
    write("registry.run_task_now", Owner)
        .takes("{ name: string; task: string }")
        .answers("RootAnswer")
        .browser("registry", "runTaskNow"),
    write("registry.save_app", Owner)
        .takes("{ patch: Record<string, unknown>; name: string }")
        .answers("{ ok: true }")
        .browser("registry", "saveApp"),
    write("registry.set_app_secret", Owner)
        .takes("{ key: string; value: string; name: string }")
        .answers("RootAnswer")
        .browser("registry", "setAppSecretFn"),
];
