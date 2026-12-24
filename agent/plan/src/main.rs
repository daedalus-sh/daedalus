//! `daedalus-plan < input.json`: the plan, or why there is none, as one JSON
//! object on stdout: `{"plan": …}` or `{"refused": ["…"]}`. A refusal is an
//! answer, so it exits 0.
use daedalus_plan::resolve::{resolve, Input};
use std::io::{stdin, stdout, Write};

fn main() -> std::io::Result<()> {
    let answer = serde_json::from_reader::<_, Input>(stdin().lock())
        .map_err(|e| vec![format!("the site's choices cannot be read: {e}")])
        .and_then(|input| resolve(&input));
    let answer = match answer {
        Ok(plan) => serde_json::json!({ "plan": plan }),
        Err(why) => serde_json::json!({ "refused": why }),
    };
    writeln!(stdout(), "{answer}")
}
