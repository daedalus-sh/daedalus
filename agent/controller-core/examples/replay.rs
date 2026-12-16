//! Compare an explicitly supplied theme read with its canonical fixture.
//! No request headers, identity, recording path or network access.
use daedalus_controller_core::{
    operations::{Catalog, Endpoint, Mode, Owner},
    record::{Recorder, Theme},
};
use std::io::{self, Read, Write};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = Vec::new();
    io::stdin().take(257).read_to_end(&mut input)?;
    if input.len() > 256 {
        return Err("oversized fixture".into());
    }
    let catalog = Catalog::load()?;
    let adapter = catalog
        .lookup(&Endpoint::Browser, "settings.theme")
        .ok_or("missing theme reader")?;
    if adapter.mode != Mode::Read || adapter.owner != Owner::Legacy {
        return Err("unexpected adapter".into());
    }
    let bytes = match std::env::args().nth(1).as_deref() {
        Some("record") => {
            let value: Theme = serde_json::from_slice(&input)?;
            Recorder::for_comparison()
                .record_theme(value)
                .ok_or("recording disabled")?
        }
        Some("replay") => {
            serde_json::to_vec(&Recorder::replay_theme(&input).ok_or("invalid exchange")?)?
        }
        _ => return Err("expected record or replay".into()),
    };
    io::stdout().write_all(&bytes)?;
    Ok(())
}
