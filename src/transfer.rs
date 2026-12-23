//! Desktop directory changes. iOS coordinates file-provider access in Swift.
use crate::{
    config::*,
    merge::{checked_day, combine},
    store::strval,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

type Files = BTreeMap<String, Vec<u8>>;
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Switch,
    Move,
    Merge,
}
pub struct Plan {
    source: PathBuf,
    pub destination: PathBuf,
    original: Files,
    existing: Files,
    changes: Files,
    pub counts: [usize; 2],
    pub added: usize,
    move_issue: Option<String>,
    merge_issue: Option<String>,
}

fn snapshot(dir: &Path) -> Result<Files> {
    if !dir.try_exists()? {
        return Ok(Files::new());
    }
    let pattern = regex::Regex::new(r"^\.?[0-9]{4}-[0-9]{2}-[0-9]{2}\.jsonl(\.icloud)?$")?;
    let mut result = Files::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        let Some(name) = name.to_str().filter(|s| pattern.is_match(s)) else {
            continue;
        };
        ensure!(
            !name.ends_with(".icloud"),
            "Download {name} before transferring"
        );
        if name.starts_with('.') {
            continue;
        }
        ensure!(item.file_type()?.is_file(), "Check file type of {name}");
        result.insert(name[..10].into(), fs::read(item.path())?);
    }
    Ok(result)
}
impl Plan {
    pub fn preview(src: &Path, dst: &Path) -> Result<Self> {
        ensure!(src.is_dir(), "Source folder unavailable");
        ensure!(
            !dst.try_exists()? || src.canonicalize()? != dst.canonicalize()?,
            "This journal is already open"
        );
        let original = snapshot(src)?;
        let existing = snapshot(dst)?;
        let mut changes = Files::new();
        let mut counts = [0; 2];
        let mut ids = HashMap::new();
        let mut added = 0;
        let mut move_issue = original
            .is_empty()
            .then(|| "No daily files to move.".to_owned());
        let mut merge_issue = None;
        for (i, files) in [&existing, &original].into_iter().enumerate() {
            for (date, raw) in files {
                let day = checked_day(date, raw)?;
                counts[i] += day.entries.len();
                for entry in &day.entries {
                    if let Ok(id) = uuid::Uuid::parse_str(strval(&entry["id"]))
                        && let Some(other) = ids.insert(id, date)
                        && date != other
                    {
                        move_issue = Some(format!("Duplicate ID on {other} and {date}."));
                        merge_issue = move_issue.clone();
                    }
                }
                if i == 0 {
                    continue;
                }
                if let Some(before) = existing.get(date) {
                    move_issue
                        .get_or_insert_with(|| format!("Both journals contain {date}.jsonl."));
                    let dest = checked_day(date, before)?;
                    match combine(&day, &dest) {
                        Ok(after) if after.raw != *before => {
                            added += after.entries.len() - dest.entries.len();
                            changes.insert(date.clone(), after.raw);
                        }
                        Ok(_) => {}
                        Err(e) => merge_issue = Some(e.to_string()),
                    }
                } else {
                    added += day.entries.len();
                    changes.insert(date.clone(), raw.clone());
                }
            }
        }
        if changes.is_empty() && merge_issue.is_none() {
            merge_issue = Some("No changes to merge.".into())
        }
        Ok(Self {
            source: src.into(),
            destination: dst.into(),
            original,
            existing,
            changes,
            counts,
            added,
            move_issue,
            merge_issue,
        })
    }

    pub fn issue(&self, action: Action) -> Option<&str> {
        match action {
            Action::Switch => None,
            Action::Move => self.move_issue.as_deref(),
            Action::Merge => self.merge_issue.as_deref(),
        }
    }

    pub fn apply(&self, action: Action) -> Result<()> {
        if let Some(issue) = self.issue(action) {
            anyhow::bail!("{issue}")
        }
        let cfg = config_path()?;
        let _guard = lock(
            &cfg.parent()
                .context("No config directory")?
                .join(".eko-move.lock"),
            false,
        )?;
        ensure!(
            configured()?.as_ref() == Some(&self.source),
            "Directory changed. Reopen Eko."
        );
        let to = &self.destination;
        ensure!(
            snapshot(&self.source)? == self.original && snapshot(to)? == self.existing,
            "Journal changed. Go back and review again."
        );
        fs::create_dir_all(to)?;
        ensure!(
            self.source.canonicalize()? != to.canonicalize()?,
            "This journal is already open"
        );
        if action != Action::Merge {
            migrate_locked(
                &cfg,
                (action == Action::Move).then_some(self.source.as_path()),
                to,
            )?;
            return Ok(());
        }
        let mut written = Vec::new();
        let publish = (|| -> Result<()> {
            for (date, bytes) in &self.changes {
                let path = to.join(format!("{date}.jsonl"));
                let old = self.existing.get(date);
                if let Some(before) = old {
                    replace(&path, bytes, Some(before))?;
                } else {
                    let mut tmp = NamedTempFile::new_in(to)?;
                    tmp.write_all(bytes)?;
                    tmp.as_file().sync_all()?;
                    tmp.persist_noclobber(&path)?;
                }
                written.push((path, bytes, old));
            }
            for (path, bytes, _) in &written {
                ensure!(
                    fs::read(path)? == **bytes,
                    "Destination changed during merge."
                )
            }
            ensure!(
                snapshot(&self.source)? == self.original,
                "Source changed during merge."
            );
            migrate_locked(&cfg, None, to)?;
            Ok(())
        })();
        if publish.is_err() && configured()?.as_ref() == Some(&self.source) {
            for (path, bytes, old) in written.into_iter().rev() {
                ensure!(
                    fs::read(&path)? == *bytes,
                    "Source kept. Review changed files in destination."
                );
                if let Some(data) = old {
                    replace(&path, data, Some(bytes))?
                } else {
                    fs::remove_file(path)?
                }
            }
            sync_dir(to)?;
        }
        publish
    }
}
