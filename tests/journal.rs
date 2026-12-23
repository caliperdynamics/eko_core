use anyhow::Result;
use eko_core::{
    recovery::Deleted,
    store::{Day, Op, coordinated_update, today},
};
use std::sync::Barrier;

#[test]
fn concurrent_clients_keep_both_entries() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let date = today();
    let barrier = Barrier::new(2);
    std::thread::scope(|scope| {
        for text in ["first", "second"] {
            let barrier = &barrier;
            let date = &date;
            scope.spawn(move || {
                barrier.wait();
                coordinated_update(dir, date, Op::Append(text), None, &dir.join("private"))
                    .unwrap();
            });
        }
    });
    let day = Day::load(dir, &date)?;
    assert!(day.issues.is_empty());
    assert_eq!(day.active(), vec![0, 1]);
    assert_ne!(day.entries[0]["text"], day.entries[1]["text"]);
    Ok(())
}

#[test]
fn private_recovery_and_opaque_ids() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let date = today();
    let private = dir.join("private");
    let apply = |op| coordinated_update(dir, &date, op, None, &private);
    let saved = apply(Op::Commit("morning #Light", "legacy88"))?;
    let entry = &saved.entries[0];
    let second = apply(Op::Append("second"))?;
    let edited = apply(Op::Edit("legacy88", entry, "evening"))?;
    assert_eq!(edited.entries[0]["history"][0]["text"], entry["text"]);
    assert!(apply(Op::Delete("legacy88", entry)).is_err());
    let deleted = apply(Op::Delete("legacy88", &edited.entries[0]))?;
    assert!(deleted.entries[0]["parentId"].is_null());
    assert_eq!(deleted.entries[0]["id"], second.entries[1]["id"]);
    let items = Deleted::list_in(&private)?;
    assert_eq!(items.len(), 1);
    let restored = coordinated_update(dir, &date, Op::Restore(&items[0]), None, &private)?;
    assert_eq!(restored.entries, edited.entries);
    assert!(Deleted::list_in(&private)?.is_empty());
    Ok(())
}

#[test]
fn bad_paths_and_malformed_records_are_never_written() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let recovery = dir.join("private");
    let write = |date: &str| coordinated_update(dir, date, Op::Append("test"), None, &recovery);
    assert!(write("../invalid").is_err());
    let file = dir.join(format!("{}.jsonl", today()));
    std::fs::write(&file, b"{broken")?;
    assert!(write(&today()).is_err());
    assert_eq!(std::fs::read(file)?, b"{broken");
    Ok(())
}
