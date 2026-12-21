//! `daedalus-agent access console`: the box's half of the console code
//! (wave 6.4.4, agent/people/src/recovery.rs). It mints a code that works
//! once, for ten minutes, and prints it with the owners' names to whoever
//! can open the controller's store: the operator in an SSH terminal, or the
//! host's root unit that writes it on the box's own screen when a fresh
//! browser asks (nix/stacks/daedalus/recovery.nix). Nothing else learns
//! the code: the store keeps its digest, and this prints it to stdout only.
use anyhow::{bail, Context, Result};

pub fn run() -> Result<()> {
    if !matches!(
        std::env::var("DAEDALUS_WEB_SIGNIN").as_deref(),
        Ok("alongside" | "only")
    ) {
        bail!("browser sign-in is off on this host (DAEDALUS_WEB_SIGNIN)");
    }
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .context("DAEDALUS_CONTROLLER_STORE names the controller's store")?;
    #[cfg(target_os = "linux")]
    let people = super::authority::open_people(file.as_ref())?;
    #[cfg(not(target_os = "linux"))]
    let people = daedalus_people::People::open(file.as_ref())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let Some((code, owners)) = people.mint_console_code(now)? else {
        bail!("this site has no owner yet: run daedalus-access-setup instead");
    };
    let site = std::env::var("DAEDALUS_SITE").unwrap_or_default();
    print!("{}", screen(&code, &owners, &site));
    eprintln!("console code minted; any earlier one no longer works");
    Ok(())
}

/// What the console shows: the code, where it goes, and whom it restores.
fn screen(code: &str, owners: &[String], site: &str) -> String {
    let at = if site.is_empty() {
        "/access/recover".to_owned()
    } else {
        format!("{site}/access/recover")
    };
    format!(
        "\nDaedalus console code: {code}\n\
         Enter it at {at} within {} minutes. It works once.\n\
         Owners it can restore: {}\n\n",
        daedalus_people::CONSOLE_TTL / 60,
        owners.join(", ")
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_screen_names_the_code_the_page_and_the_owners() {
        let s = super::screen(
            "ab-cd",
            &["ana".into(), "ben".into()],
            "https://box.example",
        );
        assert!(s.contains("Daedalus console code: ab-cd\n"));
        assert!(s.contains("https://box.example/access/recover within 10 minutes"));
        assert!(s.contains("Owners it can restore: ana, ben\n"));
        assert!(super::screen("x", &[], "").contains(" /access/recover "));
    }
}
