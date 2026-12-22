//! Alerts and Communications share a single monthly delivery scan. Cache
//! only the typed projection, never raw log lines or caller-specific data.
use super::*;
use daedalus_queries::loki::relay::{Delivery, Report, Source, LIMIT as MAIL_LIMIT};
use std::{collections::BTreeMap, sync::Arc, time::Instant};
use tokio::sync::Mutex;
#[derive(Clone, Copy)]
pub(in crate::service::web) enum Page {
    Alerts,
    Relay,
}
struct Entry {
    scope: [u8; 32],
    path: PathBuf,
    checked: Instant,
    value: Option<(u64, Arc<Report>)>,
    failed: bool,
}
type Slot = Mutex<Option<Entry>>;
static RELAY: Slot = Mutex::const_new(None);
static HC: Slot = Mutex::const_new(None);
static GF: Slot = Mutex::const_new(None);
struct Reading {
    state: &'static str,
    at: Option<u64>,
    value: Option<Arc<Report>>,
}
impl Entry {
    fn reading(&self) -> Reading {
        let (at, value) = self.value.clone().unzip();
        let state = match (&value, self.failed) {
            (None, _) => "unavailable",
            (Some(_), true) => "stale",
            _ => "available",
        };
        Reading { state, at, value }
    }
}
async fn load(src: Source, enabled: bool, path: &Path, time: Daily, scope: [u8; 32]) -> Reading {
    if !enabled || path == Path::new("disabled") {
        return Reading {
            state: "disabled",
            at: None,
            value: None,
        };
    }
    let slot = match src {
        Source::Relay => &RELAY,
        Source::Healthchecks => &HC,
        Source::Grafana => &GF,
    };
    let mut lock = slot.lock().await;
    if let Some(e) = lock.as_ref().filter(|e| e.scope == scope && e.path == path) {
        if e.checked.elapsed().as_secs() < if e.failed { 60 } else { 300 } {
            return e.reading();
        }
    }
    let q = src.query(time);
    let result = timeout(
        Duration::from_secs(11),
        read_fixed(path.into(), q.encode(), MAIL_LIMIT),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .and_then(|v| q.parse(&v));
    let failed = result.is_none();
    let value = result
        .map(|report| (time.as_of(), Arc::new(report)))
        .or_else(|| {
            lock.take()
                .filter(|e| e.scope == scope && e.path == path)?
                .value
                .filter(|(t, _)| time.as_of().checked_sub(*t).is_some_and(|age| age <= 3600))
        });
    lock.insert(Entry {
        scope,
        path: path.into(),
        checked: Instant::now(),
        value,
        failed,
    })
    .reading()
}

fn summary(d: &mut Value, rows: &[Delivery], now: u64) {
    let age = |item: &Delivery| now.saturating_sub(item.at) as f64 / 1000.;
    let ok = rows.iter().find(|v| v.ok());
    let sent = rows.iter().filter(|v| v.ok()).count();
    d["sent30d"] = json!(sent);
    d["failed30d"] = json!(rows.len() - sent);
    d["failing"] = json!(rows
        .first()
        .is_some_and(|v| !v.ok() && ok.is_none_or(|s| s.at < v.at)));
    d["lastSend"]=json!(ok.map(|v|json!({"agoSeconds":age(v),"unit":v.unit,"recipients":(!v.recipients.is_empty()).then(||v.recipients.join(","))})));
    d["failures"] = Value::Array(
        rows.iter()
            .filter(|v| !v.ok())
            .take(12)
            .map(|v| json!({"agoSeconds":age(v),"unit":v.unit,"error":v.error}))
            .collect(),
    );
}
fn details(data: &mut Value, rows: &[Delivery], now: u64) -> Result<()> {
    let day = |ms: u64| {
        Local
            .timestamp_millis_opt(ms as i64)
            .single()
            .map(|v| v.date_naive().to_string())
            .context("relay date")
    };
    let mut days = Vec::new();
    let mut index = BTreeMap::new();
    for i in (0..30).rev() {
        let key = day(now - i * 86_400_000)?;
        index.insert(key.clone(), days.len());
        days.push(json!({"day":key,"sent":0,"failed":0}));
    }
    let mut callers = Vec::new();
    let mut units = BTreeMap::new();
    let mut deliveries = Vec::new();
    for v in rows {
        let field = if v.ok() { "sent" } else { "failed" };
        let inc = |d: &mut Value| d[field] = json!(d[field].as_u64().unwrap_or_default() + 1);
        if let Some(&i) = index.get(&day(v.at)?) {
            inc(&mut days[i])
        }
        let i = *units.entry(&v.unit).or_insert_with(|| {
            callers
                .push(json!({"unit":v.unit,"about":v.about(),"sent":0,"failed":0,"lastAt":v.at}));
            callers.len() - 1
        });
        inc(&mut callers[i]);
        let mut delivery = serde_json::to_value(v)?;
        delivery["about"] = json!(v.about());
        delivery["ok"] = json!(v.ok());
        deliveries.push(delivery);
    }
    callers.sort_by_key(|c| {
        std::cmp::Reverse((
            c["sent"].as_u64().unwrap_or_default() + c["failed"].as_u64().unwrap_or_default(),
            c["lastAt"].as_u64(),
        ))
    });
    data["log"] = json!({"deliveries":deliveries,"capped":rows.len()==1000});
    data["days"] = Value::Array(days);
    data["callers"] = Value::Array(callers);
    Ok(())
}
pub(in crate::service::web) async fn populate(
    page: Page,
    data: &mut Value,
    path: PathBuf,
    time: Daily,
    scope: [u8; 32],
) -> Result<()> {
    let full = matches!(page, Page::Relay);
    let key = if full { "relay" } else { "mail" };
    ensure!(
        data["logState"] == "pending"
            && data[key].is_object()
            && data[key].get("sent30d") == Some(&Value::Null)
            && data[key].get("failed30d") == Some(&Value::Null)
            && data[key]["failures"] == json!([])
            && data[key]["lastSend"].is_null()
            && data[key]["failing"] == false,
        "unexpected relay summary"
    );
    if full {
        ensure!(
            data["windowDays"] == 30
                && data.get("log") == Some(&Value::Null)
                && data["days"] == json!([])
                && data["callers"] == json!([])
                && data["own"]["healthchecks"].is_null()
                && data["own"]["grafana"]["failed"].is_null()
                && data["own"]["grafana"]["lastFailure"].is_null()
                && data["own"]["hcEnabled"].is_boolean(),
            "unexpected relay data"
        )
    }
    let (mail, hc, gf) = tokio::join!(
        load(Source::Relay, true, &path, time, scope),
        load(
            Source::Healthchecks,
            full && data["own"]["hcEnabled"] == true,
            &path,
            time,
            scope
        ),
        load(
            Source::Grafana,
            full && data["own"]["grafana"].is_object(),
            &path,
            time,
            scope
        )
    );
    data["logState"] = json!(mail.state);
    data["logAsOf"] = json!(mail.at);
    if let Some(Report::Relay(rows)) = mail.value.as_deref() {
        summary(&mut data[key], rows, time.as_of() * 1000);
        if full {
            details(data, rows, time.as_of() * 1000)?
        }
    }
    if full {
        data["own"]
            .as_object_mut()
            .context("missing own mailers")?
            .remove("hcEnabled");
        data["senderLogs"] = json!({"healthchecks":{"state":hc.state,"asOf":hc.at},"grafana":{"state":gf.state,"asOf":gf.at}});
        if let Some(Report::Healthchecks { sent, failed }) = hc.value.as_deref() {
            data["own"]["healthchecks"] = json!({"sent":sent,"failed":failed})
        }
        if let Some(Report::Grafana { failed, last }) = gf.value.as_deref() {
            data["own"]["grafana"]["failed"] = json!(failed);
            data["own"]["grafana"]["lastFailure"] = json!(last)
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn one_scan_feeds_two_authorized_views_and_stale_is_explicit() {
        let dir = std::env::temp_dir().join(format!("relay-{}", OsRng.next_u64()));
        let path = dir.with_extension("sock");
        let server = tokio::net::UnixListener::bind(&path).unwrap();
        let t = Daily::now(1800000000).unwrap();
        let q = Source::Relay.query(t);
        let wire=q.project(br#"{"status":"success","data":{"resultType":"streams","result":[{"stream":{"unit":"a.service"},"values":[["1799999999000000000","host=d recipients=a,b exitcode=EX_OK"],["1799999999500000000","host=d errormsg='failed' exitcode=EX_TEMPFAIL"]]}]}}"#).unwrap();
        let reader = tokio::spawn(async move {
            let (mut client, _) = server.accept().await.unwrap();
            let mut buf = [0u8; 16];
            client.read_exact(&mut buf).await.unwrap();
            assert_eq!(buf, q.encode());
            client.write_all(&wire).await.unwrap();
        });
        let empty = json!({"sent30d":null,"failed30d":null,"lastSend":null,"failures":[],"failing":false,"identity":null});
        let mut alerts = json!({"mail":empty,"logState":"pending"});
        let mut relay = json!({"relay":empty,"logState":"pending","log":null,"windowDays":30,"days":[],"callers":[],"own":{"hcEnabled":false,"healthchecks":null,"grafana":null}});
        let (a, b) = tokio::join!(
            populate(Page::Alerts, &mut alerts, path.clone(), t, [1; 32]),
            populate(Page::Relay, &mut relay, path.clone(), t, [1; 32])
        );
        a.unwrap();
        b.unwrap();
        reader.await.unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(alerts["mail"], relay["relay"]);
        assert_eq!(alerts["mail"]["failing"], true);
        assert_eq!(alerts["mail"]["failed30d"], 1);
        assert!(alerts.get("log").is_none());
        assert_eq!(relay["log"]["deliveries"].as_array().unwrap().len(), 2);
        assert_eq!(relay["days"].as_array().unwrap().len(), 30);
        assert_eq!(relay["callers"][0]["failed"], 1);
        assert!(relay["own"].get("hcEnabled").is_none());
        assert!(populate(Page::Relay, &mut relay, path.clone(), t, [1; 32])
            .await
            .is_err());
        RELAY.lock().await.as_mut().unwrap().checked -= Duration::from_secs(301);
        assert_eq!(
            load(Source::Relay, true, &path, t, [1; 32]).await.state,
            "stale"
        );
        assert_eq!(
            load(Source::Relay, false, &path, t, [1; 32]).await.state,
            "disabled"
        );
        assert_eq!(
            load(Source::Relay, true, &path, t, [2; 32]).await.state,
            "unavailable"
        );
        assert_eq!(
            load(Source::Relay, true, &dir, t, [1; 32]).await.state,
            "unavailable"
        );
    }
}
