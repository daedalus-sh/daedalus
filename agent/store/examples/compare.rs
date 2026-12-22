//! `compare <store>`: migrate a copy of a version 1 store and print, for each
//! table, trigger and read, whether it is the same. Never a value.
use daedalus_store::compare::{compare, Verdict};
use std::os::unix::fs::DirBuilderExt;

fn main() -> anyhow::Result<()> {
    let file = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("usage: compare <store>"))?;
    let scratch = std::env::temp_dir().join(format!("store-compare-{}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&scratch)?;
    let found = compare(file.as_ref(), &scratch);
    std::fs::remove_dir_all(&scratch)?;
    let found = found?;
    for (name, verdict) in &found {
        let word = match verdict {
            Verdict::Equal => "equal",
            Verdict::Dropped => "dropped",
            Verdict::Different => "DIFFERENT",
        };
        println!("{word:<10}{name}");
    }
    let different = found.iter().filter(|f| f.1 == Verdict::Different).count();
    println!("{} compared, {different} different", found.len());
    anyhow::ensure!(
        different == 0,
        "the migrated store does not answer the same"
    );
    Ok(())
}
