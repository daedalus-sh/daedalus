//! The game loop against an in-memory copy: the spelling of the images.
use super::super::reports::{parse, J};
use super::*;
use std::collections::BTreeMap;

fn j(text: &str) -> J {
    parse(text).expect("json")
}

#[test]
fn images_are_spelled_as_jsonb_prints_them() {
    assert_eq!(
        jsonb::text(&j(
            r#"{"key":"a","n":1,"body":{"zz":[1,2.5,null],"b":true},"at":"x"}"#
        )),
        r#"{"n": 1, "at": "x", "key": "a", "body": {"b": true, "zz": [1, 2.5, null]}}"#
    );
    assert_eq!(jsonb::numeric("1e+21"), "1000000000000000000000");
    assert_eq!(jsonb::numeric("1.5e-7"), "0.00000015");
    assert_eq!(jsonb::numeric("-2.5e+3"), "-2500");
    assert_eq!(jsonb::text(&j("1e21")), "1000000000000000000000");
    assert_eq!(jsonb::text(&j(r#""a\"\n\u0001é""#)), "\"a\\\"\\n\\u0001é\"");
    assert_eq!(
        jsonb::timestamp_micros(1_766_007_634_123_000).unwrap(),
        "2025-12-17T21:40:34.123+00:00"
    );
    assert_eq!(
        jsonb::timestamp_micros(1_766_007_634_000_000).unwrap(),
        "2025-12-17T21:40:34+00:00"
    );
    assert_eq!(
        jsonb::timestamp(1_766_007_634_120.9),
        Some(J::Str(s16("2025-12-17T21:40:34.12+00:00")))
    );
    // `real`: the float's shortest digits.
    assert_eq!(jsonb::text(&jsonb::real(123.456_789_01)), "123.45679");
    assert_eq!(jsonb::text(&jsonb::real(60.0)), "60");
}

fn get(v: &J, k: &str) -> J {
    match v {
        J::Obj(f) => at(f, k).cloned().unwrap_or(J::Null),
        _ => J::Null,
    }
}

/// The copy as maps of images by key, written as the store would.
#[derive(Default)]
pub(crate) struct Memory {
    tables: BTreeMap<&'static str, BTreeMap<String, J>>,
    pub(crate) writes: usize,
}

fn key_of(table: Table, row: &J) -> String {
    table
        .key_columns()
        .iter()
        .map(|k| jsonb::text(&get(row, k)))
        .collect::<Vec<_>>()
        .join(",")
}

impl Memory {
    pub(crate) fn of(&self, table: Table) -> Vec<&J> {
        self.tables
            .get(table.name())
            .map(|t| t.values().collect())
            .unwrap_or_default()
    }
}

impl Tables for Memory {
    fn row(&mut self, table: Table, key: &J) -> Result<Option<J>> {
        Ok(self
            .tables
            .get(table.name())
            .and_then(|t| t.get(&key_of(table, key)))
            .cloned())
    }
    fn write(&mut self, writes: Vec<Write>) -> Result<()> {
        for w in writes {
            // As the store takes them: each image as jsonb text.
            let row = parse(&jsonb::text(&w.row)).unwrap();
            let t = self.tables.entry(w.table.name()).or_default();
            if w.delete {
                t.remove(&key_of(w.table, &row));
            } else {
                t.insert(key_of(w.table, &row), row);
            }
            self.writes += 1;
        }
        Ok(())
    }
    fn fields(&mut self, table: Table, only: Option<(&str, &str)>, paths: &[&str]) -> Result<Rows> {
        let of = |row: &J, path: &str| match row {
            J::Obj(f) => at(f, path.strip_prefix("$.").unwrap()).cloned(),
            _ => None,
        };
        Ok(self
            .of(table)
            .into_iter()
            .filter(|r| only.is_none_or(|(p, v)| of(r, p) == Some(J::Str(s16(v)))))
            .map(|r| {
                paths
                    .iter()
                    .map(|p| of(r, p).map(|v| jsonb::text(&v)))
                    .collect()
            })
            .collect())
    }
    fn vendor(&mut self, _: VendorQuery) -> Option<String> {
        None
    }
}
