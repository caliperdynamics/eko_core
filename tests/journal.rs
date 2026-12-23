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

#[test]
fn skip_only_leading_blank_lines_on_save() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let date = today();
    let apply = |op| coordinated_update(dir, &date, op, None, &dir.join("private"));
    assert!(apply(Op::Append("\n \t\r\n")).is_err());
    assert!(!dir.join(format!("{date}.jsonl")).exists());
    let input = "\n \r\n\t\u{2028}  Hello\n\n  world";
    let saved = apply(Op::Commit(input, "entry1"))?;
    assert_eq!(saved.entries[0]["text"], "  Hello\n\n  world");
    assert_eq!(apply(Op::Commit(input, "entry1"))?.raw, saved.raw);
    let edit = apply(Op::Edit("entry1", &saved.entries[0], "\r\n\tNext"))?;
    assert_eq!(edit.entries[0]["text"], "\tNext");
    assert_eq!(
        edit.entries[0]["history"][0]["text"],
        saved.entries[0]["text"]
    );
    assert_eq!(
        apply(Op::Append("  No newline"))?.entries[1]["text"],
        "  No newline"
    );
    Ok(())
}

#[test]
fn permanent_deletion_targets_one_recovery_record() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let private = dir.join("private");
    let d = today();
    let apply = |op| coordinated_update(dir, &d, op, None, &private);
    let parent = apply(Op::Commit("parent", "parent"))?.entries.remove(0);
    let child = apply(Op::Commit("child", "child"))?.entries.remove(1);
    apply(Op::Delete("child", &child))?;
    let empty = apply(Op::Delete("parent", &parent))?;
    let mut items = Deleted::list_in(&private)?;
    let parent = items.remove(
        items
            .iter()
            .position(|i| i.data["entry"]["id"] == "parent")
            .unwrap(),
    );
    let child = &items[0];
    assert!(apply(Op::Restore(child)).is_err());
    parent.purge()?;
    assert!(parent.purge().is_err());
    assert!(apply(Op::Restore(&parent)).is_err());
    assert_eq!(Day::load(dir, &d)?.raw, empty.raw);
    assert_eq!(Deleted::list_in(&private)?.len(), 1);
    let restored = apply(Op::Restore(child))?;
    assert_eq!(restored.entries[0]["text"], "child");
    assert!(Deleted::list_in(&private)?.is_empty());
    Ok(())
}
