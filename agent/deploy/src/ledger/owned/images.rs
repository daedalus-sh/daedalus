//! Keep the original JSONB text, including microseconds, nullable values
//! and legacy-only fields. A Rust edit overlays only changed columns.
use super::*;
use rusqlite::types::ValueRef;
use serde_json::Map;
use std::collections::BTreeMap;

pub(super) const TYPED: [Table; 3] = [Table::Deployments, Table::Builds, Table::GithubDeliveries];

fn column(key: &str, v: ValueRef) -> Result<Value> {
    Ok(match v {
        ValueRef::Null => Value::Null,
        ValueRef::Text(t) => {
            let s = std::str::from_utf8(t)?;
            if matches!(
                key,
                "detected" | "checks" | "timings" | "facts" | "warnings"
            ) {
                serde_json::from_str(s)?
            } else {
                s.into()
            }
        }
        ValueRef::Integer(i) if key == "reported" => Value::Bool(i != 0),
        ValueRef::Integer(i) if key.ends_with("_at") => {
            ensure!(
                chrono::DateTime::from_timestamp_millis(i).is_some(),
                "invalid deploy timestamp"
            );
            crate::builds::iso(i).into()
        }
        ValueRef::Integer(i) => i.into(),
        ValueRef::Real(n)
            if key == "size_bytes" && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 =>
        {
            (n as i64).into()
        }
        _ => anyhow::bail!("unrepresentable deploy column"),
    })
}

pub(super) fn typed(db: &Connection, t: Table) -> Result<BTreeMap<String, Value>> {
    let mut stmt = db.prepare(match t {
        Table::Deployments => "SELECT * FROM deploy_deployments",
        Table::Builds => "SELECT * FROM deploy_builds",
        Table::GithubDeliveries => {
            "SELECT id,event,action,outcome,received_at FROM deploy_deliveries"
        }
        _ => anyhow::bail!("not a ledger table"),
    })?;
    let columns: Vec<_> = stmt.column_names().into_iter().map(str::to_owned).collect();
    let mut rows = stmt.query([])?;
    let mut records = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let mut map = Map::new();
        for (i, k) in columns.iter().enumerate() {
            if k != "app" {
                map.insert(k.clone(), column(k, row.get_ref(i)?)?);
            }
        }
        let v = Value::Object(map);
        records.insert(t.key(&v)?, v);
    }
    Ok(records)
}

impl Ledger {
    pub(super) fn images(&self) -> Result<Rows> {
        let mut all = Rows::default();
        for (t, out) in Table::ALL.into_iter().zip(&mut all) {
            let mut typed = if TYPED.contains(&t) {
                Some(typed(&self.db, t)?)
            } else {
                None
            };
            let mut stmt = self
                .db
                .prepare("SELECT id,image,projected FROM deploy_source WHERE name=? ORDER BY id")?;
            let mut rows = stmt.query([t.name()])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let raw: String = row.get(1)?;
                let mut image: Value = serde_json::from_str(&raw)?;
                ensure!(t.key(&image)? == id, "deploy image identity mismatch");
                let Some(current) = &mut typed else {
                    out.push(raw);
                    continue;
                };
                let Some(v) = current.remove(&id) else {
                    continue;
                };
                let base: Value = serde_json::from_str(&row.get::<_, String>(2)?)?;
                if v == base {
                    out.push(raw);
                    continue;
                }
                for (k, value) in v.as_object().context("invalid typed row")? {
                    if base.get(k) != Some(value) {
                        image[k] = value.clone();
                    }
                }
                out.push(image.to_string());
            }
            if let Some(rest) = typed {
                out.extend(rest.into_values().map(|v| v.to_string()));
            }
        }
        Ok(all)
    }
}
