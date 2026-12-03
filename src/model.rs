//! The session list model. Port of `load()` at bin/sessio.mjs:235-294.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::discover::{self, Row, Source, CAP};
use crate::parse::{self, Detail, OpenReason};
use crate::safety::sanitize;
use crate::store::{self, Aliases, Archive, Pins};

pub const OPEN_TAB: &str = "⏸ open";
/// Running sessions parked on a question or permission prompt. Present only while one is.
pub const WAITING_TAB: &str = "◆ waiting";
/// With U+FE0F: terminals draw 🗄 two cells wide, and only the emoji-presentation form measures
/// as two, so without it every column after the label lands one cell off.
pub const ARCHIVED_TAB: &str = "🗄\u{fe0f} archived";
pub const HELPERS_TAB: &str = "⚙ helpers";
pub const PINNED_TAB: &str = "★ pinned";
pub const ALL_TAB: &str = "⌂ everything";

/// "Claude asked / proposed next" is a weak signal — most replies offer a next step — so it
/// only keeps a session open while it is recent. Unanswered prompts and git WIP count at any age.
pub const CTA_MAX_AGE_MS: i64 = 3 * 86_400_000;

/// Green dot: active (written in the last 5 minutes).
pub const ACTIVE_MS: i64 = 5 * 60 * 1000;
/// Orange dot: recent (last 24h, but not active).
pub const RECENT_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone)]
pub struct Item {
    pub model: Option<String>,
    /// Host-wide time of the last successful pull, not when this transcript was copied.
    pub host_pulled_at: Option<i64>,
    pub id: String,
    pub key: String,
    pub file: PathBuf,
    pub mtime: i64,
    pub size: u64,
    pub dir: String,
    /// Which agent wrote it: decides how it is read, resumed and tagged.
    pub source: Source,
    pub background: Option<crate::jobs::Background>,
    pub helper_via: Option<&'static str>,
    pub rollout: Option<Box<Detail>>,

    pub first: Option<String>,
    pub first_ts: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub custom: Option<String>,
    pub ai: Option<String>,
    /// A rename seen at the end of the file supersedes even a cached full read from before it.
    pub tail_named: bool,

    pub open: bool,
    pub open_reason: Option<OpenReason>,

    /// Claude's away-recap, from the cheap tail read, so the preview has it before the lazy
    /// full read lands. `detail` supersedes it once loaded.
    pub recap: Option<String>,
    pub recap_ts: Option<String>,

    pub title: Option<String>,
    /// Native title or prompt fallback, never replaced by a sessio alias.
    pub name: String,
    pub alias: Option<String>,
    pub pinned: bool,
    pub replies: Replies,
    pub project: String,
    pub hay: String,

    /// Filled lazily for the highlighted row only.
    pub detail: Option<Detail>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Replies {
    pub seen: Option<u64>,
    pub reply_end: u64,
}

impl Replies {
    pub fn new_reply(self) -> bool {
        self.seen.is_some_and(|seen| self.reply_end > seen)
    }
}

/// Reuse the evidence on warm refresh. Even a large tool result after the reply must
/// neither create a mark nor push one out of a bounded tail window.
pub fn annotate_replies(items: &mut [Item]) {
    #[derive(Clone, Copy)]
    struct Scan {
        from: u64,
        through: u64,
        reply_end: u64,
        size: u64,
        mtime: i64,
    }
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Scan>>> = OnceLock::new();
    let seen = store::local_seen();
    let cache = CACHE.get_or_init(Mutex::default);
    let previous = std::mem::take(&mut *cache.lock().unwrap());
    let mut next = HashMap::new();
    for it in items {
        if it.source == Source::Agy {
            continue; // a summary is not evidence of an appended reply
        }
        let Some(&offset) = seen
            .get(&it.reference())
            .and_then(|s| s.get(&it.file))
            .filter(|&&n| n <= it.size)
        else {
            continue;
        };
        let mut scan = previous
            .get(&it.file)
            .copied()
            .filter(|c| {
                c.from == offset
                    && (c.size < it.size || (c.size == it.size && c.mtime == it.mtime))
            })
            .unwrap_or(Scan {
                from: offset,
                through: offset,
                reply_end: 0,
                size: offset,
                mtime: it.mtime,
            });
        if scan.reply_end == 0 && scan.size < it.size {
            if let Ok((through, reply_end)) =
                parse::appended_replies(it.source, &it.file, scan.through, it.size)
            {
                scan.through = through;
                scan.reply_end = reply_end;
                scan.size = it.size;
                scan.mtime = it.mtime;
            }
        }
        it.replies = Replies {
            seen: Some(offset),
            reply_end: scan.reply_end,
        };
        next.insert(it.file.clone(), scan);
    }
    *cache.lock().unwrap() = next;
}

impl Item {
    pub fn reference(&self) -> String {
        self.source.qualified(&self.id)
    }

    pub fn is_helper(&self) -> bool {
        self.helper_via.is_some() || (self.source == Source::Agy && self.title.is_none())
    }

    pub fn matches_identity(&self, query: &str) -> bool {
        self.id == query || query.split_once(':') == Some((self.source.as_str(), self.id.as_str()))
    }

    pub fn live<'a>(&self, processes: &'a crate::live::LiveMap) -> Option<&'a crate::live::Live> {
        match self.source {
            Source::Claude => processes.get(&self.id),
            Source::Copilot | Source::Codex | Source::Agy => None,
        }
    }

    pub fn is_running(&self, processes: &crate::live::LiveMap) -> bool {
        self.background
            .as_ref()
            .map_or_else(|| self.live(processes).is_some(), |j| j.running())
    }

    pub fn waiting_for<'a>(&'a self, processes: &'a crate::live::LiveMap) -> Option<&'a str> {
        match &self.background {
            Some(j) => j.waiting_for.as_deref(),
            None => self
                .live(processes)
                .filter(|l| l.needs_you())
                .map(|l| l.waiting_for.as_str()),
        }
    }

    /// Only Claude sessions existed when the archive stored bare ids.
    pub fn legacy_archive_id(&self) -> Option<&str> {
        (self.source == Source::Claude).then_some(self.id.as_str())
    }

    /// The user-visible reason shown beside the "pick up" marker.
    pub fn open_why(&self) -> Option<&'static str> {
        self.open_reason.map(OpenReason::label)
    }
    pub fn prompt_count(&self) -> Option<usize> {
        self.detail
            .as_ref()
            .filter(|_| self.source != Source::Agy)
            .map(|d| d.count)
    }
    pub fn display_name(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }

    pub(crate) fn rebuild_hay(&mut self) {
        self.hay = format!(
            "{} {} {}",
            self.project,
            self.name,
            self.first.as_deref().unwrap_or("")
        )
        .to_lowercase();
        if let Some(alias) = &self.alias {
            self.hay.push(' ');
            self.hay.push_str(&alias.to_lowercase());
        }
        if self.source == Source::Agy {
            if let Some(summary) = self.detail.as_ref().and_then(|d| d.summary.as_deref()) {
                self.hay.push(' ');
                self.hay.push_str(&summary.to_lowercase());
            }
        }
    }
}

/// The full read behind the preview and `show`, by whichever parser the source needs.
pub fn read_detail(source: Source, file: &Path) -> Detail {
    match source {
        Source::Claude => parse::detail(file),
        Source::Copilot => crate::copilot::detail(file),
        Source::Codex => crate::codex::detail(file),
        Source::Agy => Detail::default(), // detail is already attached by the catalog scan
    }
}

pub fn load(extra: &[PathBuf]) -> Vec<Item> {
    let rows = discover::scan_all();
    let pins = pinned_files(&rows, &store::local_pins().unwrap_or_default());
    let extra: Vec<_> = extra.iter().chain(&pins).cloned().collect();
    let mut items = load_with(&rows, &extra, false, &store::local_aliases(), &pins);
    annotate_replies(&mut items);
    crate::jobs::annotate(&mut items, &rows);
    items
}

/// `load` for a caller that runs once and exits: waits for the git checks instead of reading
/// unknown as clean, so uncommitted work counts as open on the first and only look.
pub fn load_settled(
    rows: &[Row],
    extra: &[PathBuf],
    aliases: &Aliases,
    pins: &HashSet<PathBuf>,
) -> Vec<Item> {
    load_with(rows, extra, true, aliases, pins)
}

/// Match full refs only. Discovery is newest first, so duplicate files for one native
/// session select the same transcript as direct ref resolution.
pub fn pinned_files(rows: &[Row], pins: &Pins) -> HashSet<PathBuf> {
    let mut wanted: HashSet<_> = pins.iter().map(String::as_str).collect();
    let mut files = HashSet::new();
    for row in rows {
        if wanted.is_empty() {
            break;
        }
        if wanted.remove(row.source.qualified(&row.id).as_str()) {
            files.insert(row.file.clone());
        }
    }
    files
}

/// Claude Code sessions only — what `--dump-json` compares against the JS original, which has
/// never heard of Copilot.
pub fn load_claude(extra: &[PathBuf]) -> Vec<Item> {
    load_with(
        &discover::scan(&discover::projects_root()),
        extra,
        false,
        &Aliases::new(),
        &HashSet::new(),
    )
}

fn load_with(
    rows: &[Row],
    extra: &[PathBuf],
    settle: bool,
    aliases: &Aliases,
    pins: &HashSet<PathBuf>,
) -> Vec<Item> {
    let selected = discover::select(rows, CAP, extra);
    #[cfg(not(target_arch = "wasm32"))]
    let host_pulled_at = discover::host().and_then(crate::pull::stamp).map(|s| s.at);
    #[cfg(target_arch = "wasm32")]
    let host_pulled_at = None;
    let parsed = parse_all(&selected);
    let mut names = if selected.iter().any(|r| r.source == Source::Codex) {
        crate::codex::names()
    } else {
        HashMap::new()
    };

    let mut items: Vec<Item> = selected
        .into_iter()
        .zip(parsed)
        .filter(|(r, (h, _))| h.first.is_some() || matches!(r.source, Source::Codex | Source::Agy))
        .map(|(row, (head, tail))| {
            let tail_named = tail.custom.is_some();
            let custom = if row.source == Source::Codex {
                names.remove(&row.id)
            } else {
                tail.custom.or(head.custom)
            };
            let title = custom.clone().or_else(|| head.ai.clone());
            let name = match (&title, &head.first) {
                (t, _) if row.source == Source::Agy => t
                    .clone()
                    .unwrap_or_else(|| "Untitled agy conversation".into()),
                (Some(t), None) if tail.rollout.as_deref().is_none_or(|d| d.reply.is_none()) => {
                    format!("{t} {}", crate::codex::UNREADABLE)
                }
                (Some(t), _) | (None, Some(t)) => t.clone(),
                _ => crate::codex::UNREADABLE.into(),
            };
            let open = tail.open;
            let reason = tail.reason;
            let recap = tail.recap;
            let recap_ts = tail.recap_ts;

            let open = decay(open, reason, row.mtime, now_ms());
            let open_reason = if open { reason } else { None };

            Item {
                model: tail.model.or(head.model),
                host_pulled_at,
                background: None,
                replies: Replies::default(),
                pinned: pins.contains(&row.file),
                alias: aliases
                    .get(&row.source.qualified(&row.id))
                    .and_then(|label| store::alias_label(label))
                    .map(str::to_owned),
                id: row.id,
                key: row.key,
                file: row.file,
                mtime: row.mtime,
                size: row.size,
                dir: match row.source {
                    Source::Claude => row.dir,
                    Source::Copilot | Source::Codex | Source::Agy => {
                        head.cwd.as_deref().map_or_else(
                            || row.source.as_str().into(),
                            |cwd| crate::copilot::dir_for(Some(cwd)),
                        )
                    }
                },
                source: row.source,
                helper_via: head.helper_via,
                rollout: tail.rollout,
                first: head.first,
                first_ts: head.first_ts,
                cwd: head.cwd,
                branch: head.branch,
                custom,
                ai: head.ai,
                tail_named,
                open,
                open_reason,
                recap,
                recap_ts,
                title,
                name,
                project: String::new(), // assigned below, once dir labels are known
                hay: String::new(),
                detail: row.summary.map(|s| Detail {
                    summary: s.preview,
                    ..Default::default()
                }),
            }
        })
        .collect();

    // git WIP: flag the most-recent session in each project whose folder has uncommitted
    // changes. `dirty()` never blocks — unknown reads as clean until a background check lands.
    // Another machine's working trees are not on this one: a local folder at the same path says
    // nothing about them, so `--host` never marks anything as uncommitted work.
    let remote = discover::host().is_some();
    if settle && !remote {
        let mut uniq: HashSet<&str> = HashSet::new();
        let cwds: Vec<&str> = items
            .iter()
            .filter_map(|it| it.cwd.as_deref())
            .filter(|c| uniq.insert(c))
            .collect();
        crate::git::settle(&cwds);
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let flags: Vec<bool> = items
        .iter()
        .map(|it| match &it.cwd {
            Some(cwd) if !remote && seen.insert(cwd.as_str()) => crate::git::dirty(cwd),
            _ => false,
        })
        .collect();
    for (it, is_dirty) in items.iter_mut().zip(flags) {
        if is_dirty {
            it.open = true;
            if it.open_reason.is_none() {
                it.open_reason = Some(OpenReason::GitWip);
            }
        }
    }

    // One canonical label per project dir: prefer a sibling's real cwd basename (hyphens
    // intact); fall back to the dash-decoded dir name only if no session in the dir has a cwd.
    let mut dir_label: HashMap<String, String> = HashMap::new();
    for it in &items {
        if let Some(cwd) = &it.cwd {
            dir_label.entry(it.dir.clone()).or_insert_with(|| {
                Path::new(cwd)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| cwd.clone())
            });
        }
    }
    for it in &mut items {
        it.project = sanitize(
            dir_label
                .get(&it.dir)
                .cloned()
                .unwrap_or_else(|| discover::decode_dir_label(&it.dir))
                .as_str(),
        );
        it.rebuild_hay();
    }
    items
}

/// Whether a session still counts as open, given its age.
///
/// Split out so it is testable without a filesystem: this is the rule the JS had but never
/// applied, because its decay check compared against a different string literal than the one
/// it wrote. See `OpenReason` for why that can no longer happen.
pub fn decay(open: bool, reason: Option<OpenReason>, mtime: i64, now: i64) -> bool {
    if open && reason == Some(OpenReason::CallToAction) && now - mtime > CTA_MAX_AGE_MS {
        return false;
    }
    open
}

/// Helpers and archived sessions have their own collections and do not create project tabs.
pub fn tabs_for(items: &[Item], archive: &Archive) -> Vec<String> {
    let mut tabs = vec![ALL_TAB.to_string()];
    let mut seen = HashSet::new();
    let (mut open, mut pinned, mut helpers, mut archived) = (false, false, false, false);
    for it in items {
        if archive.contains(&it.key, it.legacy_archive_id()) {
            archived = true;
            continue;
        }
        pinned |= it.pinned;
        if it.is_helper() {
            helpers = true;
        } else {
            open |= it.open;
            if seen.insert(&it.project) {
                tabs.push(it.project.clone());
            }
        }
    }
    if pinned {
        tabs.insert(1, PINNED_TAB.to_string());
    }
    if open {
        tabs.insert(1, OPEN_TAB.to_string());
    }
    if helpers {
        tabs.push(HELPERS_TAB.to_string());
    }
    if archived {
        tabs.push(ARCHIVED_TAB.to_string());
    }
    tabs
}

/// The tab to open on when sessio is launched from `dir`: the project whose sessions ran there,
/// or failing that in its nearest parent. The walk up stops before `home`, so a folder with no
/// sessions of its own doesn't open on whatever was once started in `~` — only launching from
/// `~` itself does that. Without a known `home` only the exact folder is considered. A folder
/// that has sessions but no visible tab (all archived) opens on everything rather than climbing.
pub fn tab_for_dir(items: &[Item], tabs: &[String], dir: &Path, home: Option<&Path>) -> Option<usize> {
    let project = project_for_dir(items, dir, home)?;
    tabs.iter().position(|tab| tab == project)
}

/// `--here` uses the recorded cwd even for projects containing only helpers or archived rows.
pub fn project_for_dir<'a>(items: &'a [Item], dir: &Path, home: Option<&Path>) -> Option<&'a str> {
    for d in dir.ancestors() {
        if d != dir && home.is_none_or(|h| d == h || !d.starts_with(h)) {
            break;
        }
        if let Some(it) = items
            .iter()
            .find(|it| it.cwd.as_deref().map(Path::new) == Some(d))
        {
            return Some(&it.project);
        }
    }
    None
}

/// What a row's parse was read from: its file's mtime and size, and for Copilot the mtime of the
/// workspace file its head also reads. A file that changes between the stat and the read is parsed
/// newer than its stamp says, so the next refresh sees a new stamp and reads it again.
type Stamp = (i64, u64, Option<i64>);

/// The last parse of each selected row.
type Parsed = HashMap<PathBuf, (Stamp, parse::Head, parse::Tail)>;

fn stamp(row: &Row) -> Stamp {
    let workspace = match row.source {
        Source::Claude | Source::Codex | Source::Agy => None,
        Source::Copilot => crate::copilot::workspace_mtime(&row.file),
    };
    (row.mtime, row.size, workspace)
}

/// Read head+tail for every selected row whose file changed since the last call. The dashboard
/// lands here every refresh, and re-reading 300 transcripts each time kept a session list left
/// open at a quarter of a core.
fn parse_all(rows: &[Row]) -> Vec<(parse::Head, parse::Tail)> {
    static PARSED: OnceLock<Mutex<Parsed>> = OnceLock::new();
    parse_with(rows, PARSED.get_or_init(Mutex::default))
}

/// Bounded by core count. The cache is taken for the pass and replaced after it, which also drops
/// rows no longer selected; a concurrent pass finds it empty and only reads what it would have
/// read anyway.
fn parse_with(rows: &[Row], cache: &Mutex<Parsed>) -> Vec<(parse::Head, parse::Tail)> {
    let known = std::mem::take(&mut *cache.lock().expect("no worker panics"));
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(rows.len().max(1));
    let next = AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::with_capacity(rows.len()));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                // Accumulate locally and merge once, so the lock isn't taken per file.
                let mut local = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= rows.len() {
                        break;
                    }
                    let f = &rows[i].file;
                    let s = stamp(&rows[i]);
                    local.push(match (known.get(f), rows[i].source) {
                        (_, Source::Agy) => (i, s, rows[i].head(), Default::default()),
                        (Some((was, h, t)), _) if *was == s => (i, s, h.clone(), t.clone()),
                        (_, Source::Claude) => (i, s, parse::head(f), parse::tail(f)),
                        (_, Source::Copilot) => {
                            (i, s, crate::copilot::head(f), crate::copilot::tail(f))
                        }
                        (_, Source::Codex) => (i, s, crate::codex::head(f), crate::codex::tail(f)),
                    });
                }
                results.lock().expect("no worker panics").extend(local);
            });
        }
    });

    // Restore input order — completion order is arbitrary.
    let mut collected = results.into_inner().expect("workers joined");
    collected.sort_by_key(|(i, ..)| *i);
    *cache.lock().expect("no worker panics") = collected
        .iter()
        .map(|(i, s, h, t)| (rows[*i].file.clone(), (*s, h.clone(), t.clone())))
        .collect();
    collected.into_iter().map(|(_, _, h, t)| (h, t)).collect()
}

/// `SystemTime::now()` panics on `wasm32-unknown-unknown`, and a demo wants a fixed clock
/// anyway: the fixture ages have to read the same on every visit.
#[cfg(target_arch = "wasm32")]
pub fn now_ms() -> i64 {
    DEMO_NOW.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(target_arch = "wasm32")]
pub static DEMO_NOW: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

#[cfg(not(target_arch = "wasm32"))]
pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    #[cfg(test)]
    if let Some(ms) = TEST_NOW.with(std::cell::Cell::get) {
        return ms;
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
thread_local! {
    /// A test's fixed clock, per thread, so a golden frame's ages (`3m`, `2d`) never depend on
    /// when the test ran. `None` is the real clock.
    pub static TEST_NOW: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;
    const NOW: i64 = 1_700_000_000_000;

    /// A transcript on disk and the row a scan would make of it.
    fn transcript(dir: &Path, source: Source, prompt: &str) -> Row {
        let file = dir.join("t.jsonl");
        let line = match source {
            Source::Claude => format!(
                r#"{{"type":"user","promptSource":"typed","cwd":"/tmp","message":{{"role":"user","content":"{prompt}"}}}}"#
            ),
            Source::Copilot => format!(
                r#"{{"type":"user.message","data":{{"content":"{prompt}"}},"timestamp":"2026-01-01T00:00:00Z"}}"#
            ),
            Source::Codex | Source::Agy => {
                unreachable!("this helper makes Claude and Copilot fixtures")
            }
        };
        std::fs::write(&file, format!("{line}\n")).unwrap();
        row_for(file, source)
    }

    fn row_for(file: PathBuf, source: Source) -> Row {
        let meta = std::fs::metadata(&file).unwrap();
        Row {
            id: "t".into(),
            key: "d/t.jsonl".into(),
            mtime: discover::mtime_ms(&meta),
            size: meta.len(),
            file,
            dir: "d".into(),
            source,
            summary: None,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sessio-model-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Rewrite the file with same-length text and put its mtime back: only a read can tell.
    fn swap_behind_the_stamp(row: &Row, from: &str, to: &str) {
        let was = std::fs::metadata(&row.file).unwrap().modified().unwrap();
        let text = std::fs::read_to_string(&row.file).unwrap().replace(from, to);
        std::fs::write(&row.file, text).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&row.file).unwrap();
        f.set_modified(was).unwrap();
    }

    fn first(rows: &[Row], cache: &Mutex<Parsed>) -> Option<String> {
        parse_with(rows, cache).remove(0).0.first
    }

    #[test]
    fn an_unchanged_transcript_is_not_read_again() {
        let dir = scratch("unchanged");
        let row = transcript(&dir, Source::Claude, "before");
        let cache = Mutex::default();
        assert_eq!(first(std::slice::from_ref(&row), &cache).as_deref(), Some("before"));

        swap_behind_the_stamp(&row, "before", "after_");
        let rescan = row_for(row.file.clone(), Source::Claude);
        assert_eq!(rescan.size, row.size);
        assert_eq!(first(&[rescan], &cache).as_deref(), Some("before"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_transcript_that_changed_is_read_again() {
        let dir = scratch("changed");
        let row = transcript(&dir, Source::Claude, "before");
        let cache = Mutex::default();
        assert_eq!(first(std::slice::from_ref(&row), &cache).as_deref(), Some("before"));

        let row = transcript(&dir, Source::Claude, "and after");
        assert_eq!(first(&[row], &cache).as_deref(), Some("and after"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copilot_rename_is_read_again_though_its_events_did_not_change() {
        let dir = scratch("copilot");
        let row = transcript(&dir, Source::Copilot, "before");
        let yaml = dir.join("workspace.yaml");
        std::fs::write(&yaml, "cwd: /tmp\nname: old\nuser_named: true\n").unwrap();
        let cache = Mutex::default();
        let custom = |rows: &[Row]| parse_with(rows, &cache).remove(0).0.custom;
        assert_eq!(custom(std::slice::from_ref(&row)).as_deref(), Some("old"));

        std::fs::write(&yaml, "cwd: /tmp\nname: new\nuser_named: true\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::OpenOptions::new().write(true).open(&yaml).unwrap().set_modified(later).unwrap();
        assert_eq!(custom(&[row]).as_deref(), Some("new"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_row_no_longer_selected_leaves_the_cache() {
        let dir = scratch("pruned");
        let row = transcript(&dir, Source::Claude, "before");
        let cache = Mutex::default();
        parse_with(std::slice::from_ref(&row), &cache);
        parse_with(&[], &cache);
        assert!(cache.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_call_to_action_stops_counting_as_open() {
        assert!(!decay(true, Some(OpenReason::CallToAction), NOW - 4 * DAY, NOW));
    }

    #[test]
    fn recent_call_to_action_stays_open() {
        assert!(decay(true, Some(OpenReason::CallToAction), NOW - 2 * DAY, NOW));
        // Exactly at the boundary is still open — the JS used a strict `>`.
        assert!(decay(true, Some(OpenReason::CallToAction), NOW - 3 * DAY, NOW));
    }

    #[test]
    fn unanswered_prompts_and_git_wip_never_decay() {
        for reason in [OpenReason::Unanswered, OpenReason::GitWip] {
            assert!(
                decay(true, Some(reason), NOW - 400 * DAY, NOW),
                "{reason:?} must count at any age"
            );
        }
    }

    #[test]
    fn a_closed_session_stays_closed() {
        assert!(!decay(false, Some(OpenReason::CallToAction), NOW, NOW));
        assert!(!decay(false, None, NOW, NOW));
    }

    fn at(cwd: &str, project: &str) -> Item {
        Item {
            id: project.into(),
            model: None,
            host_pulled_at: None,
            background: None,
            key: format!("{project}/{project}.jsonl"),
            file: PathBuf::new(),
            mtime: NOW,
            size: 0,
            dir: project.into(),
            source: Source::Claude,
            helper_via: None,
            rollout: None,
            first: Some("hi".into()),
            first_ts: None,
            cwd: Some(cwd.into()),
            branch: None,
            custom: None,
            ai: None,
            tail_named: false,
            open: false,
            open_reason: None,
            recap: None,
            recap_ts: None,
            title: None,
            name: "hi".into(),
            alias: None,
            pinned: false,
            replies: Replies::default(),
            project: project.into(),
            hay: String::new(),
            detail: None,
        }
    }

    #[test]
    fn launching_inside_a_project_opens_on_it() {
        let items = vec![
            at("/Users/me", "me"),
            at("/Users/me/code/sessio", "sessio"),
            at("/Users/me/code/mybit", "mybit"),
        ];
        let tabs: Vec<String> = [ALL_TAB, "me", "sessio", "mybit"].map(String::from).to_vec();
        let home = Some(Path::new("/Users/me"));
        let pick = |dir: &str| tab_for_dir(&items, &tabs, Path::new(dir), home);

        assert_eq!(pick("/Users/me/code/mybit"), Some(3), "exact folder");
        assert_eq!(pick("/Users/me/code/sessio/src/"), Some(2), "a subfolder opens on its project");
        assert_eq!(pick("/Users/me"), Some(1), "home itself, when launched there");
        assert_eq!(pick("/Users/me/Downloads"), None, "never climbs to home");
        assert_eq!(pick("/opt/elsewhere"), None);
        assert_eq!(
            tab_for_dir(&items, &tabs, Path::new("/Users/me/code/sessio/src"), None),
            None,
            "without a home only the exact folder counts"
        );
        assert_eq!(tab_for_dir(&items, &tabs, Path::new("/Users/me/code/sessio"), None), Some(2));
    }

    #[test]
    fn a_folder_whose_sessions_are_all_archived_has_no_tab_to_open() {
        let items = vec![at("/Users/me/code", "code"), at("/Users/me/code/gone", "gone")];
        let tabs: Vec<String> = [ALL_TAB, "code"].map(String::from).to_vec();
        let home = Some(Path::new("/Users/me"));
        assert_eq!(tab_for_dir(&items, &tabs, Path::new("/Users/me/code/gone"), home), None);
        assert_eq!(
            tab_for_dir(&items, &tabs, Path::new("/Users/me/code/gone/src"), home),
            None,
            "a subfolder stops at the archived project, not its live parent"
        );
    }

    #[test]
    fn labels_are_stable_user_visible_strings() {
        // The preview renders these; the oracle compares them against the JS constants.
        assert_eq!(OpenReason::Unanswered.label(), "your prompt got no reply");
        assert_eq!(OpenReason::CallToAction.label(), "Claude asked / proposed next");
        assert_eq!(OpenReason::GitWip.label(), "uncommitted changes");
    }
}
