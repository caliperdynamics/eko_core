//! Pure, destination-first merge. Nothing is written until every day passes preflight.
use crate::store::{Day, date, strval};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Write};

pub fn checked_day(name: &str, bytes: &[u8]) -> Result<Day> {
    date(name)?;
    let day = Day::parse(name, bytes.to_vec());
    ensure!(
        day.issues.is_empty(),
        "{name} contains invalid journal records. Check it with eko doctor."
    );
    Ok(day)
}

fn records(day: &Day) -> impl Iterator<Item = serde_json::Result<Value>> {
    day.raw
        .split(|b| *b == b'\n')
        .filter(|line| !line.trim_ascii().is_empty())
        .skip(1)
        .map(serde_json::from_slice)
}

/// Both inputs must have passed checked_day. Keep the destination's active path
/// and header. Independent roots stay independent. Never infer a parent by time.
pub fn combine(source: &Day, dest: &Day) -> Result<Day> {
    let d = &dest.date;
    ensure!(
        source.date == *d && source.issues.is_empty() && dest.issues.is_empty(),
        "Incompatible days"
    );
    let mut raw = dest.raw.clone();
    if let Some(link) = source.header.get("continuedFrom") {
        if let Some(other) = dest.header.get("continuedFrom") {
            ensure!(link == other, "{d} has conflicting midnight links.");
        } else {
            let mut header = dest.header.clone();
            header["continuedFrom"] = link.clone();
            let mut out = format!("{header}\n").into_bytes();
            if let Some(i) = raw.iter().position(|b| *b == b'\n') {
                out.extend_from_slice(&raw[i + 1..]);
            }
            raw = out;
        }
    }
    let mut ids = HashMap::new();
    for record in records(dest) {
        let v = record?;
        if let Some(id) = v["id"].as_str() {
            ids.insert(id.to_owned(), v);
        }
    }
    let mut appended = false;
    for record in records(source) {
        let v = record?;
        if v["type"] == "cursor" {
            continue;
        }
        let key = strval(&v["id"]);
        if let Some(existing) = ids.get(key) {
            ensure!(
                existing == &v,
                "{d} has different versions of ID {key}. Resolve them before merging."
            );
            continue;
        }
        if !raw.ends_with(b"\n") {
            raw.push(b'\n');
        }
        writeln!(raw, "{v}")?;
        appended |= v["type"] == "entry";
    }
    if appended {
        let leaf = if dest.entries.is_empty() {
            &source.leaf
        } else {
            &dest.leaf
        };
        let cursor = json!({"type":"cursor","leafId":leaf,"ts":crate::store::stamp()});
        writeln!(raw, "{cursor}")?;
    }
    let merged = checked_day(d, &raw)?;
    for (key, label) in &dest.labels {
        ensure!(
            merged.labels.get(key) == Some(label),
            "{d} has conflicting branch labels."
        );
    }
    for (key, label) in &source.labels {
        ensure!(
            merged.labels.get(key) == Some(label),
            "{d} has conflicting branch labels."
        );
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATE: &str = "2026-12-23";
    const TS: &str = "2026-12-23T12:00:00+05:30";
    fn entry(id: &str, parent: Value) -> Value {
        json!({"type":"entry","id":id,"ts":TS,"text":id,"tags":[],"parentId":parent})
    }
    fn day(records: Vec<Value>) -> Day {
        let header =
            json!({"type":"day","schema":"eko/v1","date":DATE,"tz":"+05:30","createdAt":TS});
        let bytes = std::iter::once(header)
            .chain(records)
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        checked_day(DATE, bytes.as_bytes()).unwrap()
    }
    #[test]
    fn independent_roots_and_shared_ancestry() {
        let root = entry("root", Value::Null);
        let dest = day(vec![root.clone(), entry("mac", json!("root"))]);
        let mut child = entry("phone", json!("root"));
        child["history"] = json!([{"ts":TS,"text":"earlier"}]);
        let source = day(vec![
            root,
            child.clone(),
            entry("other", Value::Null),
            json!({"type":"label","id":"label","ts":TS,"targetId":"phone","label":"ideas"}),
        ]);
        let merged = combine(&source, &dest).unwrap();
        assert_eq!(merged.entries.len(), 4);
        assert_eq!(merged.entries[2], child);
        assert_eq!(merged.active(), [0, 1]);
        assert_eq!(merged.label(2), "ideas");
        assert_eq!(merged.branches(), 3);
        assert_eq!(combine(&source, &merged).unwrap().raw, merged.raw);
    }
    #[test]
    fn divergent_entries_and_invalid_data_are_rejected() {
        let mut v = entry("same", Value::Null);
        let dest = day(vec![v.clone()]);
        v["text"] = json!("different");
        assert!(combine(&day(vec![v]), &dest).is_err());
        assert!(checked_day(DATE, b"{}").is_err());
    }
}
