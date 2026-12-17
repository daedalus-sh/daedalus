//! Health › Pantry: Grocy's counts only. Product names, stock rows, chore
//! and task titles stay at the service boundary; only lengths and dates cross.
use super::projection::Projection;
use serde_json::{json, Value};

fn len(v: &Value) -> Option<usize> {
    v.as_array().map(Vec::len)
}

/// Rows whose `field` holds a day before `today` (both `YYYY-MM-DD`).
fn overdue(rows: &[Value], field: &str, today: &str) -> usize {
    rows.iter()
        .filter(|r| {
            r[field]
                .as_str()
                .map(|s| s.get(..10).unwrap_or(s))
                .is_some_and(|d| !d.is_empty() && d < today)
        })
        .count()
}

/// The five fixed GETs in volatile, system/info, stock, chores, tasks order.
/// `today` is the box's local day: Grocy states due dates in local time.
pub fn grocy(today: &str, replies: [Option<&[u8]>; 5]) -> Option<Value> {
    let [volatile, info, stock, chores, tasks] = replies;
    let mut p = Projection::default();
    let volatile = p.read("volatile", volatile, |v| {
        Some(
            [
                "missing_products",
                "due_products",
                "overdue_products",
                "expired_products",
            ]
            .map(|k| len(&v[k])),
        )
    });
    let [missing, due, late, expired] = volatile.unwrap_or_default();
    let (version, release) = p
        .read("info", info, |v| {
            let g = &v["grocy_version"];
            Some((
                g["Version"].as_str().map(str::to_owned),
                g["ReleaseDate"].as_str().map(str::to_owned),
            ))
        })
        .unwrap_or_default();
    let in_stock = p.read("stock", stock, |v| Some(len(v))).flatten();
    let chores = p.read("chores", chores, |v| {
        let rows = v.as_array()?;
        Some((
            rows.len(),
            overdue(rows, "next_estimated_execution_time", today),
        ))
    });
    let tasks = p.read("tasks", tasks, |v| {
        let rows = v.as_array()?;
        Some((
            rows.iter().filter(|t| t["done"] != 1).count(),
            overdue(rows, "due_date", today),
        ))
    });
    p.finish(json!({
        "version":version, "releaseDate":release,
        "missing":missing, "due":due, "overdue":late, "expired":expired, "inStock":in_stock,
        "chores":{"total":chores.map(|c|c.0),"overdue":chores.map(|c|c.1)},
        "tasks":{"total":tasks.map(|t|t.0),"overdue":tasks.map(|t|t.1)},
    }))
}

/// Health › Record: the getbased knowledge base's unauthenticated /health,
/// readiness and chunk count only.
pub fn rag(health: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let health = p.read("health", health, |v| {
        Some(
            json!({"ready": v["rag_ready"] == true, "chunks": match v.get("chunks") {
                None | Some(Value::Null) => json!(0),
                Some(n) if n.is_number() => n.clone(),
                Some(_) => return None,
            }}),
        )
    });
    p.finish(json!({ "health": health }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_only_and_local_day() {
        let v = grocy(
            "2024-03-01",
            [
                Some(br#"{"missing_products":[{"name":"private"}],"due_products":[]}"#),
                Some(br#"{"grocy_version":{"Version":"4.5.0","ReleaseDate":"2025-01-01"},"php_version":"private"}"#),
                Some(br#"[{"product":{"name":"private"}}]"#),
                Some(br#"[{"next_estimated_execution_time":"2024-02-29 10:00:00","chore_name":"private"},{"next_estimated_execution_time":"2024-03-01 00:00:00"}]"#),
                None,
            ],
        )
        .unwrap();
        assert!(!v.to_string().contains("private"));
        assert_eq!(v["unavailable"], json!(["tasks"]));
        assert_eq!(v["data"]["chores"], json!({"total":2,"overdue":1}));
        assert_eq!(v["data"]["missing"], 1);
        assert_eq!(v["data"]["overdue"], Value::Null);
    }
}
