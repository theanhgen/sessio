//! Transcript discovery. Port of the `load()` scan in bin/sessio.mjs:235-253.

use std::fs;
use std::path::{Path, PathBuf};

/// Scan the 300 most-recent sessions; plenty for getting back into recent work.
pub const CAP: usize = 300;

/// Which agent wrote a session. Claude Code is the original and the default; GitHub Copilot CLI
/// sessions come from `~/.copilot/session-state` (see `copilot.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Source {
    #[default]
    Claude,
    Copilot,
    Codex,
    Agy,
}

impl Source {
    /// The stable name used in `--json` output and in the UI tag.
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Claude => "claude",
            Source::Copilot => "copilot",
            Source::Codex => "codex",
            Source::Agy => "agy",
        }
    }

    pub fn qualified(self, id: &str) -> String {
        format!("{}:{id}", self.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    /// Transcript uuid — the argument to `claude --resume`.
    pub id: String,
    /// Cache/archive key: path relative to the projects root (`<dir>/<id>.jsonl`).
    pub key: String,
    pub file: PathBuf,
    /// Whole milliseconds. The JS carries `mtimeMs` as a float; the dump rounds it, so
    /// stat precision and float formatting can't produce spurious oracle diffs.
    pub mtime: i64,
    pub size: u64,
    /// The project directory's basename, e.g. `-Users-me-work-thing`. A Copilot session has no
    /// such folder; the model derives one from its cwd.
    pub dir: String,
    pub source: Source,
    /// An agy row comes from the shared catalog, even when its native body file is absent.
    pub summary: Option<Box<crate::agy::Summary>>,
}

impl Row {
    pub fn head(&self) -> crate::parse::Head {
        match self.source {
            Source::Claude => crate::parse::head(&self.file),
            Source::Copilot => crate::copilot::head(&self.file),
            Source::Codex => crate::codex::head(&self.file),
            Source::Agy => crate::parse::Head {
                custom: self.summary.as_ref().and_then(|s| s.title.clone()),
                cwd: self.summary.as_ref().and_then(|s| s.cwd.clone()),
                ..Default::default()
            },
        }
    }
}

pub(crate) fn valid_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

/// The other machine this process reads, when it was started with `--host <name>`. Set once,
/// before anything is loaded; every root below follows it.
static HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Read `name`'s pulled transcripts instead of this machine's, for the rest of the process.
/// Refuses a name `sessions pull` would never have written, and a second, different host.
pub fn set_host(name: &str) -> Result<(), String> {
    if !valid_host(name) {
        return Err(format!("'{name}' is not a host name (letters, digits, '.', '_', '-')"));
    }
    HOST.set(name.to_string()).or_else(|was| if was == name { Ok(()) } else { Err("--host given twice".into()) })
}

/// The host set by `set_host`; `None` means this machine.
pub fn host() -> Option<&'static str> {
    HOST.get().map(String::as_str)
}

/// An ssh host alias sessio will put on a command line and in a path: no leading `-` (so it can
/// never be read as an option), no `/` or `..` (so it can never leave the hosts folder).
pub fn valid_host(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !name.contains("..")
        && name.len() <= 64
}

/// This machine's `~/.claude`, honouring `CLAUDE_CONFIG_DIR`, whatever `--host` says.
pub fn local_claude_home() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".claude")))
        .unwrap_or_else(|| PathBuf::from(".claude"))
}

/// Where `sessions pull <name>` keeps its copy: `<claude-home>/.sessio/hosts/<name>`, laid out
/// like a `~/.claude` so everything that reads one reads the other.
pub fn host_home(name: &str) -> PathBuf {
    local_claude_home().join(".sessio").join("hosts").join(name)
}

/// The `~/.claude` this process reads: this machine's, or under `--host` the pulled copy.
pub fn claude_home() -> PathBuf {
    match host() {
        Some(h) => host_home(h),
        None => local_claude_home(),
    }
}

/// `~/.claude/projects`, honouring `CLAUDE_CONFIG_DIR` and `--host`.
///
/// The JS hardcodes `~/.claude` (bin/sessio.mjs:15), so an instance that relocates the agent's
/// config dir sees an empty list. Fixed here; the oracle is run with the variable unset, where
/// both implementations agree.
pub fn projects_root() -> PathBuf {
    claude_home().join("projects")
}

/// One level of directories, then `*.jsonl` inside each — the JS walks exactly this shape,
/// so nested transcripts are invisible to both implementations.
pub fn scan(root: &Path) -> Vec<Row> {
    let mut rows = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return rows; // ENOENT is the empty state, not an error
    };
    for entry in entries.flatten() {
        let dir_path = entry.path();
        match fs::metadata(&dir_path) {
            Ok(meta) if meta.is_dir() => {}
            _ => continue,
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        let Ok(files) = fs::read_dir(&dir_path) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".jsonl") {
                continue;
            }
            let path = file.path();
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let id = name[..name.len() - 6].to_string();
            rows.push(Row {
                key: format!("{dir_name}/{name}"),
                id,
                mtime: mtime_ms(&meta),
                size: meta.len(),
                file: path,
                dir: dir_name.clone(),
                source: Source::Claude,
                summary: None,
            });
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.mtime));
    rows
}

/// Every session from every source, newest first: Claude Code's transcripts and, when
/// `~/.copilot` exists, Copilot CLI's. One list, so the cap is shared by recency rather than
/// split per source.
pub fn scan_all() -> Vec<Row> {
    let mut rows = scan(&projects_root());
    // `pull` copies Claude Code transcripts only; this machine's Copilot sessions are not the
    // other machine's.
    if host().is_none() {
        rows.extend(crate::copilot::scan(&crate::copilot::root()));
        rows.extend(crate::codex::scan(&crate::codex::home().join("sessions")));
        #[cfg(not(target_arch = "wasm32"))]
        rows.extend(crate::agy::scan());
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.mtime));
    rows
}

/// The archive/search key of a transcript file, whichever source it belongs to.
pub fn key_for_file(file: &Path) -> Option<String> {
    let claude = projects_root();
    if host().is_some() {
        return file
            .strip_prefix(claude)
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
    }
    key_for_file_in(file, &claude, &crate::copilot::root())
        .or_else(|| {
            crate::codex::key_for(
                file.strip_prefix(crate::codex::home().join("sessions"))
                    .ok()?,
            )
        })
        .or_else(|| {
            let id = file
                .strip_prefix(crate::agy::catalog_path()?)
                .ok()?
                .to_str()?;
            valid_uuid(id).then(|| format!("agy/{id}"))
        })
}

pub fn key_for_file_in(file: &Path, claude: &Path, copilot: &Path) -> Option<String> {
    if let Ok(rel) = file.strip_prefix(claude) {
        return Some(rel.to_string_lossy().into_owned());
    }
    crate::copilot::key_for(file.strip_prefix(copilot).ok()?)
}

pub(crate) fn mtime_ms(meta: &fs::Metadata) -> i64 {
    use std::time::UNIX_EPOCH;
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| {
            // Round to whole ms the same way `Math.round(mtimeMs)` does in the dump.
            let ms = d.as_secs() as i128 * 1000 + d.subsec_nanos() as i128 / 1_000_000;
            let rem = d.subsec_nanos() % 1_000_000;
            (ms + if rem >= 500_000 { 1 } else { 0 }) as i64
        })
        .unwrap_or(0)
}

/// Separate newest-first budgets: a burst of helpers cannot evict ordinary sessions.
/// Pins, exact refs and content matches may explicitly add rows beyond either cap.
pub fn select(rows: &[Row], cap: usize, extra: &[PathBuf]) -> Vec<Row> {
    let mut selected = browse_rows(rows, cap);
    if !extra.is_empty() {
        let paths: std::collections::HashSet<_> = extra.iter().collect();
        // A text hit may be an older rollout for the same thread. Load the displayed row even
        // when neither copy made the browse cap.
        let root = crate::codex::home().join("sessions");
        let codex: std::collections::HashSet<_> = extra
            .iter()
            .filter_map(|p| crate::codex::key_for(p.strip_prefix(&root).ok()?))
            .collect();
        let have: std::collections::HashSet<&Path> =
            selected.iter().map(|r| r.file.as_path()).collect();
        let add: Vec<Row> = rows
            .iter()
            .filter(|r| {
                !have.contains(r.file.as_path())
                    && (paths.contains(&r.file)
                        || (r.source == Source::Codex && codex.contains(&r.key)))
            })
            .cloned()
            .collect();
        selected.extend(add);
    }
    selected.sort_by_key(|r| std::cmp::Reverse(r.mtime));
    selected
}

fn browse_rows(rows: &[Row], cap: usize) -> Vec<Row> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    if rows.len() <= cap {
        return rows.to_vec();
    }
    // The catalog already carries agy titles. Only Codex needs a header read to classify;
    // keep just its result across refreshes, never old prompts or complete rollouts.
    type Origins = HashMap<PathBuf, (i64, u64, bool)>;
    static ORIGINS: OnceLock<Mutex<Origins>> = OnceLock::new();
    let cache = ORIGINS.get_or_init(Mutex::default);
    let known = std::mem::take(&mut *cache.lock().unwrap());
    let mut next = Origins::new();
    let (mut ordinary, mut helpers) = (0, 0);
    let mut selected = Vec::new();
    for row in rows {
        if ordinary == cap && helpers == cap {
            break;
        }
        let helper = match row.source {
            Source::Agy => row.summary.as_ref().is_some_and(|s| s.title.is_none()),
            Source::Codex => {
                let helper = known
                    .get(&row.file)
                    .filter(|(m, s, _)| *m == row.mtime && *s == row.size)
                    .map_or_else(|| crate::codex::is_helper(&row.file), |(_, _, h)| *h);
                next.insert(row.file.clone(), (row.mtime, row.size, helper));
                helper
            }
            _ => false,
        };
        let count = if helper { &mut helpers } else { &mut ordinary };
        if *count < cap {
            *count += 1;
            selected.push(row.clone());
        }
    }
    *cache.lock().unwrap() = next;
    selected
}

/// Fallback project label when no session in the directory recorded a cwd.
/// Port of `proj()` at bin/sessio.mjs:56.
pub fn decode_dir_label(dir: &str) -> String {
    let stripped = strip_user_prefix(dir);
    let parts: Vec<&str> = stripped.split('-').collect();
    let tail = if parts.len() > 2 {
        &parts[parts.len() - 2..]
    } else {
        &parts[..]
    };
    tail.join("/")
}

/// `d.replace(/^-Users-[^-]+-/, '')`
fn strip_user_prefix(dir: &str) -> &str {
    let Some(rest) = dir.strip_prefix("-Users-") else {
        return dir;
    };
    match rest.find('-') {
        Some(idx) if idx > 0 => &rest[idx + 1..],
        _ => dir,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_cannot_be_options_or_paths() {
        for ok in ["lansium", "Elaeis", "mac-mini.local", "a_b", "x1"] {
            assert!(valid_host(ok), "{ok}");
        }
        for bad in ["", "-oProxyCommand=x", ".", "..", "a/b", "a..b", "user@host", "a b", "é"] {
            assert!(!valid_host(bad), "{bad}");
        }
    }

    #[test]
    fn decodes_dir_labels_like_the_js() {
        assert_eq!(decode_dir_label("-Users-me-Desktop-bitbybit-02-personal-sessio"), "personal/sessio");
        assert_eq!(decode_dir_label("-Users-me-work"), "work");
        assert_eq!(decode_dir_label("-opt-src-thing"), "src/thing");
    }

    #[test]
    fn select_keeps_extras_beyond_the_cap() {
        let rows: Vec<Row> = (0..301)
            .map(|i| Row {
                id: i.to_string(),
                key: format!("d/{i}.jsonl"),
                file: PathBuf::from(format!("/t/{i}.jsonl")),
                mtime: 301 - i,
                size: 0,
                dir: "d".into(),
                source: Source::Claude,
                summary: None,
            })
            .collect();
        let extra = vec![PathBuf::from("/t/300.jsonl")];
        let selected = select(&rows, CAP, &extra);
        assert_eq!(selected.len(), 301);
        assert!(selected.iter().any(|r| r.file == extra[0]));
    }
}
