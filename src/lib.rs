pub mod config;
pub mod recovery;
pub mod store;
use anyhow::{Context, Result};
use store::{date, today};
pub fn range(s: &str) -> Result<(String, String)> {
    let now = chrono::Local::now().date_naive();
    if let Some((a, b)) = s.split_once("..") {
        date(a)?;
        date(b)?;
        return Ok((a.min(b).into(), a.max(b).into()));
    }
    if let Some(num) = s.strip_suffix(['d', 'D']) {
        let start = now
            .checked_sub_days(chrono::Days::new(num.parse::<u64>()?.saturating_sub(1)))
            .context("Date out of range")?;
        return Ok((start.to_string(), today()));
    }
    let d = match s {
        "today" => today(),
        "yesterday" => now.pred_opt().unwrap().to_string(),
        _ => date(s)?.to_string(),
    };
    Ok((d.clone(), d))
}
pub mod merge;
pub mod transfer;
