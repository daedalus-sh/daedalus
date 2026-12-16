//! Merge the projected event list only into the granted game report.
use super::*;
use daedalus_queries::loki::gaming::{Game, Query};

pub(super) async fn populate(
    game: Game,
    data: &mut Value,
    prom: Option<PathBuf>,
    logs: PathBuf,
    time: Daily,
) -> Result<()> {
    ensure!(
        data["logState"] == "pending"
            && data["events"] == json!([])
            && match game {
                Game::Minecraft => data["roster"].as_array().is_some_and(|rows| rows
                    .iter()
                    .all(|r| r["name"].is_string() && r.get("lastSeen") == Some(&Value::Null))),
                Game::Factorio =>
                    data["live"].is_object()
                        && data["live"]["game"].is_null()
                        && data["live"]["since"].is_null(),
            },
        "unexpected game history"
    );
    let disabled = logs == Path::new("disabled");
    let metrics = async {
        if let Some(path) = prom {
            match game {
                Game::Minecraft => paired::Tab::Minecraft.populate(data, path, time).await?,
                Game::Factorio => instant::Tab::Factorio.populate(data, path, time).await?,
            }
        }
        Ok::<_, anyhow::Error>(())
    };
    let stats = async {
        if disabled {
            return None;
        }
        let q = Query::new(time, game);
        q.parse(&loki::request(logs, q.encode()).await?)
    };
    let (_, report) = tokio::try_join!(metrics, async { Ok::<_, anyhow::Error>(stats.await) })?;
    data["logAsOf"] = json!(time.as_of());
    data["logState"] = json!(if disabled {
        "disabled"
    } else if report.is_some() {
        "available"
    } else {
        "unavailable"
    });
    if let Some(r) = report {
        data["events"] = json!(r.events);
        match game {
            Game::Factorio => {
                if let Some((at, running)) = r.lifecycle {
                    data["live"]["game"] = json!(if running { "running" } else { "stopped" });
                    data["live"]["since"] = json!(at);
                }
            }
            Game::Minecraft => {
                for row in data["roster"].as_array_mut().context("invalid roster")? {
                    let last = ["name", "renamed"]
                        .into_iter()
                        .find_map(|key| r.seen.get(&row[key].as_str()?.to_ascii_lowercase()));
                    row["lastSeen"] = json!(last);
                }
            }
        }
    }
    Ok(())
}
