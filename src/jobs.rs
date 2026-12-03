//! Read-only observations from Claude Code's background job manager. A job is not a process:
//! it can describe a wait without a pid, or outlive the transcript it used to manage.

use crate::discover::{self, Row, Source};
use crate::model::Item;
use crate::safety::sanitize;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const WEEK: i64 = 7 * 86_400_000;
pub const OPEN: &str = "open it with: claude agents";
pub const MANAGED: &str = "managed by claude agents";

#[derive(Clone, Debug, serde::Serialize)]
pub struct Background {
    pub state: String,
    pub waiting_for: Option<String>,
}

impl Background {
    pub fn running(&self) -> bool {
        matches!(self.state.as_str(), "running" | "blocked")
    }

    pub fn label(&self) -> String {
        match self.state.as_str() {
            "blocked" => "◆ waiting on you (background)".into(),
            "running" => "◉ running (background)".into(),
            "failed" => "✗ failed (background)".into(),
            other => format!("{other} (background)"),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    session_id: Option<String>,
    resume_session_id: Option<String>,
    updated_at: String,
    state: String,
    needs: Option<String>,
}

struct Job {
    ids: [Option<String>; 2],
    updated: i64,
    background: Background,
}

fn read(path: &Path) -> Option<Job> {
    let r: Record = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let updated = chrono::DateTime::parse_from_rfc3339(&r.updated_at)
        .ok()?
        .timestamp_millis();
    let line = |s: &str| sanitize(s).split_whitespace().collect::<Vec<_>>().join(" ");
    let state = line(&r.state);
    if state.is_empty() {
        return None;
    }
    let waiting_for = (state == "blocked").then(|| {
        r.needs
            .as_deref()
            .map(line)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "reason not reported".into())
    });
    Some(Job {
        ids: [r.session_id, r.resume_session_id],
        updated,
        background: Background { state, waiting_for },
    })
}

#[derive(Default)]
struct Cache(BTreeMap<PathBuf, (SystemTime, Option<Job>)>);

impl Cache {
    fn refresh(&mut self, root: &Path) {
        let mut next = BTreeMap::new();
        if let Ok(dirs) = fs::read_dir(root) {
            for dir in dirs
                .flatten()
                .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
            {
                let path = dir.path().join("state.json");
                let Ok(meta) = path.symlink_metadata() else {
                    continue;
                };
                let Ok(stamp) = meta.modified() else { continue };
                if !meta.is_file() || meta.len() > 1024 * 1024 {
                    continue;
                }
                let entry = self
                    .0
                    .remove(&path)
                    .filter(|(old, _)| *old == stamp)
                    .unwrap_or_else(|| (stamp, read(&path)));
                next.insert(path, entry);
            }
        }
        self.0 = next;
    }

    fn join(&self, rows: Option<&[Row]>, now: i64) -> HashMap<String, Background> {
        let mut jobs = self
            .0
            .values()
            .filter_map(|(_, j)| j.as_ref())
            .filter(|j| (now - WEEK..=now).contains(&j.updated))
            .peekable();
        if jobs.peek().is_none() {
            return HashMap::new();
        }
        // A layout/kill with no catalog need not scan any transcript if no job can apply.
        let rows = rows.map_or_else(
            || Cow::Owned(discover::scan(&discover::projects_root())),
            Cow::Borrowed,
        );
        let mut transcripts = HashMap::new();
        for r in rows.iter().filter(|r| r.source == Source::Claude) {
            transcripts
                .entry(&r.id)
                .and_modify(|t: &mut i64| *t = (*t).max(r.mtime))
                .or_insert(r.mtime);
        }
        let mut matches: HashMap<&String, &Job> = HashMap::new();
        for j in jobs {
            // Prefer the native session; use the resume id only if that transcript is absent.
            let Some((id, mtime)) = j
                .ids
                .iter()
                .flatten()
                .find_map(|id| transcripts.get(id).map(|t| (id, t)))
            else {
                continue;
            };
            if j.updated >= *mtime && matches.get(id).is_none_or(|old| j.updated > old.updated) {
                matches.insert(id, j);
            }
        }
        matches
            .into_iter()
            .map(|(id, j)| (id.clone(), j.background.clone()))
            .collect()
    }
}

/// Match fresh jobs against an existing catalog, or discover local transcripts if needed.
pub fn snapshot(rows: Option<&[Row]>) -> HashMap<String, Background> {
    if discover::host().is_some() || std::env::var_os("SESSIO_AGENTS").is_some_and(|v| v == "0") {
        return HashMap::new();
    }

    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Mutex::default).lock().expect("job scan");
    cache.refresh(&discover::local_claude_home().join("jobs"));
    cache.join(rows, crate::model::now_ms())
}

/// Actions without an already-loaded catalog still need the same freshness and identity checks.
pub fn local_snapshot() -> HashMap<String, Background> {
    snapshot(None)
}

pub fn annotate(items: &mut [Item], rows: &[Row]) {
    let jobs = snapshot(Some(rows));
    for it in items.iter_mut().filter(|it| it.source == Source::Claude) {
        it.background = jobs.get(&it.id).cloned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_mtime_reuses_parse_and_deletion_drops_it() {
        let root = std::env::temp_dir().join(format!("sessio-job-cache-{}", std::process::id()));
        let dir = root.join("sample");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        fs::write(
            &file,
            r#"{"state":"running","sessionId":"sample","updatedAt":"2026-01-02T03:04:05Z"}"#,
        )
        .unwrap();
        let mut cache = Cache::default();
        cache.refresh(&root);
        let stamp = cache.0[&file].0;
        fs::write(dir.join("sample.jsonl"), "").unwrap();
        let mut rows = discover::scan(&root);
        let updated = cache.0[&file].1.as_ref().unwrap().updated;
        rows[0].mtime = updated;
        assert!(cache
            .join(Some(&rows), updated + WEEK)
            .contains_key("sample"));
        assert!(cache.join(Some(&rows), updated + WEEK + 1).is_empty());
        rows[0].mtime += 1;
        assert!(cache.join(Some(&rows), updated + 1).is_empty());
        fs::write(&file, b"{").unwrap();
        let f = fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(stamp).unwrap();
        cache.refresh(&root);
        assert!(
            cache.0[&file].1.is_some(),
            "same stamp must not reparse changed bytes"
        );
        f.set_modified(stamp + std::time::Duration::from_secs(2))
            .unwrap();
        cache.refresh(&root);
        assert!(
            cache.0[&file].1.is_none(),
            "a partial rewrite must not preserve old state"
        );
        fs::remove_dir_all(&root).unwrap();
        cache.refresh(&root);
        assert!(cache.0.is_empty());
    }
}
