use super::{need, read, write, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
    // Publish an apply request, recorded under the operator who pressed it, for the plan
    // they were shown.
    write("apply", Owner)
        .takes("{ digest: string | null }")
        .answers("{ ok: true; value: { id: string; changed: ApplyPlan['changed'] } } | { ok: false; reason: string; pending?: ApplyPlan }")
        .browser("registry", "applyRegistry")
        .phone("POST", "/apply")
        .ai(
            18,
            "Write the registry and site files, rebuild, and switch.",
            &[need("digest", r#"{"type":"string","minLength":1,"description":"The digest apply.preview answered with. If anything moved since, nothing is applied and the answer is the new list with its digest."}"#)],
        ),
    // The Apply bar's Discard: everything pending back to the last Apply.
    write("apply.discard", Owner)
        .answers("Result<{ discarded: string[]; kept: string[] }>")
        .browser("registry", "discardPending")
        .phone("POST", "/apply/discard")
        .ai(
            19,
            "Drop what the next Apply would carry, as the Apply bar's Discard does: the site goes back to the committed files and each app's registry edits are undone. Rebuilds nothing.",
            &[],
        ),
    // Everything the next Apply would do, for the bar every page draws.
    read("apply.preview", Owner)
        .answers("PendingApply")
        .browser("registry", "fetchPendingApply")
        .phone("GET", "/apply")
        .ai(
            11,
            "What an Apply would carry right now, and how the last one ended (`last`). Commits nothing.",
            &[],
        ),
    read("apply.status", Owner)
        .answers("ApplyStatus")
        .browser("registry", "fetchApplyStatus"),
    read("dns.records", Owner)
        .ai(
            9,
            "The resolver, the zone, and every LAN name.",
            &[],
        ),
    // The draft's network edits against the committed file.
    read("network.draft", Owner)
        .answers("NetworkDraft")
        .browser("connectivity", "fetchNetworkDraft"),
    read("network.effective", Owner)
        .answers("NetworkEffective | null")
        .browser("connectivity", "fetchNetworkEffective"),
    // One edit into the draft: a run's or an app's exit, a proxy, an exit added or
    // removed.
    write("network.save_network_edit", Owner)
        .takes("NetworkEdit")
        .answers("NetworkDraft")
        .browser("connectivity", "saveNetworkEditFn"),
    read("settings.box_settings", Owner)
        .answers("BoxSettings")
        .browser("settings", "fetchBoxSettings"),
    // Forget a created App's pending Apply.
    write("settings.discard_github_pending_apply", Owner)
        .answers("GithubAppDiscard")
        .browser("settings", "discardGithubPendingApplyFn"),
    read("settings.github_app_status", Owner)
        .answers("GithubAppStatus")
        .browser("settings", "fetchGithubAppStatus"),
    // Where GitHub's setup redirect lands after the App is installed or its repositories
    // change.
    write("settings.github_install_landed", Owner)
        .answers("Result<null>")
        .browser("settings", "githubInstallLandedFn"),
    read("settings.integration_status", Owner)
        .answers("IntegrationStatus")
        .browser("settings", "fetchIntegrationStatus"),
    read("settings.mcp_tokens", Owner)
        .answers("McpTokenRow[]")
        .browser("settings", "fetchMcpTokens"),
    // Mint a token.
    write("settings.mint_mcp_token", Owner)
        .takes("{ label: string; scope: 'read' | 'write' }")
        .answers("Result<{ row: McpTokenRow; token: string }>")
        .browser("settings", "mintMcpTokenFn"),
    write("settings.paste_app_key", Owner)
        .takes("{ pem: string; webhookSecret: string; clientSecret: string }")
        .answers("GithubAppApply")
        .browser("settings", "pasteAppKeyFn"),
    // Settings › Integrations › Cloudflare › Replace token.
    write("settings.replace_cloudflare_token", Owner)
        .takes("{ token: string }")
        .answers("TokenReplaceOutcome")
        .browser("settings", "replaceCloudflareTokenFn"),
    // Settings › Integrations › Vercel: the token the off-box list reads Vercel with,
    // checked then sealed for site/vault/ by the controller.
    write("settings.replace_vercel_token", Owner)
        .takes("{ token: string }")
        .answers("VercelTokenOutcome")
        .browser("settings", "replaceVercelTokenFn"),
    write("settings.retry_github_apply", Owner)
        .answers("GithubAppApply")
        .browser("settings", "retryGithubApplyFn"),
    // Revoke a token.
    write("settings.revoke_mcp_token", Owner)
        .takes("{ id: string }")
        .answers("Result<null>")
        .browser("settings", "revokeMcpTokenFn"),
    write("settings.save_theme", Owner)
        .takes("ThemeChoice")
        .answers("ThemeChoice")
        .browser("settings", "saveTheme"),
    write("settings.start_github_app", Owner)
        .takes("{ name: string; replace?: boolean }")
        .answers("GithubAppStart")
        .browser("settings", "startGithubAppFn"),
    // Settings › Sign-in's Test: asks the issuer's discovery document, and saves nothing.
    write("settings.test_oidc_issuer", Owner)
        .takes("{ issuer: string }")
        .answers("Result<{ authorizationEndpoint: string }>")
        .browser("settings", "testOidcIssuerFn"),
    read("settings.theme", Owner)
        .answers("ThemeChoice")
        .browser("settings", "fetchTheme")
        .keep(),
    // The zone names this system's tzdata carries: the timezone picker's list.
    read("settings.timezones", Owner)
        .answers("string[]")
        .browser("settings", "fetchTimezones"),
    write("settings.trust_account", Owner)
        .takes("{ login: string }")
        .answers("TrustOutcome")
        .browser("settings", "trustAccountFn"),
    write("settings.trust_installation", Owner)
        .takes("{ installationId: number }")
        .answers("TrustOutcome")
        .browser("settings", "trustInstallationFn"),
    write("settings.untrust_account", Owner)
        .takes("{ id: number }")
        .answers("TrustOutcome")
        .browser("settings", "untrustAccountFn"),
    // General's deferred half: the zones the Cloudflare API token can see, for the domain
    // picker.
    read("settings.zones", Owner)
        .answers("ZoneList")
        .browser("settings", "fetchZones"),
    // Whether the engine override is on in the COMMITTED site.json.
    read("site.engine_override", Owner)
        .answers("boolean")
        .browser("site", "fetchEngineOverride")
        .keep(),
    // The box's identity, for the browser.
    read("site.get", Owner)
        .answers("Site")
        .browser("site", "fetchSite")
        .keep()
        .ai(
            10,
            "The site document and the state of the files an Apply writes.",
            &[],
        ),
    // Record an edit to the desired document.
    write("site.save_site_edit", Owner)
        .takes("SiteEditFields")
        .answers("SiteEdit")
        .browser("site", "saveSiteEditFn"),
    // Whether the host commits after every write.
    write("site.set_site_commit", Owner)
        .takes("boolean")
        .answers("boolean")
        .browser("site", "setSiteCommit"),
    // Committed, desired and the difference — the editable tabs render from this.
    read("site.site_edit", Owner)
        .answers("SiteEdit")
        .browser("site", "fetchSiteEdit"),
    read("site.site_state", Owner)
        .answers("SiteState")
        .browser("site", "fetchSiteState"),
];
