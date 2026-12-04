//! The non-interactive half of sessio: the sessions the dashboard shows, as commands a script or
//! an agent can run and read. A bare `sessions` still opens the dashboard.
//!
//! Every command is one load, one answer, one exit, so nothing here may lean on the dashboard's
//! next tick to fill something in. That is why it loads through `model::load_settled`.

use std::collections::HashSet;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sessio::live::LiveMap;
use sessio::model::{self, Item};
use sessio::safety::sanitize;
use sessio::store::{self, Archive};
use sessio::discover::Source;
use sessio::{discover, git, parse, rank, resume, search, ui};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const COMMANDS: &[&str] = &[
    "ls",
    "find",
    "show",
    "tail",
    "digest",
    "doctor",
    "pull",
    "resume",
    "reply",
    "name",
    "pin",
    "unpin",
    "archive",
    "unarchive",
    "kill",
    "layout",
    "spotlight",
    "help",
];

/// What `digest` covers when not told otherwise.
const DEFAULT_SINCE: &str = "1d";
/// What `pull` copies when not told otherwise: two weeks of transcripts.
const DEFAULT_DAYS: u32 = 14;
/// The prompts `digest` prints per session; the rest are counted.
const DIGEST_PROMPTS: usize = 8;
/// The files `digest` names per session; the rest are counted.
const DIGEST_FILES: usize = 6;
/// A prompt line in `digest` is clipped here even on a pipe: a pasted log is one prompt, and the
/// whole of it is in `--json`.
const DIGEST_LINE_MAX: usize = 160;

/// What `ls` and `find` print when not told otherwise. `--limit 0` lifts it.
const DEFAULT_LIMIT: usize = 20;
/// The project column never takes more than this; longer names are clipped.
const PROJECT_MAX: usize = 20;

pub fn usage() -> String {
    format!(
        "sessio {} — find and resume past Claude Code, Copilot CLI, Codex CLI and Antigravity CLI sessions.
Untitled agy runs and Codex companion/exec runs live in ⚙ helpers, not the default tabs.
For agy, find --text searches only saved titles and previews; use show, not tail.
Running detection, reply, follow and kill are Claude-only.

USAGE:
  sessions                          browse and resume (interactive)
  sessions doctor [--json]          check local history roots, executables and pull stamps;
                                    reads no prompts and starts no agents
  sessions ls [filters]             list sessions, newest first
  sessions find <text> [filters]    match alias, title, project, first prompt, branch,
                                    cwd or source; exact id/ref and alias rank first
  sessions find --text <term> [filters]
                                    search conversations on disk, past the browse cap (needs rg)
  sessions show <ref> [--json]      recap, first and last prompt, and the last reply
  sessions tail <ref> [-n N] [--json]
                                    last {DEFAULT_LIMIT} conversation entries, oldest first;
                                    consecutive tool calls count as one entry;
                                    reads back as needed, up to 16 MiB;
                                    -n 0: all available within that cap
  sessions digest [--since 1d]      what happened: per project, each session's recap,
                                    your prompts and the files it changed (30m, 12h,
                                    2d, 1w or today; filters -p, --here, --json)
  sessions pull <host> [--days N]   copy another Mac's transcripts here over ssh, the
                                    last {DEFAULT_DAYS} days by default (0: all); no host lists
                                    the ones pulled before
  sessions resume <ref>             resume it in its own folder, in this terminal
           [--print]                  print the command instead of running it
           [--force]                  resume even though it is already running
  sessions resume --check <ref>     report where to resume without opening anything;
           [--host <name>]            for a pulled copy, print the command for that host
           [--json]                   ref, verdict, command and cwd; a missing, invalid
                                      or unreadable local folder exits 1 in either format
  sessions reply <ref> <message>    send one turn without opening it (spends tokens;
                                    `-` reads the message from stdin; Claude only)
           [--json]                   ref, outcome (answered or unknown), and answer;
                                      if unknown, inspect `sessions tail <ref>` before
                                      considering another send. Never auto-resends.
  sessions name <ref> \"label\"       set a private local alias; JSON keeps the native title
  sessions name <ref> --clear       remove the alias without renaming the session
  sessions pin <ref>                bookmark a local session; never starts an agent
  sessions unpin <ref>              remove its bookmark, not its transcript
  sessions archive <ref>...         hide from the dashboard and from ls
  sessions unarchive <ref>...
  sessions kill <ref> [--json]      end a running session idle for more than 48h
                                    (SIGTERM; refuses busy, waiting or recent ones)
  sessions layout save [file]       remember Ghostty's windows, tabs and splits, and
                                    the Claude session in each pane (macOS); the file
                                    defaults to ~/.claude/.sessio/layout.json and the
                                    one it replaces is kept as layout.prev.json
           [--auto]                   unattended, for a hook: no tab switching, never
                                      starts Ghostty, keeps a bigger pre-reboot layout
  sessions layout restore [file]    reopen them, each on its desktop, resume every session
                                    in its place and close Ghostty's empty windows;
                                    one already running gets a shell instead
  sessions layout show [file]       what a restore would open [--json]
  sessions spotlight install        Spotlight launchers for open sessions: search a
                                    project or title, land on its Rex or Ghostty pane (macOS)
  sessions spotlight sync           add/remove launchers to match what is open (for a hook)
  sessions spotlight status|uninstall
  sessions --update                 update an npm install, or say how to update this one
  sessions --dump-json              print the computed session list (oracle harness)
  sessions --version

FILTERS (ls, find):
  -p, --project <name>   one project       --here       the project of this folder
  --repo                 ls only: this local Git repo, including its linked worktrees;
                         use instead of --here or -p, never with --host
  --open                 unfinished work   --running    attached Claude or running/blocked job
  --waiting              waiting on you    --archived   archived sessions only
  --pinned               ls only: local bookmarks, including helpers and sessions older
                         than the newest 300; archive hides a pin without removing it
  --source <agent>       only claude, copilot, codex or agy (includes that agent's helpers)
  --helpers              include the newest 300 helpers alongside the newest 300 ordinary sessions
                         (a full id/ref or find --text hit can reach past either cap)
  -n, --limit <N>        default {DEFAULT_LIMIT}, 0 for all
  --json                 one JSON array, for scripts and agents
  --host <name>          read a pulled machine instead of this one (ls, find,
                         show, tail, digest, resume --check and the dashboard); read-only

A <ref> is claude:<id>, copilot:<id>, codex:<id> or agy:<id>. A unique id or prefix also works.
ls prints a safe abbreviation; JSON rows give the full ref. For a pulled row,
pass its --host separately.
Rows show the recorded model when known. Host last pulled is the age of the host
snapshot, not the transcript.
Marks: ◆ waiting on you · ◉ running · ▶ unfinished
       ✦ new reply since the local dashboard preview; CLI reads leave it marked.
Fresh background jobs join their Claude transcripts (SESSIO_AGENTS=0 disables).
Blocked jobs show why; background sessions open with `claude agents`, not resume/reply/kill.

KEYS (the dashboard; ? there explains each):
  ↑/↓ project or collection (★ pinned includes older bookmarks) · ←/→ session
  type to filter · ^w/⌥⌫ word · ^u/⌘⌫ clear
  ^f search-in-text · ^a archive · ⇥/^e expand-reply · PgUp/PgDn scroll-reply
  ^r reply · ^t follow · ^g issues · ^k end-stale
  ↵ resume · ^o new-window · ^n new-session · ? help · esc quit · ^c quit
  Already running: ↵ tries its Ghostty tty or a verified pane in this Rex session;
  otherwise it shows the pid and tty. Only a second ↵ opens another copy.
",
        env!("CARGO_PKG_VERSION")
    )
}

/// A command that did not succeed, and which kind of failure it was.
#[derive(Debug)]
enum Fail {
    /// The command line itself was wrong. Exit 2.
    Usage(String),
    /// The command was understood and could not be done. Exit 1.
    Error(String),
    /// The verdict on stdout already explains the failure. Exit 1.
    Reported,
}

fn usage_err(m: impl Into<String>) -> Fail {
    Fail::Usage(m.into())
}

fn err(m: impl Into<String>) -> Fail {
    Fail::Error(m.into())
}

/// Run one command; returns the exit status.
pub fn run(cmd: &str, args: &[String]) -> i32 {
    let result = if !COMMANDS.contains(&cmd) {
        Err(usage_err(format!("unknown command '{cmd}'")))
    } else {
        match parse(cmd, args) {
            Ok(o) if o.help || cmd == "help" => {
                out(&usage());
                Ok(())
            }
            Ok(o) => use_host(o.host.as_deref()).and_then(|()| dispatch(cmd, &o)),
            Err(e) => Err(e),
        }
    };
    match result {
        Ok(()) => 0,
        Err(Fail::Usage(m)) => {
            eprintln!(
                "sessions: {}\nRun `sessions --help` for usage.",
                sanitize(&m)
            );
            2
        }
        Err(Fail::Error(m)) => {
            eprintln!("sessions: {}", sanitize(&m));
            1
        }
        Err(Fail::Reported) => 1,
    }
}

fn dispatch(cmd: &str, o: &Opts) -> Result<(), Fail> {
    match cmd {
        "ls" => {
            if !o.args.is_empty() {
                return Err(usage_err("ls takes no text; to filter by text use `sessions find`"));
            }
            list(o, None)
        }
        "find" => {
            let q = o.args.join(" ");
            if q.trim().is_empty() {
                return Err(usage_err("find needs something to look for"));
            }
            list(o, Some(&q))
        }
        "show" => show(o),
        "tail" => tail(o),
        "digest" => digest(o),
        "doctor" => doctor(o),
        "pull" => pull_cmd(o),
        "resume" => resume_cmd(o),
        "reply" => reply(o),
        "name" => name(o),
        "pin" => pin(o, true),
        "unpin" => pin(o, false),
        "archive" => archive(o, true),
        "unarchive" => archive(o, false),
        "kill" => kill_cmd(o),
        "layout" => layout_cmd(o),
        "spotlight" => spotlight_cmd(o),
        _ => unreachable!("run() only dispatches known commands"),
    }
}

// ---------- arguments ----------

#[derive(Debug, Default)]
struct Opts {
    args: Vec<String>,
    project: Option<String>,
    source: Option<Source>,
    limit: Option<usize>,
    here: bool,
    repo: bool,
    open: bool,
    running: bool,
    waiting: bool,
    archived: bool,
    pinned: bool,
    helpers: bool,
    json: bool,
    text: bool,
    force: bool,
    print: bool,
    check: bool,
    clear: bool,
    auto: bool,
    help: bool,
    host: Option<String>,
    since: Option<String>,
    days: Option<u32>,
}

const LIST_FLAGS: &[&str] = &[
    "--project",
    "--source",
    "--here",
    "--open",
    "--running",
    "--waiting",
    "--archived",
    "--helpers",
    "--limit",
    "--json",
    "--host",
];

/// The commands that only read, and so may read another machine's copy.
const HOST_COMMANDS: &[&str] = &["ls", "find", "show", "tail", "digest"];

/// The flags each command accepts. Anything else is refused rather than ignored: an agent that
/// misspells `--open` should hear about it, not get every session back.
fn flags_for(cmd: &str) -> Vec<&'static str> {
    match cmd {
        "ls" => [LIST_FLAGS, &["--repo", "--pinned"]].concat(),
        "find" => [LIST_FLAGS, &["--text"]].concat(),
        "show" => vec!["--json", "--host"],
        "tail" => vec!["--limit", "--json", "--host"],
        "digest" => vec!["--since", "--project", "--here", "--limit", "--json", "--host"],
        "pull" => vec!["--days", "--json"],
        "reply" | "kill" | "doctor" => vec!["--json"],
        "name" => vec!["--clear"],
        "layout" => vec!["--json", "--auto"],
        "resume" => vec!["--force", "--print", "--check", "--host", "--json"],
        _ => vec![],
    }
}

fn parse(cmd: &str, raw: &[String]) -> Result<Opts, Fail> {
    let allowed = flags_for(cmd);
    let mut o = Opts::default();
    let mut it = raw.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            o.args.extend(it.by_ref().cloned());
            break;
        }
        if !a.starts_with('-') || a == "-" {
            o.args.push(a.clone());
            continue;
        }
        if a == "-h" || a == "--help" {
            o.help = true;
            continue;
        }
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let flag = match name {
            "-p" => "--project",
            "-n" => "--limit",
            n => n,
        };
        if flag == "--host" && !HOST_COMMANDS.contains(&cmd) && cmd != "help" && cmd != "resume" {
            return Err(usage_err(format!(
                "{cmd} acts on this machine's sessions; --host only reads (ls, find, show, tail, digest, resume --check)"
            )));
        }
        if !allowed.contains(&flag) {
            let hint = if cmd == "reply" { " (a message starting with '-' goes after `--`)" } else { "" };
            return Err(usage_err(format!("{cmd}: unknown option '{name}'{hint}")));
        }
        let takes_value = matches!(
            flag,
            "--project" | "--source" | "--limit" | "--host" | "--since" | "--days"
        );
        if inline.is_some() && !takes_value {
            return Err(usage_err(format!("{flag} takes no value")));
        }
        let value = if takes_value {
            match inline.or_else(|| it.next().cloned()) {
                Some(v) => v,
                None => return Err(usage_err(format!("{flag} needs a value"))),
            }
        } else {
            String::new()
        };
        match flag {
            "--project" => o.project = Some(value),
            "--source" => {
                if o.source.is_some() {
                    return Err(usage_err("--source takes one agent"));
                }
                o.source = Some(parse_source(&value)?);
            }
            "--limit" => {
                o.limit = Some(value.parse().map_err(|_| usage_err("--limit takes a number"))?)
            }
            "--here" => o.here = true,
            "--repo" => o.repo = true,
            "--open" => o.open = true,
            "--running" => o.running = true,
            "--waiting" => o.waiting = true,
            "--archived" => o.archived = true,
            "--pinned" => o.pinned = true,
            "--helpers" => o.helpers = true,
            "--json" => o.json = true,
            "--text" => o.text = true,
            "--force" => o.force = true,
            "--print" => o.print = true,
            "--check" => o.check = true,
            "--clear" => o.clear = true,
            "--auto" => o.auto = true,
            "--host" => o.host = Some(value),
            "--since" => o.since = Some(value),
            "--days" => o.days = Some(value.parse().map_err(|_| usage_err("--days takes a number"))?),
            _ => unreachable!("every allowed flag is handled"),
        }
    }
    if cmd == "resume" && o.host.is_some() && !o.check {
        return Err(usage_err(
            "resume --host only reads a pulled copy with --check",
        ));
    }
    if cmd == "resume" && o.json && !o.check {
        return Err(usage_err("resume --json requires --check"));
    }
    if o.check && (o.print || o.force) {
        return Err(usage_err("use --check without --print or --force"));
    }
    if o.pinned && o.host.is_some() {
        return Err(usage_err(
            "--pinned lists this machine's bookmarks; not available with --host",
        ));
    }
    if o.repo && o.host.is_some() {
        return Err(usage_err(
            "--repo needs local worktrees; a pulled --host has only recorded paths",
        ));
    }
    if o.repo && (o.here || o.project.is_some()) {
        return Err(usage_err(
            "--repo, --here and --project are alternative scopes; use one",
        ));
    }
    Ok(o)
}

fn parse_source(name: &str) -> Result<Source, Fail> {
    [Source::Claude, Source::Copilot, Source::Codex, Source::Agy]
        .into_iter()
        .find(|s| s.as_str() == name)
        .ok_or_else(|| {
            usage_err(format!(
                "unknown session source '{name}' (claude, copilot, codex or agy)"
            ))
        })
}

// ---------- loading ----------

struct World {
    items: Vec<Item>,
    archive: Archive,
    live: LiveMap,
    catalog: Catalog,
}

impl World {
    fn from_catalog(
        catalog: Catalog,
        mut extra: Vec<PathBuf>,
        list_pins: bool,
    ) -> Result<Self, Fail> {
        let pins = match store::local_pins() {
            Ok(pins) => pins,
            Err(e) if list_pins => return Err(err(format!("can't read pins: {e}"))),
            Err(_) => Default::default(),
        };
        let files = model::pinned_files(&catalog.rows, &pins);
        if list_pins {
            extra.extend(files.iter().cloned());
        }
        let mut items = model::load_settled(&catalog.rows, &extra, &store::local_aliases(), &files);
        model::annotate_replies(&mut items);
        if list_pins {
            let found: store::Pins = items
                .iter()
                .filter(|it| it.pinned)
                .map(Item::reference)
                .collect();
            for missing in pins.difference(&found) {
                eprintln!(
                    "sessions: pinned transcript unavailable: {}",
                    sanitize(missing)
                );
            }
        }
        sessio::jobs::annotate(&mut items, &catalog.rows);
        let mut archive = Archive::load();
        // What every dashboard refresh does: a session worked in since it was archived is back.
        archive.release_reactivated(
            items
                .iter()
                .map(|i| (i.key.as_str(), i.legacy_archive_id(), i.mtime)),
        );
        Ok(World {
            items,
            archive,
            live: sessio::live::scan(),
            catalog,
        })
    }

    fn archived(&self, it: &Item) -> bool {
        self.archive.contains(&it.key, it.legacy_archive_id())
    }
}

/// Resolve and abbreviate against the same host's *whole* inventory, before any cap or filter.
struct Catalog {
    rows: Vec<discover::Row>,
    by_id: Vec<usize>,
}

impl Catalog {
    fn scan() -> Self {
        let rows = discover::scan_all();
        let mut by_id: Vec<_> = (0..rows.len()).collect();
        // Stable sort: duplicate files for one native session keep their newest row.
        by_id.sort_by_key(|&i| (&rows[i].id, rows[i].source));
        by_id.dedup_by_key(|i| (&rows[*i].id, rows[*i].source));
        Self { rows, by_id }
    }

    fn matching(&self, prefix: &str) -> impl Iterator<Item = &discover::Row> {
        let start = self
            .by_id
            .partition_point(|&i| self.rows[i].id.as_str() < prefix);
        let rest = &self.by_id[start..];
        let end = rest.partition_point(|&i| self.rows[i].id.starts_with(prefix));
        rest[..end].iter().map(|&i| &self.rows[i])
    }

    fn resolve(&self, arg: &str) -> Result<&discover::Row, Fail> {
        let (source, id) = match arg.split_once(':') {
            Some((name, id)) => (Some(parse_source(name)?), id),
            None => (None, arg),
        };
        if id.is_empty() {
            return Err(usage_err("a session ref needs a non-empty id"));
        }
        let mut hits: Vec<_> = self
            .matching(id)
            .filter(|r| source.is_none_or(|s| r.source == s))
            .collect();
        // A complete id still wins over a longer id starting with it, but never over another
        // source's copy of that complete id.
        let exact = hits.partition_point(|r| r.id == id);
        if exact > 0 {
            hits.truncate(exact);
        }
        match hits.as_slice() {
            [] => Err(err(format!("no session '{arg}'"))),
            [r] => Ok(r),
            many => {
                let choices: Vec<_> = many
                    .iter()
                    .take(4)
                    .map(|r| r.source.qualified(&r.id))
                    .collect();
                Err(err(format!(
                    "'{arg}' matches {} sessions ({}{}) — use a qualified ref",
                    many.len(),
                    choices.join(", "),
                    if many.len() > 4 { ", …" } else { "" }
                )))
            }
        }
    }

    fn short(&self, it: &Item) -> String {
        let id = &it.id;
        let base = &id[..id.char_indices().nth(8).map_or(id.len(), |(n, _)| n)];
        let qualify = id.contains(':')
            || self
                .matching(id)
                .any(|r| r.id == *id && r.source != it.source);
        let mut length = 8;
        for r in self
            .matching(base)
            .filter(|r| r.id != *id && (!qualify || r.source == it.source))
        {
            let common = id
                .chars()
                .zip(r.id.chars())
                .take_while(|(a, b)| a == b)
                .count();
            length = length.max(common + 1);
        }
        let prefix: String = id.chars().take(length).collect();
        if qualify {
            it.source.qualified(&prefix)
        } else {
            prefix
        }
    }
}

fn session(arg: &str) -> Result<(World, usize), Fail> {
    let catalog = Catalog::scan();
    let row = catalog.resolve(arg)?;
    let file = row.file.clone();
    let reference = row.source.qualified(&row.id);
    let w = World::from_catalog(catalog, vec![file.clone()], false)?;
    let i = w
        .items
        .iter()
        .position(|it| it.file == file)
        .ok_or_else(|| err(format!("session {reference} has no prompts in it")))?;
    Ok((w, i))
}

fn one_ref<'a>(o: &'a Opts, cmd: &str) -> Result<&'a str, Fail> {
    match o.args.as_slice() {
        [id] => Ok(id),
        [] => Err(usage_err(format!("{cmd} needs a session ref"))),
        _ => Err(usage_err(format!("{cmd} takes one session ref"))),
    }
}

// ---------- ls / find ----------

fn list(o: &Opts, query: Option<&str>) -> Result<(), Fail> {
    if o.text && query.is_none() {
        return Err(usage_err("--text needs a term"));
    }
    // --text greps every transcript on disk, and its matches are loaded even past the 300 cap.
    let files: Option<HashSet<PathBuf>> = match query.filter(|_| o.text) {
        Some(q) => {
            if o.source != Some(Source::Agy) && search::rg_path().is_none() {
                return Err(err(format!(
                    "find --text needs ripgrep (rg) on PATH · {}",
                    search::INSTALL_HINT
                )));
            }
            Some(
                search::session_text(q, o.source)
                    .map_err(|e| err(format!("full-text search failed: {e}")))?,
            )
        }
        None => None,
    };
    let catalog = Catalog::scan();
    let mut extra: Vec<PathBuf> = files.iter().flatten().cloned().collect();
    // A full id names a file even outside the browse cap. A prefix or a prose match does not.
    if let Some(q) = query.filter(|_| !o.text) {
        let qualified = q.split_once(':').map(|(s, id)| (Some(s), id));
        for (source, id) in std::iter::once((None, q)).chain(qualified) {
            extra.extend(
                catalog
                    .matching(id)
                    .take_while(|r| r.id == id)
                    .filter(|r| source.is_none_or(|s| r.source.as_str() == s))
                    .map(|r| r.file.clone()),
            );
        }
    }
    let w = World::from_catalog(catalog, extra, o.pinned)?;
    let hits: Option<HashSet<String>> =
        files.map(|fs| fs.iter().filter_map(|f| discover::key_for_file(f)).collect());
    let project = project_filter(o, &w)?;

    let mut idx: Vec<usize> = (0..w.items.len())
        .filter(|&i| {
            let it = &w.items[i];
            w.archived(it) == o.archived
                && (!o.pinned || it.pinned)
                && (!it.is_helper()
                    || o.helpers
                    || o.pinned
                    || o.source == Some(it.source)
                    || o.text
                    || query.is_some_and(|q| it.matches_identity(q)))
                && o.source.is_none_or(|s| it.source == s)
                && project.as_ref().is_none_or(|p| it.project == *p)
                && (!o.open || it.open)
                && (!o.running || it.is_running(&w.live))
                && (!o.waiting || it.waiting_for(&w.live).is_some())
                && hits.as_ref().is_none_or(|h| h.contains(&it.key))
        })
        .collect();
    let trees = if o.repo {
        let current =
            std::env::current_dir().map_err(|e| err(format!("can't read this folder: {e}")))?;
        let cwds = idx.iter().filter_map(|&i| w.items[i].cwd.as_deref());
        let members = git::repo_worktrees(&current, cwds).ok_or_else(|| {
            err("--repo could not identify this folder's Git worktree; run it inside a local checkout")
        })?;
        idx.retain(|&i| {
            w.items[i]
                .cwd
                .as_deref()
                .is_some_and(|cwd| members.contains_key(cwd))
        });
        Some(members)
    } else {
        None
    };
    let tree = |it: &Item| trees.as_ref()?.get(it.cwd.as_deref()?);
    if let (Some(q), None) = (query, &hits) {
        idx = rank::sessions(&w.items, idx, q).0;
    }
    let limit = o.limit.unwrap_or(DEFAULT_LIMIT);
    if limit > 0 {
        idx.truncate(limit);
    }

    if o.json {
        let rows: Vec<_> = idx
            .iter()
            .map(|&i| {
                let it = &w.items[i];
                SessionJson {
                    worktree: tree(it),
                    ..session_json(&w, it, &it.name)
                }
            })
            .collect();
        out(&format!(
            "{}\n",
            serde_json::to_string(&rows).expect("plain data")
        ));
    } else if idx.is_empty() {
        if let Some(h) = discover::host().filter(|_| w.items.is_empty()) {
            eprintln!("no sessions in the copy from {h}; refresh it with `sessions pull {h}`");
        } else if w.items.is_empty() {
            eprintln!(
                "no readable sessions found; run `sessions doctor` to check the history roots"
            );
        } else if o.running || o.waiting {
            eprintln!("no matching sessions with observed Claude {}; other sources and pulled copies have no live detector",
                if o.waiting { "waits" } else { "activity" });
        } else if o.pinned {
            eprintln!("no matching sessions; use `sessions pin <ref>` to bookmark a session");
        } else {
            eprintln!("no matching sessions; try `sessions ls --helpers` without other filters, or `sessions ls --archived`");
        }
    } else {
        out(&rows_text(&w, &idx, term_width(), tree));
    }
    Ok(())
}

fn project_filter(o: &Opts, w: &World) -> Result<Option<String>, Fail> {
    if o.here && o.project.is_some() {
        return Err(usage_err("--here and --project both pick a project; use one"));
    }
    if let Some(p) = &o.project {
        if !w.items.iter().any(|it| it.project == *p) {
            return Err(err(format!("no project named '{p}' — `sessions ls --json` shows them")));
        }
        return Ok(Some(p.clone()));
    }
    if !o.here {
        return Ok(None);
    }
    let dir = std::env::current_dir().map_err(|e| err(format!("can't read this folder: {e}")))?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    model::project_for_dir(&w.items, &dir, home.as_deref())
        .map(|project| Some(project.to_owned()))
        .ok_or_else(|| err(format!("no sessions were started in {} or above it", dir.display())))
}

/// One row per session: mark, short id, age, project (checkout for --repo), title.
/// A pipe gets whole checkout paths; a terminal gives the space to the title.
fn rows_text<'a>(
    w: &World,
    idx: &[usize],
    width: usize,
    tree: impl Fn(&Item) -> Option<&'a git::Worktree>,
) -> String {
    let labels: Vec<_> = idx
        .iter()
        .map(|&i| {
            let it = &w.items[i];
            match tree(it) {
                None => clip(&it.project, PROJECT_MAX),
                Some(t) if width == usize::MAX => sanitize(&t.worktree_root),
                Some(t) => {
                    let name = Path::new(&t.worktree_root)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&t.worktree_root);
                    clip(&sanitize(name), PROJECT_MAX)
                }
            }
        })
        .collect();
    let pw = labels.iter().map(|l| l.width()).max().unwrap_or(0);
    let mut s = String::new();
    for (&i, label) in idx.iter().zip(&labels) {
        let it = &w.items[i];
        let line = format!(
            "{} {}  {:>3}  {}  {}{}{}{}{}",
            mark(w, it),
            w.catalog.short(it),
            ui::ago(it.mtime),
            pad(label, pw),
            if it.replies.new_reply() { "✦ " } else { "" },
            if it.is_helper() { "[helper] " } else { "" },
            it.model
                .as_ref()
                .map(|m| format!("[{m}] "))
                .unwrap_or_default(),
            ui::host_pull_label(it)
                .map(|s| format!("{s} · "))
                .unwrap_or_default(),
            one_line(it.display_name())
        );
        s.push_str(&clip(&line, width));
        s.push('\n');
    }
    s
}

/// The one state worth a glyph, in the dashboard's order: waiting on you, running, unfinished.
fn mark(w: &World, it: &Item) -> char {
    if it.waiting_for(&w.live).is_some() {
        '◆'
    } else if it.is_running(&w.live) {
        '◉'
    } else if it.open {
        '▶'
    } else {
        ' '
    }
}

// ---------- show ----------

fn show(o: &Opts) -> Result<(), Fail> {
    let (w, i) = session(one_ref(o, "show")?)?;
    let it = &w.items[i];
    let d = it
        .detail
        .clone()
        .unwrap_or_else(|| model::read_detail(it.source, &it.file));
    // The full read also sees titles between the list's head and tail windows.
    let title = d.custom.as_deref().or(d.ai.as_deref()).unwrap_or(&it.name);

    if o.json {
        let full = ShowJson {
            session: SessionJson {
                model: d.model.as_deref().or(it.model.as_deref()),
                ..session_json(&w, it, title)
            },
            prompts: (it.source != Source::Agy).then_some(d.count),
            last_prompt: d.last.as_deref(),
            recap: d.recap.as_deref(),
            summary: d.summary.as_deref(),
            last_reply: d.reply.as_deref(),
            tokens: d.tokens,
        };
        out(&format!("{}\n", serde_json::to_string(&full).expect("plain data")));
        return Ok(());
    }

    let mut s = format!("{}\n", one_line(it.alias.as_deref().unwrap_or(title)));
    let mut field = |k: &str, v: &str| s.push_str(&format!("  {k:<9} {v}\n"));
    if it.alias.is_some() {
        field("title", &one_line(title));
    }
    field("ref", &it.reference());
    if let Some(host) = discover::host() {
        field("host", host);
        if let Some(note) = ui::host_pull_label(it) {
            field("snapshot", &note);
        }
    }
    if let Some(model) = d.model.as_ref().or(it.model.as_ref()) {
        field("model", model);
    }
    if it.source != Source::Claude {
        field("source", it.source.as_str());
    }
    match it.cwd.as_deref() {
        Some(cwd) => field("project", &format!("{} · {cwd}", it.project)),
        None => field("project", &it.project),
    }
    if let Some(b) = d.branch.as_deref().or(it.branch.as_deref()) {
        field("branch", b);
    }
    let n = d.count;
    if it.source == Source::Agy {
        field("updated", &format!("{} ago", ui::ago(it.mtime)));
        field("coverage", sessio::agy::SUMMARY_ONLY);
    } else {
        field(
            "updated",
            &format!(
                "{} ago · {n} prompt{}",
                ui::ago(it.mtime),
                if n == 1 { "" } else { "s" }
            ),
        );
    }
    if let Some(job) = &it.background {
        let mut status = job.label();
        if let Some(why) = &job.waiting_for {
            status.push_str(" · ");
            status.push_str(why);
        }
        field("status", &status);
    } else if let Some(l) = it.live(&w.live) {
        let what = if l.needs_you() {
            "◆ waiting on you"
        } else {
            "◉ running"
        };
        field("status", &format!("{what} — {}", ui::running_where(l)));
    }
    if let Some(why) = it.open_why() {
        field("open", &format!("▶ {why}"));
    }
    if w.archived(it) {
        field("archived", "yes");
    }
    if it.pinned {
        field("pinned", "yes");
    }
    if it.replies.new_reply() {
        field("new reply", "✦ since your dashboard preview");
    }
    if let Some(t) = &d.tokens {
        field("tokens", &ui::tokens_fmt(t));
    }

    let mut section = |label: &str, body: Option<&str>| {
        if let Some(b) = body.filter(|b| !b.trim().is_empty()) {
            s.push_str(&format!("\n{label}\n"));
            for line in b.lines() {
                if !line.is_empty() {
                    s.push_str("  ");
                }
                s.push_str(line);
                s.push('\n');
            }
        }
    };
    match d.recap.as_deref() {
        Some(r) => section("recap", Some(r)),
        None => section("summary", d.summary.as_deref()),
    }
    section("first prompt", d.first.as_deref());
    if d.count > 1 {
        section("last prompt", d.last.as_deref());
    }
    section("last reply", d.reply.as_deref());
    out(&s);
    Ok(())
}

#[derive(serde::Serialize)]
struct TailJson {
    r#ref: String,
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<&'static str>,
    transcript: String,
    observed_at: String,
    #[serde(flatten)]
    tail: parse::ConversationTail,
}

fn tail(o: &Opts) -> Result<(), Fail> {
    let arg = one_ref(o, "tail")?;
    // No World: a tail needs neither other transcripts' contents nor local git, archive or pid state.
    let catalog = Catalog::scan();
    let row = catalog.resolve(arg)?;
    let limit = match o.limit {
        Some(0) => usize::MAX,
        n => n.unwrap_or(DEFAULT_LIMIT),
    };
    let reference = row.source.qualified(&row.id);
    let tail = parse::conversation_tail(row.source, &row.file, parse::CLI_TAIL_CAP, limit)
        .map_err(|e| {
            err(format!(
                "cannot read transcript for {}: {e}",
                one_line(&sanitize(&reference))
            ))
        })?;
    let result = TailJson {
        r#ref: reference,
        source: row.source.as_str(),
        host: discover::host(),
        transcript: row.file.display().to_string(),
        observed_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        tail,
    };
    if o.json {
        out(&format!(
            "{}\n",
            serde_json::to_string(&result).expect("plain data")
        ));
    } else {
        let origin = result
            .host
            .map_or_else(|| "transcript".into(), |h| format!("pulled snapshot @{h}"));
        let mut s = format!(
            "{} · {origin} · read at {}\n",
            one_line(&sanitize(&result.r#ref)),
            result.observed_at
        );
        if result.tail.truncated {
            s.push_str("… earlier transcript omitted\n");
        }
        if result.tail.entries.is_empty() {
            s.push_str("no conversation entries in the transcript window\n");
        }
        for entry in result.tail.entries {
            let who = match entry.who {
                parse::Who::You => "you",
                parse::Who::Assistant => result.source,
                parse::Who::Tool => "tool",
            };
            let at = entry.at.as_deref().unwrap_or("time unknown");
            s.push_str(&format!(
                "{at}  {who}: {}\n",
                entry.text.replace('\n', "\n  ")
            ));
        }
        out(&s);
    }
    Ok(())
}

// ---------- --host / pull ----------

fn doctor(o: &Opts) -> Result<(), Fail> {
    if !o.args.is_empty() {
        return Err(usage_err(
            "doctor takes no arguments; use --json for a structured report",
        ));
    }
    let report = sessio::doctor::report();
    if o.json {
        out(&format!(
            "{}\n",
            serde_json::to_string(&report).expect("plain data")
        ));
    } else {
        let mut s = String::new();
        for r in report.sources {
            let path = one_line(&sanitize(r.root.as_deref().unwrap_or("(no absolute home)")));
            let n = r
                .records
                .map(|n| format!(", {n} records"))
                .unwrap_or_default();
            let cli = if r.cli_on_path {
                "on PATH"
            } else {
                "not on PATH (needed to resume)"
            };
            s.push_str(&format!(
                "{}: {}{n} · {path} · CLI {cli}\n",
                r.source, r.status
            ));
        }
        let rg = if report.ripgrep {
            "found"
        } else {
            "not found (needed for transcript text search)"
        };
        s.push_str(&format!(
            "ripgrep: {rg}\nplatform: {} · Ghostty: {}\n",
            report.platform, report.ghostty
        ));
        for p in report.pulled {
            let when = p.at.map_or_else(|| "unknown".into(), ago_words);
            s.push_str(&format!("@{}: host last pulled {when}\n", p.host));
        }
        out(&s);
    }
    Ok(())
}

/// Point this process at a pulled machine's copy. Refuses a host never pulled, rather than
/// showing an empty list that reads as "nothing happened there".
fn use_host(host: Option<&str>) -> Result<(), Fail> {
    let Some(h) = host else { return Ok(()) };
    if !discover::valid_host(h) {
        return Err(usage_err(format!("'{h}' is not a host name (letters, digits, '.', '_', '-')")));
    }
    if !discover::host_home(h).join("projects").is_dir() {
        return Err(err(format!("nothing pulled from '{h}' yet — run `sessions pull {h}` first")));
    }
    discover::set_host(h).map_err(err)?;
    // Under a terminal, say whose sessions these are and how old the copy is. Never on a pipe,
    // so `--json` and `| grep` see only the answer.
    if std::io::stderr().is_terminal() {
        eprintln!("{}", host_note(h));
    }
    Ok(())
}

/// The dashboard's `--host <name>` (or `--host=<name>`), checked the way the commands check it.
/// `Err` carries the exit status, after the reason has been printed.
pub fn dashboard_host(args: &[String]) -> Result<(), i32> {
    let mut host = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--host" {
            host = Some(it.next().cloned().ok_or(()).map_err(|()| {
                eprintln!("sessions: --host needs a value");
                2
            })?);
        } else if let Some(v) = a.strip_prefix("--host=") {
            host = Some(v.to_string());
        }
    }
    use_host(host.as_deref()).map_err(|f| match f {
        Fail::Usage(m) => {
            eprintln!("sessions: {m}");
            2
        }
        Fail::Error(m) => {
            eprintln!("sessions: {m}");
            1
        }
        Fail::Reported => 1,
    })
}

/// `@lansium · read-only copy of the last 14 days, pulled 3h ago`.
fn host_note(h: &str) -> String {
    match sessio::pull::stamp(h) {
        Some(s) => format!("@{h} · read-only copy {}, pulled {}", window_words(s.days), ago_words(s.at)),
        None => format!("@{h} · read-only copy, last pull did not finish"),
    }
}

/// `of the last 14 days` / `of everything`.
fn window_words(days: u32) -> String {
    if days == 0 { "of everything".into() } else { format!("of the last {days} days") }
}

/// `just now` under a minute, else `3h ago`. `ui::ago` never says less than a minute, which
/// read wrong straight after a pull.
fn ago_words(ms: i64) -> String {
    if model::now_ms().saturating_sub(ms) < 60_000 {
        "just now".into()
    } else {
        format!("{} ago", ui::ago(ms))
    }
}

fn pull_cmd(o: &Opts) -> Result<(), Fail> {
    let host = match o.args.as_slice() {
        [] => {
            if o.days.is_some() {
                return Err(usage_err("--days needs a host to pull from"));
            }
            let hosts = sessio::pull::pulled();
            if o.json {
                out(&format!("{}\n", serde_json::to_string(&hosts).expect("plain data")));
            } else if hosts.is_empty() {
                eprintln!("nothing pulled yet — `sessions pull <host>` copies one over ssh");
            } else {
                let mut s = String::new();
                for p in &hosts {
                    let when = p.at.map_or_else(|| "never finished".to_string(), ago_words);
                    let what = p.days.map(|d| format!(" · {}", window_words(d))).unwrap_or_default();
                    s.push_str(&format!("{}  pulled {when}{what}\n", p.host));
                }
                out(&s);
            }
            return Ok(());
        }
        [h] => h,
        _ => return Err(usage_err("pull takes one host")),
    };
    if !discover::valid_host(host) {
        return Err(usage_err(format!("'{host}' is not a host name (letters, digits, '.', '_', '-')")));
    }
    let days = o.days.unwrap_or(DEFAULT_DAYS);
    if std::io::stderr().is_terminal() {
        let window = if days == 0 { "every transcript".to_string() } else { format!("the last {days} days") };
        eprintln!("⏳ pulling {window} from {host} …");
    }
    let r = sessio::pull::pull(host, days).map_err(err)?;
    if o.json {
        out(&format!("{}\n", serde_json::to_string(&r).expect("plain data")));
    } else {
        let back = r.oldest.map(|t| format!(", changed since {}", local_time(t, model::now_ms()))).unwrap_or_default();
        out(&format!(
            "{} transcripts{back} · {} from {host} · read them with `sessions digest --host {host}`\n",
            r.files,
            size_fmt(r.bytes)
        ));
    }
    Ok(())
}

fn size_fmt(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.0} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} kB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

// ---------- digest ----------

/// `30m`, `12h`, `2d`, `1w` back from `now`, or `today` from local midnight.
fn since_ms(s: &str, now: i64) -> Result<i64, Fail> {
    if s == "today" {
        use chrono::{Local, TimeZone};
        let midnight = Local::now().date_naive().and_hms_opt(0, 0, 0).expect("midnight exists");
        return Local
            .from_local_datetime(&midnight)
            .earliest()
            .map(|t| t.timestamp_millis())
            .ok_or_else(|| err("can't place today's midnight in this time zone"));
    }
    let bad = || usage_err(format!("--since takes 30m, 12h, 2d, 1w or today, not '{s}'"));
    let unit = s.chars().last().ok_or_else(bad)?;
    let n: i64 = s[..s.len() - unit.len_utf8()].parse().map_err(|_| bad())?;
    let ms = match unit {
        'm' => 60_000,
        'h' => 3_600_000,
        'd' => 86_400_000,
        'w' => 7 * 86_400_000,
        _ => return Err(bad()),
    };
    if n <= 0 {
        return Err(bad());
    }
    Ok(now - n.saturating_mul(ms))
}

#[derive(serde::Serialize)]
struct DigestJson<'a> {
    #[serde(flatten)]
    session: SessionJson<'a>,
    recap: Option<&'a str>,
    summary: Option<&'a str>,
    prompts: Vec<PromptJson<'a>>,
    earlier_prompts: usize,
    files: &'a [String],
}

#[derive(serde::Serialize)]
struct PromptJson<'a> {
    at: Option<String>,
    text: &'a str,
}

fn digest(o: &Opts) -> Result<(), Fail> {
    if !o.args.is_empty() {
        return Err(usage_err("digest takes no text; --since sets the window"));
    }
    let now = model::now_ms();
    let window = o.since.as_deref().unwrap_or(DEFAULT_SINCE);
    let since = since_ms(window, now)?;
    // A copy only reaches back as far as its pull asked: past that, say so, rather than let a
    // short answer read as a quiet week.
    let shallow = discover::host().and_then(sessio::pull::stamp).and_then(|s| {
        let reach = s.at - i64::from(s.days) * 86_400_000;
        (s.days > 0 && since < reach).then_some(s.days)
    });
    let w = World::from_catalog(Catalog::scan(), vec![], false)?;
    let project = project_filter(o, &w)?;

    // A session counts when something happened in it inside the window: a prompt, or a file
    // written. Opening one (a layout restore, a resume with no prompt) moves its mtime and
    // nothing else, so the mtime only picks the candidates.
    let mut picked: Vec<(usize, parse::Activity)> = w
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.mtime >= since && !w.archived(it))
        .filter(|(_, it)| project.as_ref().is_none_or(|p| it.project == *p))
        .filter_map(|(i, it)| {
            let a = match it.source {
                Source::Claude => parse::activity(&it.file, since),
                Source::Copilot | Source::Codex | Source::Agy => return None,
            };
            (!a.prompts.is_empty() || !a.files.is_empty()).then_some((i, a))
        })
        .collect();
    let quiet = w
        .items
        .iter()
        .filter(|it| it.mtime >= since && !w.archived(it) && it.source == Source::Claude)
        .filter(|it| project.as_ref().is_none_or(|p| it.project == *p))
        .count()
        - picked.len();
    // Newest activity first, which is also the order the projects appear in.
    // The newest prompt or file write: what happened, not when the file was last opened.
    let last_at = |i: usize, a: &parse::Activity| a.last_ms.unwrap_or(w.items[i].mtime);
    picked.sort_by_key(|(i, a)| std::cmp::Reverse(last_at(*i, a)));
    let limit = o.limit.unwrap_or(0);
    if limit > 0 {
        picked.truncate(limit);
    }
    let details: Vec<parse::Detail> =
        picked.iter().map(|(i, _)| model::read_detail(w.items[*i].source, &w.items[*i].file)).collect();

    if o.json {
        let rows: Vec<DigestJson> = picked
            .iter()
            .zip(&details)
            .map(|((i, a), d)| {
                let it = &w.items[*i];
                let title = d.custom.as_deref().or(d.ai.as_deref()).unwrap_or(&it.name);
                DigestJson {
                    session: session_json(&w, it, title),
                    recap: d.recap.as_deref(),
                    summary: d.summary.as_deref(),
                    prompts: a
                        .prompts
                        .iter()
                        .map(|(t, text)| PromptJson { at: t.and_then(iso), text })
                        .collect(),
                    earlier_prompts: a.earlier,
                    files: &a.files,
                }
            })
            .collect();
        out(&format!("{}\n", serde_json::to_string(&rows).expect("plain data")));
        return Ok(());
    }

    let width = term_width();
    let projects: Vec<&str> = {
        let mut seen = HashSet::new();
        picked.iter().map(|(i, _)| w.items[*i].project.as_str()).filter(|p| seen.insert(*p)).collect()
    };
    let whose = discover::host().map_or_else(|| "this machine".to_string(), |h| format!("@{h}"));
    let n = picked.len();
    let mut s = format!(
        "{whose} · since {} ({window}) · {n} session{} in {} project{}\n",
        local_time(since, now),
        if n == 1 { "" } else { "s" },
        projects.len(),
        if projects.len() == 1 { "" } else { "s" },
    );
    if let Some(days) = shallow {
        let h = discover::host().unwrap_or_default();
        s.push_str(&format!(
            "the copy only holds the last {days} days before its pull · `sessions pull {h} --days 0` copies everything\n"
        ));
    }
    if n == 0 {
        s.push_str("nothing typed or written in that window\n");
    }
    for p in &projects {
        s.push_str(&format!("\n{p}\n"));
        for ((i, a), d) in picked.iter().zip(&details).filter(|((i, _), _)| w.items[*i].project == *p) {
            let it = &w.items[*i];
            let title = d.custom.as_deref().or(d.ai.as_deref()).unwrap_or(&it.name);
            // Claude Code records `HEAD` for a folder that is not a repository.
            let branch = d
                .branch
                .as_deref()
                .or(it.branch.as_deref())
                .filter(|b| *b != "HEAD")
                .map(|b| format!("  [{b}]"))
                .unwrap_or_default();
            // The age is of the last prompt, not of the file: opening a session (a layout
            // restore) touches the file without anything happening in it.
            let head = format!(
                "  {}  {:>3}  {}{branch}",
                w.catalog.short(it),
                ui::ago(last_at(*i, a)),
                one_line(it.alias.as_deref().unwrap_or(title))
            );
            s.push_str(&clip(&head, width));
            s.push('\n');
            // The recap is the best single answer to "what happened", so it is never clipped.
            if let Some(r) = d.recap.as_deref().or(d.summary.as_deref()).filter(|r| !r.trim().is_empty()) {
                s.push_str(&format!("    recap  {}\n", one_line(r)));
            }
            let skip = a.prompts.len().saturating_sub(DIGEST_PROMPTS);
            for (k, (t, text)) in a.prompts.iter().skip(skip).enumerate() {
                let label = if k == 0 { "you" } else { "" };
                let at = t.map(|t| local_time(t, now)).unwrap_or_default();
                let line = format!("    {label:<5}  {at:>9}  {}", one_line(&parse::prompt_brief(text)));
                s.push_str(&clip(&line, width.min(DIGEST_LINE_MAX)));
                s.push('\n');
            }
            let before = a.earlier + skip;
            if before > 0 {
                s.push_str(&format!("           + {before} earlier prompt{}\n", if before == 1 { "" } else { "s" }));
            }
            if !a.files.is_empty() {
                let cwd = it.cwd.as_deref().map(Path::new);
                let names: Vec<String> = a
                    .files
                    .iter()
                    .take(DIGEST_FILES)
                    .map(|f| match cwd.and_then(|c| Path::new(f).strip_prefix(c).ok()) {
                        Some(rel) => rel.display().to_string(),
                        None => f.clone(),
                    })
                    .collect();
                let more = a.files.len().saturating_sub(DIGEST_FILES);
                let tail = if more > 0 { format!(" · +{more} more") } else { String::new() };
                s.push_str(&clip(&format!("    files  {}{tail}", names.join(" · ")), width));
                s.push('\n');
            }
        }
    }
    if quiet > 0 {
        s.push_str(&format!(
            "\n{quiet} more opened in that window with nothing typed or written\n"
        ));
    }
    out(&s);
    Ok(())
}

fn iso(ms: i64) -> Option<String> {
    chrono::DateTime::from_timestamp_millis(ms).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// `14:05` today, `Mon 14:05` this week, `3 Nov 14:05` before that, in local time.
fn local_time(ms: i64, now: i64) -> String {
    use chrono::{Local, TimeZone};
    let (Some(t), Some(n)) = (Local.timestamp_millis_opt(ms).single(), Local.timestamp_millis_opt(now).single())
    else {
        return String::new();
    };
    if t.date_naive() == n.date_naive() {
        t.format("%H:%M").to_string()
    } else if (n - t).num_days() < 6 {
        t.format("%a %H:%M").to_string()
    } else {
        t.format("%-d %b %H:%M").to_string()
    }
}

// ---------- resume / reply / archive ----------

#[derive(serde::Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
enum ResumeVerdict<'a> {
    Resume,
    Running { pid: i32, tty: Option<&'a str> },
    Background,
    FolderGone,
    NotAFolder,
    Unreadable,
    Pulled { host: &'a str },
}

#[derive(serde::Serialize)]
struct ResumeCheck<'a> {
    r#ref: String,
    #[serde(flatten)]
    verdict: ResumeVerdict<'a>,
    command: &'a str,
    cwd: Option<&'a str>,
}

fn resume_cmd(o: &Opts) -> Result<(), Fail> {
    let arg = one_ref(o, "resume")?;
    let catalog = Catalog::scan();
    let row = catalog.resolve(arg)?;
    // A preflight needs just this transcript, not the dashboard load (which refreshes git
    // and may migrate or release an archive entry). Use the same target for the real resume.
    let head = row.head();
    if head.first.is_none() && !matches!(row.source, Source::Codex | Source::Agy) {
        return Err(err(format!(
            "session {} has no prompts in it",
            row.source.qualified(&row.id)
        )));
    }
    let cwd = head.cwd.as_deref().map(Path::new);
    let manual = resume::manual_command(cwd, row.source, &row.id);
    use ResumeVerdict::*;
    let report = |verdict: ResumeVerdict, message: &str| {
        let blocked = matches!(verdict, FolderGone | NotAFolder | Unreadable);
        if o.json {
            let check = ResumeCheck {
                r#ref: row.source.qualified(&row.id),
                command: if matches!(verdict, Background) {
                    "claude agents"
                } else {
                    &manual
                },
                cwd: head.cwd.as_deref(),
                verdict,
            };
            out(&format!(
                "{}\n",
                serde_json::to_string(&check).expect("plain data")
            ));
        } else {
            out(&format!("{}\n", sanitize(message)));
        }
        if blocked {
            Err(Fail::Reported)
        } else {
            Ok(())
        }
    };
    if o.check && row.id.chars().any(char::is_control) {
        return Err(err(
            "cannot print a resume command for an id containing control characters",
        ));
    }
    if let Some(host) = &o.host {
        // Parsing admits --host only in check mode. Its cwd and processes belong to that host.
        return report(
            Pulled { host },
            &format!("pulled copy — run on {host}:\n  {manual}"),
        );
    }
    if row.source == Source::Claude
        && sessio::jobs::snapshot(Some(&catalog.rows)).contains_key(&row.id)
    {
        if o.check {
            return report(
                Background,
                &format!("background job — {}", sessio::jobs::OPEN),
            );
        }
        if o.print {
            out("claude agents\n");
            return Ok(());
        }
        return Err(err(sessio::jobs::OPEN));
    }
    let live = (row.source == Source::Claude).then(sessio::live::scan);
    let running = live.as_ref().and_then(|l| l.get(&row.id));

    if o.print {
        if let Some(l) = running {
            eprintln!("note: already running ({}) — this would open it twice", ui::running_where(l));
        }
        out(&format!("{manual}\n"));
        return Ok(());
    }
    // The dashboard's guard: a second `claude` on the same transcript and both append to it.
    if let (Some(l), false) = (running, o.force) {
        let guard = format!(
            "already running ({}) — go to that window, or pass --force to open it twice",
            ui::running_where(l)
        );
        if o.check {
            return report(
                Running {
                    pid: l.pid,
                    tty: (!l.tty.is_empty()).then_some(&l.tty),
                },
                &guard,
            );
        }
        return Err(err(guard));
    }
    if o.check {
        let (verdict, advice) = match cwd {
            Some(dir) => match dir.metadata() {
                Ok(m) if m.is_dir() => (Resume, format!("would resume here:\n  {manual}")),
                Ok(_) => (
                    NotAFolder,
                    format!("cannot resume: not a folder: {}", dir.display()),
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
                    FolderGone,
                    format!("cannot resume: folder gone: {}", dir.display()),
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => (
                    NotAFolder,
                    format!("cannot resume: not a folder: {}", dir.display()),
                ),
                Err(e) => (
                    Unreadable,
                    format!("cannot check folder {}: {e}", dir.display()),
                ),
            },
            None => (
                Resume,
                format!(
                    "would resume here in the current folder (no folder recorded):\n  {manual}"
                ),
            ),
        };
        return report(verdict, &advice);
    }
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        return Err(err(format!("resume needs an interactive terminal. Run it yourself:\n  {manual}")));
    }
    let e = resume::resume_in_place(cwd, &resume::resume_argv(row.source, &row.id)); // returns only on failure
    Err(err(format!(
        "couldn't launch {} ({e}). Run it yourself:\n  {manual}",
        resume::program(row.source)
    )))
}

/// `layout save|restore|show [file]`. The file defaults to `<claude-home>/.sessio/layout.json`.
#[cfg(not(target_os = "macos"))]
fn spotlight_cmd(_o: &Opts) -> Result<(), Fail> {
    Err(err("spotlight launchers are macOS only (they jump to a Rex or Ghostty pane)"))
}

#[cfg(target_os = "macos")]
fn spotlight_cmd(o: &Opts) -> Result<(), Fail> {
    use sessio::spotlight::{self, Open, Paths};
    let sub = match o.args.as_slice() {
        [sub] => sub.as_str(),
        [] => return Err(usage_err("spotlight needs install, sync, status or uninstall")),
        _ => return Err(usage_err("spotlight takes one subcommand")),
    };
    // Running Claude Code sessions with a terminal: the ones a launcher can jump to.
    let open = || -> Vec<Open> {
        let Ok(w) = World::from_catalog(Catalog::scan(), vec![], false) else {
            return vec![];
        };
        w.items
            .iter()
            .filter(|it| it.live(&w.live).is_some_and(|l| !l.tty.is_empty()))
            .map(|it| Open { id: it.id.clone(), project: it.project.clone(), title: it.name.clone() })
            .collect()
    };
    let p = Paths::user().ok_or_else(|| err("HOME is not set"))?;
    let msg = match sub {
        "install" => {
            let focus = spotlight::bundled_focus_binary().ok_or_else(|| {
                err("sessio-focus isn't next to this sessions binary; reinstall sessio (npm, Homebrew or cargo install sessio)")
            })?;
            spotlight::install(&p, &focus, &open()).map_err(err)?
        }
        "sync" => spotlight::sync(&p, &open()).map_err(err)?,
        "status" => spotlight::status(&p),
        "uninstall" => spotlight::uninstall(&p).map_err(err)?,
        other => {
            return Err(usage_err(format!("spotlight: unknown subcommand '{other}' (install, sync, status, uninstall)")))
        }
    };
    out(&format!("{msg}\n"));
    Ok(())
}

fn layout_cmd(o: &Opts) -> Result<(), Fail> {
    use sessio::layout;
    let (sub, file) = match o.args.as_slice() {
        [sub] => (sub.as_str(), layout::default_file()),
        [sub, file] => (sub.as_str(), PathBuf::from(file)),
        [] => return Err(usage_err("layout needs save, restore or show")),
        _ => return Err(usage_err("layout takes a subcommand and at most one file")),
    };
    if o.json && sub != "show" {
        return Err(usage_err("--json goes with `layout show`"));
    }
    if o.auto && sub != "save" {
        return Err(usage_err("--auto goes with `layout save`"));
    }
    match sub {
        "save" => out(&format!("{}\n", layout::save(&file, o.auto).map_err(err)?)),
        "restore" => out(&format!("{}\n", layout::restore(&file).map_err(err)?)),
        "show" => {
            let l = layout::load(&file).map_err(err)?;
            if o.json {
                out(&format!("{}\n", serde_json::to_string_pretty(&l).expect("plain data")));
                return Ok(());
            }
            let guard = layout::resume_guard();
            let mut s = format!("saved {}\n", l.saved_at);
            for (wi, w) in l.windows.iter().enumerate() {
                let on = w.space.map(|n| format!(" (Desktop {n})")).unwrap_or_default();
                s.push_str(&format!("window {}{on}\n", wi + 1));
                for (ti, t) in w.tabs.iter().enumerate() {
                    let mark = if ti == w.selected_tab && w.tabs.len() > 1 { " (selected)" } else { "" };
                    if w.tabs.len() > 1 {
                        s.push_str(&format!("  tab {}{mark}\n", ti + 1));
                    }
                    let indent = if w.tabs.len() > 1 { "    " } else { "  " };
                    layout::describe(&layout::tree_for(t), &t.panes, &guard, indent, &mut s);
                }
            }
            out(&s);
        }
        other => return Err(usage_err(format!("layout: unknown subcommand '{other}' (save, restore, show)"))),
    }
    Ok(())
}

/// One turn through `claude -p --resume`, as `^r` sends it, with the answer on stdout.
fn reply(o: &Opts) -> Result<(), Fail> {
    let Some((id, words)) = o.args.split_first() else {
        return Err(usage_err("reply needs a session ref and a message"));
    };
    let msg = if words == ["-"] {
        let mut m = String::new();
        std::io::stdin()
            .read_to_string(&mut m)
            .map_err(|e| err(format!("couldn't read the message from stdin: {e}")))?;
        m
    } else {
        words.join(" ")
    };
    if msg.trim().is_empty() {
        return Err(usage_err("reply needs a message"));
    }
    let (w, i) = session(id)?;
    let it = &w.items[i];
    if it.source != Source::Claude {
        return Err(err(format!(
            "reply is Claude-only — resume this {} session instead: sessions resume {}",
            it.source.as_str(),
            it.reference()
        )));
    }
    // There is no safe way to put text into the stdin of a `claude` someone is sitting in front of.
    if it.background.is_some() {
        return Err(err(sessio::jobs::OPEN));
    }
    if let Some(l) = it.live(&w.live) {
        return Err(err(format!("that session is running ({}) — answer it there", ui::running_where(l))));
    }
    if std::io::stderr().is_terminal() {
        eprintln!(
            "⏳ sending to \"{}\" …",
            clip(&one_line(it.display_name()), 60)
        );
    }

    let mut cmd = Command::new("claude");
    cmd.args(resume::reply_args(&it.file, &it.id, &msg))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = it.cwd.as_deref() {
        cmd.current_dir(dir);
    }
    let child = cmd
        .spawn()
        .map_err(|e| err(format!("reply not started: couldn't run claude: {e}")))?;
    // Once spawned, even a nonzero exit can follow a transcript write or a repository action.
    let reference = it.reference();
    let unknown = |why: String| {
        if o.json {
            reply_receipt(&reference, None);
        }
        err(format!(
            "reply outcome unknown: {why}\nInspect `sessions tail {reference}` before considering another send."
        ))
    };
    let res = child
        .wait_with_output()
        .map_err(|e| unknown(format!("couldn't read claude's answer: {e}")))?;
    if !res.status.success() {
        let why = sanitize(&String::from_utf8_lossy(&res.stderr));
        let why = why.trim();
        return Err(unknown(if why.is_empty() {
            format!("claude failed ({})", res.status)
        } else {
            format!("claude failed ({}): {why}", res.status)
        }));
    }
    if o.json {
        let stdout = std::str::from_utf8(&res.stdout)
            .map_err(|_| unknown("claude returned non-UTF-8 output".into()))?;
        let text = sanitize(stdout);
        if text.trim().is_empty() {
            return Err(unknown("claude returned no answer".into()));
        }
        reply_receipt(&reference, Some(text.strip_suffix('\n').unwrap_or(&text)));
    } else {
        let mut text = sanitize(&String::from_utf8_lossy(&res.stdout));
        if !text.ends_with('\n') {
            text.push('\n');
        }
        out(&text);
    }
    Ok(())
}

fn reply_receipt(reference: &str, answer: Option<&str>) {
    let j = ReplyJson {
        r#ref: reference,
        outcome: if answer.is_some() {
            "answered"
        } else {
            "unknown"
        },
        answer,
    };
    out(&format!(
        "{}\n",
        serde_json::to_string(&j).expect("plain data")
    ));
}

fn name(o: &Opts) -> Result<(), Fail> {
    let (arg, label) = match (o.args.as_slice(), o.clear) {
        ([arg, label], false) => (
            arg,
            Some(store::alias_label(label).ok_or_else(|| {
                usage_err("name needs a nonblank, single-line label without control characters")
            })?),
        ),
        ([arg], true) => (arg, None),
        _ => {
            return Err(usage_err(
                "use `sessions name <ref> \"label\"` or `sessions name <ref> --clear`",
            ))
        }
    };
    let catalog = Catalog::scan();
    let row = catalog.resolve(arg)?;
    let reference = row.source.qualified(&row.id);
    store::set_alias(&reference, label).map_err(|e| err(format!("can't save alias: {e}")))?;
    let reference = sanitize(&reference);
    match label {
        Some(label) => out(&format!("named  {reference}  {label}\n")),
        None => out(&format!("alias cleared  {reference}\n")),
    }
    Ok(())
}

fn pin(o: &Opts, pinned: bool) -> Result<(), Fail> {
    let arg = one_ref(o, if pinned { "pin" } else { "unpin" })?;
    // A vanished transcript can still be unpinned by its exact saved ref. Never resolve a
    // saved ref as a prefix of some other, newer session.
    let pins = store::local_pins().map_err(|e| err(format!("can't read pins: {e}")))?;
    let reference = if pins.contains(arg) {
        arg.to_owned()
    } else {
        let catalog = Catalog::scan();
        let row = catalog.resolve(arg)?;
        row.source.qualified(&row.id)
    };
    let changed =
        store::set_pin(&reference, pinned).map_err(|e| err(format!("can't save pins: {e}")))?;
    let verb = match (pinned, changed) {
        (true, true) => "pinned",
        (true, false) => "already pinned",
        (false, true) => "unpinned",
        (false, false) => "not pinned",
    };
    out(&format!("{verb}  {}\n", sanitize(&reference)));
    Ok(())
}

fn archive(o: &Opts, archived: bool) -> Result<(), Fail> {
    if o.args.is_empty() {
        let cmd = if archived { "archive" } else { "unarchive" };
        return Err(usage_err(format!("{cmd} needs at least one session ref")));
    }
    let mut s = String::new();
    for arg in &o.args {
        let (mut w, i) = session(arg)?;
        let it = &w.items[i];
        let verb = match (
            archived,
            w.archive.set(&it.key, it.legacy_archive_id(), archived),
        ) {
            (true, true) => "archived",
            (true, false) => "already archived",
            (false, true) => "unarchived",
            (false, false) => "not archived",
        };
        s.push_str(&format!(
            "{verb}  {}  {}\n",
            w.catalog.short(it),
            one_line(it.display_name())
        ));
    }
    out(&s);
    Ok(())
}

/// `^k` as a command: SIGTERM to a running session idle for more than 48 hours, under the same
/// rules. There is no second press to ask for here — running the command is the consent — so the
/// rules themselves are the whole guard, and `kill::end` re-checks the pid before signalling.
fn kill_cmd(o: &Opts) -> Result<(), Fail> {
    let (w, i) = session(one_ref(o, "kill")?)?;
    let it = &w.items[i];
    if it.source != Source::Claude {
        return Err(err(format!(
            "won't end {}: kill is Claude-only",
            it.reference()
        )));
    }
    if it.background.is_some() {
        return Err(err(sessio::jobs::MANAGED));
    }
    let live = it.live(&w.live);
    let v = sessio::kill::verdict(live, it.mtime, model::now_ms());
    if let Some(why) = v.refusal() {
        return Err(err(format!("won't end {}: {why}", w.catalog.short(it))));
    }
    let (Some(l), sessio::kill::Verdict::Stale { idle_ms }) = (live, v) else {
        unreachable!("no refusal means stale, and stale means running");
    };
    let outcome = sessio::kill::end(&it.id, l.pid)
        .map_err(|why| err(format!("won't end {}: {why}", w.catalog.short(it))))?;
    let ended = outcome == sessio::kill::Outcome::Ended;
    let days = sessio::kill::idle_days(idle_ms);
    if o.json {
        let title = one_line(&it.name);
        let j = KillJson {
            id: &it.id,
            r#ref: it.reference(),
            title: &title,
            alias: it.alias.as_deref(),
            pid: l.pid,
            tty: (!l.tty.is_empty()).then_some(l.tty.as_str()),
            idle_days: days,
            ended,
        };
        out(&format!("{}\n", serde_json::to_string(&j).expect("plain data")));
    } else if ended {
        let title = one_line(it.display_name());
        out(&format!(
            "ended  {}  pid {} · idle {days}d  {title}\n",
            w.catalog.short(it),
            l.pid
        ));
    }
    if ended {
        Ok(())
    } else {
        Err(err(format!("sent SIGTERM to pid {} — still running after 3s", l.pid)))
    }
}

// ---------- JSON ----------

#[derive(serde::Serialize)]
struct ReplyJson<'a> {
    r#ref: &'a str,
    outcome: &'static str,
    answer: Option<&'a str>,
}

#[derive(serde::Serialize)]
struct KillJson<'a> {
    id: &'a str,
    r#ref: String,
    title: &'a str,
    alias: Option<&'a str>,
    pid: i32,
    tty: Option<&'a str>,
    idle_days: i64,
    /// `false` when the process was signalled and was still there when the wait ran out.
    ended: bool,
}

#[derive(serde::Serialize)]
struct RunningJson<'a> {
    pid: i32,
    tty: Option<&'a str>,
    /// `idle`, `busy`, `shell` or `waiting`, as Claude Code's registry reports it.
    status: Option<&'a str>,
    waiting_for: Option<&'a str>,
}

#[derive(serde::Serialize)]
struct SessionJson<'a> {
    id: &'a str,
    r#ref: String,
    /// The machine it ran on, under `--host`; absent for this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host_pulled_at: Option<String>,
    model: Option<&'a str>,
    /// Which agent wrote the session, and so which one resumes it.
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    via: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    helper: bool,
    title: &'a str,
    alias: Option<&'a str>,
    project: &'a str,
    cwd: Option<&'a str>,
    #[serde(flatten)]
    worktree: Option<&'a git::Worktree>,
    branch: Option<&'a str>,
    modified: String,
    open: bool,
    open_reason: Option<&'static str>,
    running: Option<RunningJson<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<&'a sessio::jobs::Background>,
    archived: bool,
    pinned: bool,
    first_prompt: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    summary_only: bool,
    new_reply: bool,
    transcript: String,
}

#[derive(serde::Serialize)]
struct ShowJson<'a> {
    #[serde(flatten)]
    session: SessionJson<'a>,
    prompts: Option<usize>,
    last_prompt: Option<&'a str>,
    recap: Option<&'a str>,
    summary: Option<&'a str>,
    last_reply: Option<&'a str>,
    /// Summed once per API response; `null` when the transcript carries no usage data.
    tokens: Option<parse::Usage>,
}

fn session_json<'a>(w: &'a World, it: &'a Item, title: &'a str) -> SessionJson<'a> {
    let some = |s: &'a str| (!s.is_empty()).then_some(s);
    SessionJson {
        id: &it.id,
        r#ref: it.reference(),
        host: discover::host(),
        host_pulled_at: it
            .host_pulled_at
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        model: it.model.as_deref(),
        source: it.source.as_str(),
        via: it.helper_via,
        helper: it.is_helper(),
        title,
        alias: it.alias.as_deref(),
        project: &it.project,
        cwd: it.cwd.as_deref(),
        worktree: None,
        branch: it.branch.as_deref(),
        modified: chrono::DateTime::from_timestamp_millis(it.mtime)
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            .unwrap_or_default(),
        open: it.open,
        open_reason: it.open_why(),
        background: it.background.as_ref(),
        running: it.live(&w.live).map(|l| RunningJson {
            pid: l.pid,
            tty: some(&l.tty),
            status: some(&l.status),
            waiting_for: some(&l.waiting_for),
        }),
        archived: w.archived(it),
        pinned: it.pinned,
        new_reply: it.replies.new_reply(),
        first_prompt: it.first.as_deref(),
        summary_only: it.source == Source::Agy,
        transcript: if it.source == Source::Agy {
            it.file.parent().expect("agy catalog row locator")
        } else {
            &it.file
        }
        .display()
        .to_string(),
    }
}

// ---------- text helpers ----------

/// Print to stdout, and stop quietly if the reader has gone: `sessions ls | head -1` closes the
/// pipe early, and `println!` panics on that.
fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes()).and_then(|_| o.flush());
}

fn term_width() -> usize {
    if !std::io::stdout().is_terminal() {
        return usize::MAX;
    }
    ratatui::crossterm::terminal::size().map_or(usize::MAX, |(c, _)| c as usize)
}

/// A title as one line: a first prompt can run to paragraphs.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most `max` columns wide, by display width, with `…` marking a cut.
fn clip(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let mut w = 0;
    let mut o = String::new();
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        w += cw;
        o.push(c);
    }
    o.push('…');
    o
}

/// Exactly `w` columns: clipped if longer, space-padded if shorter.
fn pad(s: &str, w: usize) -> String {
    let c = clip(s, w);
    let fill = w.saturating_sub(c.width());
    format!("{c}{}", " ".repeat(fill))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn flags_and_values_parse_in_either_spelling() {
        let o = parse("ls", &args(&["-p", "sessio", "--open", "-n", "5", "--json"])).unwrap();
        assert_eq!(o.project.as_deref(), Some("sessio"));
        assert_eq!(o.limit, Some(5));
        assert!(o.open && o.json && !o.running);

        let o = parse("ls", &args(&["--project=my app", "--limit=0"])).unwrap();
        assert_eq!(o.project.as_deref(), Some("my app"));
        assert_eq!(o.limit, Some(0));
    }

    #[test]
    fn a_flag_another_command_owns_is_refused() {
        // Ignoring it would hand an agent that meant `--open` every session instead.
        assert!(matches!(parse("show", &args(&["abc", "--open"])), Err(Fail::Usage(_))));
        assert!(matches!(parse("ls", &args(&["--text"])), Err(Fail::Usage(_))));
        assert!(matches!(parse("ls", &args(&["--opne"])), Err(Fail::Usage(_))));
        assert!(matches!(parse("ls", &args(&["--open=yes"])), Err(Fail::Usage(_))));
        assert!(matches!(parse("ls", &args(&["-n", "many"])), Err(Fail::Usage(_))));
        assert!(matches!(parse("ls", &args(&["--project"])), Err(Fail::Usage(_))));
    }

    #[test]
    fn everything_after_a_double_dash_is_the_message() {
        let o = parse("reply", &args(&["abc", "--", "--help", "-n", "is", "broken"])).unwrap();
        assert!(!o.help);
        assert_eq!(o.args, args(&["abc", "--help", "-n", "is", "broken"]));
        // A lone dash is stdin, not an option.
        assert_eq!(parse("reply", &args(&["abc", "-"])).unwrap().args, args(&["abc", "-"]));
    }

    #[test]
    fn help_is_accepted_by_every_command() {
        for cmd in COMMANDS {
            assert!(parse(cmd, &args(&["--help"])).unwrap().help, "{cmd}");
        }
    }

    #[test]
    fn host_is_refused_by_every_command_that_acts() {
        for cmd in ["resume", "reply", "archive", "unarchive", "kill", "layout", "pull"] {
            assert!(matches!(parse(cmd, &args(&["x", "--host", "h"])), Err(Fail::Usage(_))), "{cmd}");
        }
        for cmd in HOST_COMMANDS {
            assert_eq!(parse(cmd, &args(&["--host", "lansium"])).unwrap().host.as_deref(), Some("lansium"));
        }
    }

    #[test]
    fn since_reads_minutes_hours_days_weeks() {
        let now = 10 * 7 * 86_400_000;
        assert_eq!(since_ms("30m", now).unwrap(), now - 30 * 60_000);
        assert_eq!(since_ms("12h", now).unwrap(), now - 12 * 3_600_000);
        assert_eq!(since_ms("2d", now).unwrap(), now - 2 * 86_400_000);
        assert_eq!(since_ms("1w", now).unwrap(), now - 7 * 86_400_000);
        assert!(since_ms("today", now).is_ok());
        for bad in ["", "d", "0d", "-1d", "1y", "1.5d", "yesterday"] {
            assert!(matches!(since_ms(bad, now), Err(Fail::Usage(_))), "{bad}");
        }
    }

    #[test]
    fn titles_print_on_one_line() {
        assert_eq!(one_line("fix the\n\n  thing\tnow "), "fix the thing now");
    }

    #[test]
    fn clipping_counts_columns_not_bytes() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("abcdefghij", 5), "abcd…");
        assert_eq!(clip("日本語のテキスト", 7), "日本語…");
        assert!(clip("日本語のテキスト", 7).width() <= 7);
        assert_eq!(pad("ab", 4), "ab  ");
        assert_eq!(pad("abcdef", 4), "abc…");
    }

}
