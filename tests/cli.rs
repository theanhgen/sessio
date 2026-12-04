//! The CLI end to end, against a fixture `CLAUDE_CONFIG_DIR` — never the real one, since
//! `archive` writes the archive list and `reply` spends tokens.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};

#[path = "support/late_rename.rs"]
mod late_rename;

const A: &str = "aaaa1111-0000-4000-8000-000000000001";
const B: &str = "aaaa2222-0000-4000-8000-000000000002";
const C: &str = "cccc3333-0000-4000-8000-000000000003";

#[cfg(target_os = "macos")]
#[test]
fn spotlight_status_before_install_finds_rex_with_a_launchd_path() {
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    let rex = bin.join("rex");
    fs::write(&rex, r#"#!/bin/sh
[ "$1" = --autostart=false ] && [ "$2" = --timeout ] && [ -z "$REX_SERVER$REX_BLOCK$REX_CLIENT" ] || exit 1
case "$3" in *ms) shift 3 ;; *) exit 1 ;; esac
case "$*" in
  'api call server.status') echo '{"host_id":"local"}' ;;
  'client ls --json') echo '{"clients":[{"client_id":"test","info":{"kind":"app","platform":"macos"},"principal":{"transport":"unix"}}]}' ;;
  'do -C test client.update.status') echo 'Rex.app is not accepting actions.' >&2; exit 1 ;;
  *) exit 1 ;;
esac
"#).unwrap();
    fs::set_permissions(&rex, fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sessio"))
        .args(["spotlight", "status"])
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", "/usr/bin:/bin")
        .env("REX_SERVER", "synthetic-remote")
        .env("REX_BLOCK", "synthetic-block")
        .env("REX_CLIENT", "synthetic-client")
        .output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("not installed") && text.contains("Rex: reachable\nRemote Control: off"), "{text}");
}

/// Three sessions in two projects, under a throwaway home:
///
/// * A — `alpha`, newest, titled, answered.
/// * B — `beta`, whose folder is a git repo with uncommitted changes.
/// * C — `alpha`, oldest, with a prompt Claude never answered.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let raw = std::env::temp_dir().join(format!("sessio-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&raw);
        fs::create_dir_all(&raw).unwrap();
        // Canonical, because the binary sees the cwd through getcwd: /private/var, not /var.
        let root = raw.canonicalize().unwrap();
        let f = Fixture { root };
        for p in ["alpha/sub", "beta"] {
            fs::create_dir_all(f.work(p)).unwrap();
        }
        let git = Command::new("git").args(["-C"]).arg(f.work("beta")).args(["init", "-q"]).status();
        assert!(matches!(git, Ok(s) if s.success()), "git init failed");
        fs::write(f.work("beta").join("wip.txt"), "unsaved").unwrap();

        let (alpha, beta) = (f.work("alpha"), f.work("beta"));
        f.transcript(A, &alpha, 60, &[
            json!({"type": "ai-title", "aiTitle": "Refactor the parser"}),
            user("please refactor\nthe parser", &alpha, "2026-09-01T10:00:00.000Z"),
            assistant("Done. The needle-in-body word is only here.", "2026-09-01T10:05:00.000Z"),
        ]);
        f.transcript(B, &beta, 3_600, &[
            user("write the docs", &beta, "2026-09-01T09:00:00.000Z"),
            assistant("Written.", "2026-09-01T09:01:00.000Z"),
        ]);
        f.transcript(C, &alpha, 7_200, &[
            user("first\n  question", &alpha, "2026-09-01T08:00:00.000Z"),
            assistant("An answer.", "2026-09-01T08:01:00.000Z"),
            user("and a follow-up nobody answered", &alpha, "2026-09-01T08:02:00.000Z"),
        ]);
        f
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// Under the home directory, because `--here` never walks up past it.
    fn work(&self, p: &str) -> PathBuf {
        self.home().join("work").join(p)
    }

    fn transcript(&self, id: &str, cwd: &Path, age_secs: u64, lines: &[Value]) {
        let label = cwd.to_string_lossy().replace('/', "-");
        let dir = self.root.join("claude/projects").join(label);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{id}.jsonl"));
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        fs::write(&file, body).unwrap();
        let when = SystemTime::now() - Duration::from_secs(age_secs);
        fs::File::options().write(true).open(&file).unwrap().set_modified(when).unwrap();
    }

    /// A Copilot CLI session folder: `workspace.yaml` plus `events.jsonl`. Absent unless a test
    /// adds one, so every other test runs with no Copilot at all.
    fn copilot(&self, id: &str, workspace: &str, age_secs: u64, events: &[Value]) {
        let dir = self.root.join("copilot/session-state").join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("workspace.yaml"), workspace).unwrap();
        let file = dir.join("events.jsonl");
        let body: String = events.iter().map(|l| format!("{l}\n")).collect();
        fs::write(&file, body).unwrap();
        let when = SystemTime::now() - Duration::from_secs(age_secs);
        fs::File::options().write(true).open(&file).unwrap().set_modified(when).unwrap();
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_sessio"));
        c.args(args)
            .env("CLAUDE_CONFIG_DIR", self.root.join("claude"))
            .env_remove("SESSIO_AGENTS")
            // Never the real ~/.copilot, even for a developer who has set COPILOT_HOME.
            .env("COPILOT_HOME", self.root.join("copilot"))
            .env("CODEX_HOME", self.root.join("codex"))
            .env("HOME", self.home())
            .current_dir(&self.root);
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd(args).output().unwrap()
    }

    /// Run a command that must succeed and return its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(o.status.success(), "{args:?} failed: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }

    fn ids(&self, args: &[&str]) -> Vec<String> {
        let v = self.json(args);
        v.as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect()
    }

    /// A stand-in `claude` first on PATH, running `script`.
    fn fake_claude(&self, script: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let bin = self.root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("claude");
        fs::write(&exe, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn user(text: &str, cwd: &Path, ts: &str) -> Value {
    json!({
        "type": "user", "promptSource": "typed", "cwd": cwd, "gitBranch": "main",
        "timestamp": ts, "message": {"role": "user", "content": text},
    })
}

fn assistant(text: &str, ts: &str) -> Value {
    json!({"type": "assistant", "timestamp": ts, "message": {"content": [{"type": "text", "text": text}]}})
}

fn cp_event(ty: &str, data: Value, ts: &str) -> Value {
    json!({"type": ty, "data": data, "id": "e", "timestamp": ts, "parentId": null})
}

const D: &str = "dddd4444-0000-4000-8000-000000000004";

#[test]
fn agy_lists_and_resumes_summary_rows_without_opening_a_body() {
    let f = Fixture::new("agy");
    let root = f.home().join(".gemini/antigravity-cli");
    fs::create_dir_all(root.join("conversations")).unwrap();
    let path = root.join("conversation_summaries.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
        CREATE TABLE conversation_summaries(conversation_id TEXT PRIMARY KEY, title TEXT,
        preview TEXT, workspace_uris TEXT, last_modified_time datetime, step_count INTEGER);",
    )
    .unwrap();
    let cwd = f.work("two samples");
    fs::create_dir_all(&cwd).unwrap();
    let uri = format!("file://{}", cwd.display()).replace(' ', "%20");
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, 'Sample catalog', ?2, ?3,
        '2020-12-03 14:02:01.123456+01:00', 42)",
        rusqlite::params![A, "Compare the \u{7}swatches.", json!([uri]).to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, NULL, NULL, ?2,
        '2020-12-03 14:02:01+01:00', NULL)",
        (D, r#"["file://example.test/work"]"#),
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO conversation_summaries VALUES ('../not-a-session', NULL, NULL, NULL,
        '2020-12-03 14:00:00+01:00', 1);",
    )
    .unwrap();
    fs::write(
        root.join("conversations").join(format!("{D}.db")),
        b"not readable as a transcript",
    )
    .unwrap();
    let catalog_files = || {
        let mut files: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| (e.file_name(), fs::read(e.path()).unwrap()))
            .collect();
        files.sort();
        files
    };
    let live_files = catalog_files();
    assert!(root.join("conversation_summaries.db-wal").exists());
    assert_eq!(f.ids(&["ls", "--source", "agy", "--json"]), [A, D]);
    let shown = f.json(&["show", "agy:aaaa", "--json"]);
    assert_eq!(shown["ref"], format!("agy:{A}"));
    assert_eq!(shown["title"], "Sample catalog");
    assert_eq!(shown["summary"], "Compare the swatches.");
    assert_eq!(shown["summary_only"], true);
    assert_eq!(shown["transcript"], path.to_str().unwrap());
    assert_eq!(shown["cwd"], cwd.to_str().unwrap());
    assert_eq!(shown["project"], "two samples");
    assert_eq!(shown["modified"], "2020-12-03T13:02:01Z");
    for k in [
        "prompts",
        "first_prompt",
        "last_prompt",
        "last_reply",
        "tokens",
        "recap",
        "running",
    ] {
        assert_eq!(shown.get(k), Some(&Value::Null), "{k}");
    }
    assert_eq!(f.ids(&["find", "swatches", "--json"]), [A]);
    assert!(f.json(&["show", "agy:dddd", "--json"])["cwd"].is_null());
    assert!(stderr(&f.run(&["show", A])).contains("use a qualified ref"));
    let check = f.json(&["resume", "--check", "agy:aaaa", "--json"]);
    assert_eq!(check["verdict"], "resume");
    assert_eq!(
        check["command"],
        format!("cd -- '{}' && agy --conversation '{A}'", cwd.display())
    );
    assert_eq!(
        sessio::resume::resume_argv(sessio::discover::Source::Agy, D),
        ["agy", "--conversation", D]
    );
    assert!(stderr(&f.run(&["tail", "agy:dddd", "--json"])).contains("summaries only"));
    assert_eq!(
        f.ids(&["find", "--source", "agy", "--text", "SWATCHES", "--json"]),
        [A]
    );
    assert!(f
        .ids(&[
            "find",
            "--source",
            "agy",
            "--text",
            "not readable",
            "--json"
        ])
        .is_empty());
    assert!(shown.get("helper").is_none());
    let helper = f.json(&["show", "agy:dddd", "--json"]);
    assert_eq!(helper["helper"], true);
    assert!(helper.get("via").is_none(), "no launcher recorded");
    assert!(f
        .ids(&["find", "Untitled agy conversation", "--json"])
        .is_empty());
    assert_eq!(
        f.ids(&["find", "Untitled agy conversation", "--helpers", "--json"]),
        [D]
    );
    assert!(stderr(&f.run(&["reply", "agy:aaaa", "sample"])).contains("Claude-only"));
    assert!(stderr(&f.run(&["kill", "agy:aaaa"])).contains("Claude-only"));
    fs::create_dir_all(f.root.join("claude/.sessio/hosts/sample/projects")).unwrap();
    assert!(f
        .ids(&["ls", "--host", "sample", "--source", "agy", "--json"])
        .is_empty());
    f.ok(&["pin", "agy:aaaa"]);
    assert_eq!(f.ids(&["ls", "--pinned", "--json"]), [A]);
    f.ok(&["archive", "agy:aaaa"]);
    assert_eq!(f.ids(&["ls", "--source", "agy", "--json"]), [D]);
    assert_eq!(
        catalog_files(),
        live_files,
        "reading the live WAL must not touch any vendor file"
    );

    drop(db); // A checkpointed WAL-mode db, now without either sidecar.
    let closed_files = catalog_files();
    assert_eq!(closed_files.len(), 1);
    assert_eq!(
        f.ids(&["ls", "--source", "agy", "--archived", "--json"]),
        [A]
    );
    assert_eq!(
        catalog_files(),
        closed_files,
        "no WAL or SHM created by a reader"
    );
}

#[test]
fn absent_or_unreadable_agy_catalog_does_not_hide_other_sources() {
    let f = Fixture::new("agy-missing");
    let root = f.home().join(".gemini/antigravity-cli");
    assert!(f.ids(&["ls", "--source", "agy", "--json"]).is_empty());
    assert!(!root.exists());
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("conversation_summaries.db"), b"not a database").unwrap();
    assert_eq!(f.ids(&["ls", "--json"]), [A, B, C]);
}

/// Recent print-like runs: the catalog does not record argv, only the missing native title.
fn agy_helpers(f: &Fixture, count: usize) {
    let root = f.home().join(".gemini/antigravity-cli");
    fs::create_dir_all(&root).unwrap();
    let db = rusqlite::Connection::open(root.join("conversation_summaries.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries(conversation_id TEXT PRIMARY KEY,
        title TEXT, preview TEXT, workspace_uris TEXT, last_modified_time datetime)",
    )
    .unwrap();
    db.execute(
        "WITH RECURSIVE series(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM series WHERE i+1<?1)
        INSERT INTO conversation_summaries SELECT printf('bbbb0000-0000-4000-8000-%012d',i),
        CASE i%3 WHEN 0 THEN NULL WHEN 1 THEN '' ELSE '   ' END,
        CASE i WHEN 0 THEN 'Buried helper preview' ELSE 'Recent helper preview' END, NULL,
        datetime('now', printf('-%d seconds', ?1-i)) FROM series",
        [count as i64],
    )
    .unwrap();
}

#[test]
fn helpers_have_a_shared_cap_without_evicting_any_ordinary_rows() {
    use sessio::discover::CAP;
    let f = Fixture::new("helper-budgets");
    with_copilot(&f);
    let alpha = f.work("alpha");
    for n in 0..CAP {
        f.transcript(
            &format!("ordinary-{n}"),
            &alpha,
            86_400 + n as u64,
            &[user("ordinary sample", &alpha, "2020-01-01T00:00:00Z")],
        );
    }
    let before = f.ids(&["ls", "--json", "-n", "0"]);
    assert_eq!(before.len(), CAP);
    assert!(
        before.contains(&D.to_owned()),
        "Copilot is in the ordinary list"
    );

    agy_helpers(&f, CAP + 1);
    rollout(
        &f,
        "01",
        A,
        &[json!({"type":"session_meta","payload":{"originator":"codex_exec"}})],
    );
    assert_eq!(f.ids(&["ls", "--json", "-n", "0"]), before);
    let all = f.json(&["ls", "--helpers", "-n", "0", "--json"]);
    let helpers: Vec<_> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["helper"] == true)
        .collect();
    assert_eq!(all.as_array().unwrap().len(), CAP * 2);
    assert_eq!(helpers.len(), CAP);
    assert_eq!(helpers.iter().filter(|r| r["source"] == "codex").count(), 1);
    assert_eq!(
        f.ids(&["ls", "--source", "agy", "-n", "0", "--json"]).len(),
        CAP - 1
    );
    let buried = "bbbb0000-0000-4000-8000-000000000000";
    assert!(!helpers.iter().any(|r| r["id"] == buried));
    assert_eq!(
        f.ids(&["find", &format!("agy:{buried}"), "--json"]),
        [buried]
    );
    assert_eq!(
        f.ids(&[
            "find",
            "--source",
            "agy",
            "--text",
            "buried helper",
            "--json"
        ]),
        [buried]
    );
    if sessio::search::rg_path().is_some() {
        assert_eq!(
            f.ids(&["find", "--text", "buried helper", "--json"]),
            [buried]
        );
    }
}

fn job(f: &Fixture, name: &str, record: Value) {
    let dir = f.root.join("claude/jobs").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("state.json"), record.to_string()).unwrap();
}

#[test]
fn fresh_background_jobs_join_only_claude_transcripts_and_explain_waits() {
    let f = Fixture::new("jobs");
    let now = chrono::Utc::now().to_rfc3339();
    with_copilot(&f);
    job(
        &f,
        "a",
        json!({"sessionId":A,"resumeSessionId":B,"updatedAt":now,"state":"blocked","needs":"Which\nsample?\u{0007}"}),
    );
    job(
        &f,
        "b",
        json!({"sessionId":"unlisted","resumeSessionId":B,"updatedAt":now,"state":"blocked"}),
    );
    job(
        &f,
        "c",
        json!({"sessionId":C,"updatedAt":now,"state":"running"}),
    );
    job(
        &f,
        "unmatched",
        json!({"sessionId":D,"updatedAt":now,"state":"blocked"}),
    );
    let waiting = f.json(&["ls", "--waiting", "--json"]);
    assert_eq!(waiting.as_array().unwrap().len(), 2);
    assert_eq!(waiting[0]["id"], A);
    assert_eq!(
        waiting[0]["background"],
        json!({"state":"blocked","waiting_for":"Which sample?"})
    );
    assert_eq!(
        waiting[0]["running"],
        Value::Null,
        "a job cannot manufacture a pid"
    );
    assert_eq!(waiting[1]["id"], B);
    assert_eq!(
        waiting[1]["background"]["waiting_for"],
        "reason not reported"
    );
    assert_eq!(f.ids(&["ls", "--running", "--json"]), [A, B, C]);
    assert_eq!(
        f.ids(&["ls", "--json"]),
        [A, D, B, C],
        "no metadata-only rows"
    );
    assert!(f.json(&["show", D, "--json"]).get("background").is_none());
    assert!(f
        .ok(&["show", A])
        .contains("◆ waiting on you (background) · Which sample?"));
    let off = f
        .cmd(&["ls", "--waiting", "--json"])
        .env("SESSIO_AGENTS", "0")
        .output()
        .unwrap();
    assert!(off.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&off.stdout).unwrap(),
        json!([])
    );
}

#[test]
fn job_age_and_newer_transcript_writes_override_a_blocked_record() {
    let f = Fixture::new("jobs-expired");
    age(&f, C, 10 * 86_400);
    let now = chrono::Utc::now();
    for (id, when) in [
        (A, now - chrono::Duration::minutes(10)),
        (C, now - chrono::Duration::days(8)),
    ] {
        job(
            &f,
            id,
            json!({"sessionId":id,"updatedAt":when.to_rfc3339(),"state":"blocked"}),
        );
    }
    job(
        &f,
        B,
        json!({"sessionId":B,"updatedAt":"unreadable","state":"running"}),
    );
    assert!(f.ids(&["ls", "--running", "--json"]).is_empty());
    for id in [A, B, C] {
        assert!(f.json(&["show", id, "--json"]).get("background").is_none());
        assert!(f.ok(&["resume", id, "--print"]).contains("--resume"));
    }
}

#[test]
fn other_background_states_have_no_live_mark_and_cannot_be_resumed_or_signalled() {
    let f = Fixture::new("jobs-managed");
    let now = chrono::Utc::now().to_rfc3339();
    age(&f, A, 3 * 86_400);
    let mut decoy = Decoy::start(&f, A, "idle");
    for (id, state) in [(A, "failed"), (B, "done"), (C, "paused")] {
        job(
            &f,
            id,
            json!({"sessionId":id,"updatedAt":now,"state":state}),
        );
        assert!(f
            .ok(&["show", id])
            .contains(&format!("{state} (background)")));
        assert_eq!(f.ok(&["resume", "--print", id]).trim(), "claude agents");
        assert_eq!(
            f.ok(&["resume", "--check", id]),
            "background job — open it with: claude agents\n"
        );
    }
    assert!(f.ids(&["ls", "--running", "--json"]).is_empty());
    assert_eq!(
        f.json(&["resume", "--check", "--json", A]),
        json!({"ref":format!("claude:{A}"), "verdict":"background", "command":"claude agents", "cwd":f.work("alpha")})
    );
    for (args, reason) in [
        (vec!["resume", "--force", A], "open it with: claude agents"),
        (
            vec!["reply", "--json", A, "sample"],
            "open it with: claude agents",
        ),
        (vec!["kill", "--json", A], "managed by claude agents"),
    ] {
        let out = f
            .cmd(&args)
            .env("PATH", f.fake_claude("exit 99"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(
            out.stdout.is_empty() && stderr(&out).contains(reason),
            "{}",
            stderr(&out)
        );
    }
    assert!(decoy.running());
}

/// Adds D: a Copilot session in `alpha`, between A and B in age.
fn with_copilot(f: &Fixture) {
    let alpha = f.work("alpha");
    f.copilot(
        D,
        &format!("id: {D}\ncwd: {}\nbranch: feat\nname: Copilot fixes the lexer\nuser_named: false\n", alpha.display()),
        600,
        &[
            cp_event("session.start", json!({"context": {"cwd": alpha}}), "2026-09-01T11:00:00.000Z"),
            cp_event("user.message", json!({"content": "fix the lexer"}), "2026-09-01T11:00:01.000Z"),
            cp_event("assistant.message", json!({"content": "Lexer fixed; copilot-only-needle."}), "2026-09-01T11:00:02.000Z"),
            cp_event("session.task_complete", json!({"summary": "Fixed the lexer."}), "2026-09-01T11:00:03.000Z"),
        ],
    );
}

fn rollout(f: &Fixture, day: &str, id: &str, events: &[Value]) -> PathBuf {
    let dir = f.root.join("codex/sessions/2026/01").join(day);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("rollout-2026-01-{day}T08-00-00-{id}.jsonl"));
    fs::write(
        &file,
        events.iter().map(|e| format!("{e}\n")).collect::<String>(),
    )
    .unwrap();
    file
}

fn codex_message(role: &str, block: &str, text: &str) -> Value {
    json!({"type":"response_item","timestamp":"2026-01-03T08:01:00Z",
        "payload":{"type":"message","role":role,"content":[{"type":block,"text":text}]}})
}

#[test]
fn models_come_from_native_main_session_records_only() {
    let f = Fixture::new("models");
    let cwd = f.work("alpha");
    f.transcript(
        A,
        &cwd,
        1,
        &[
            user("which model?", &cwd, "2026-01-01T10:00:00Z"),
            json!({"type":"assistant","message":{"model":"sample-claude","content":[]}}),
            json!({"type":"assistant","message":{"model":"<synthetic>"}}),
            json!({"type":"assistant","isSidechain":true,"message":{"model":"child"}}),
        ],
    );
    f.copilot(
        D,
        "branch: main\n",
        1,
        &[
            cp_event("session.start", json!({"selectedModel":"initial"}), ""),
            cp_event("user.message", json!({"content":"sample"}), ""),
            cp_event(
                "assistant.message",
                json!({"content":"done","model":"old"}),
                "",
            ),
            cp_event(
                "session.model_change",
                json!({"newModel":"sample-copilot"}),
                "",
            ),
            cp_event(
                "assistant.message",
                json!({"parentToolCallId":"tool","model":"child"}),
                "",
            ),
        ],
    );
    rollout(
        &f,
        "01",
        A,
        &[
            codex_message("user", "input_text", "sample"),
            json!({"type":"turn_context","payload":{"model":"sample-codex"}}),
            json!({"type":"session_meta","payload":{"model_provider":"not-a-model"}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","output":"x".repeat(75_000)}}),
        ],
    );
    let list = f.json(&["ls", "--json"]);
    for (source, id, model) in [
        ("claude", A, "sample-claude"),
        ("copilot", D, "sample-copilot"),
        ("codex", A, "sample-codex"),
    ] {
        let r = format!("{source}:{id}");
        let row = list
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["ref"] == r)
            .unwrap();
        assert_eq!(row["model"], model);
        assert_eq!(f.json(&["show", &r, "--json"])["model"], model);
        assert!(f.ok(&["find", &r]).contains(model));
    }
    assert!(f.json(&["show", B, "--json"])["model"].is_null());
}

#[test]
fn doctor_distinguishes_stores_from_executables_without_starting_them() {
    let f = Fixture::new("doctor");
    let path = f.fake_claude("touch doctor-ran-claude");
    fs::create_dir_all(f.root.join("codex/sessions")).unwrap();
    let db = f
        .home()
        .join(".gemini/antigravity-cli/conversation_summaries.db");
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    fs::write(&db, "not a database").unwrap();
    let run = f
        .cmd(&["doctor", "--json"])
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(run.status.success());
    let v: Value = serde_json::from_slice(&run.stdout).unwrap();
    let source = |name| {
        v["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["source"] == name)
            .unwrap()
    };
    assert_eq!(source("claude")["cli_on_path"], true);
    assert_eq!(source("claude")["records"], 3);
    assert_eq!(source("codex")["status"], "empty");
    assert_eq!(source("copilot")["status"], "missing");
    assert_eq!(source("agy")["status"], "unreadable");
    assert!(!f.root.join("doctor-ran-claude").exists());
    assert!(!f.root.join("claude/.sessio").exists());
    let human = f.ok(&["doctor"]);
    assert!(human.contains("codex: empty") && !human.contains("please refactor"));
    assert_eq!(f.run(&["doctor", "fix"]).status.code(), Some(2));
}

#[test]
fn cold_empty_home_explains_where_to_look_without_changing_json() {
    let f = Fixture::new("cold-empty");
    let run = |args: &[&str]| {
        f.cmd(args)
            .env("CLAUDE_CONFIG_DIR", f.root.join("elsewhere"))
            .output()
            .unwrap()
    };
    let s = String::from_utf8(run(&[]).stdout).unwrap();
    assert!(
        s.contains("elsewhere/projects") && s.contains("sessions doctor"),
        "{s}"
    );
    assert!(stderr(&run(&["ls"])).contains("sessions doctor"));
    assert_eq!(run(&["ls", "--json"]).stdout, b"[]\n");
}

#[test]
fn new_reply_uses_the_displayed_record_not_file_age_or_cli_reads() {
    use std::io::Write;
    let f = Fixture::new("new-reply");
    // Same native id across all sources. All three have been previewed, only Claude
    // had a reply at the time. No timestamp (or even distinct reply text) is needed.
    let claude = PathBuf::from(
        f.json(&["show", A, "--json"])["transcript"]
            .as_str()
            .unwrap(),
    );
    f.copilot(
        A,
        "",
        0,
        &[cp_event("user.message", json!({"content":"sample"}), "")],
    );
    let cp = f
        .root
        .join("copilot/session-state")
        .join(A)
        .join("events.jsonl");
    let cx = rollout(
        &f,
        "03",
        A,
        &[codex_message("user", "input_text", "sample")],
    );
    let sources = [
        (sessio::discover::Source::Claude, &claude),
        (sessio::discover::Source::Copilot, &cp),
        (sessio::discover::Source::Codex, &cx),
    ];
    let state = f.root.join("claude/.sessio/seen.json");
    assert!(!state.exists(), "show does not establish a baseline");
    let mut seen = sessio::store::Seen::new();
    for (source, path) in sources {
        let cursor = sessio::model::read_detail(source, path)
            .read_through
            .unwrap();
        seen.entry(source.qualified(A))
            .or_default()
            .insert(path.clone(), cursor);
    }
    let snapshot = serde_json::to_string(&seen).unwrap();
    fs::create_dir_all(state.parent().unwrap()).unwrap();
    fs::write(&state, &snapshot).unwrap();
    let append = |path: &Path, event: Value| {
        writeln!(
            fs::OpenOptions::new().append(true).open(path).unwrap(),
            "{event}"
        )
        .unwrap();
    };
    append(
        &claude,
        json!({"type":"custom-title","customTitle":"renamed"}),
    );
    append(
        &cp,
        json!({"type":"assistant.message","agentId":"child","data":{"content":"helper"}}),
    );
    append(
        &cx,
        json!({"type":"response_item","payload":{"type":"function_call","name":"read"}}),
    );
    let new_refs = || {
        f.json(&["ls", "--json"])
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["new_reply"] == true)
            .map(|r| r["ref"].as_str().unwrap().to_owned())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert!(new_refs().is_empty());
    append(
        &claude,
        assistant("Done. The needle-in-body word is only here.", ""),
    );
    append(
        &claude,
        json!({"type":"user","message":{"content":[{"type":"tool_result","content":"x".repeat(90_000)}]}}),
    );
    assert_eq!(new_refs(), [format!("claude:{A}")].into());
    append(
        &cp,
        cp_event("assistant.message", json!({"content":"reply"}), ""),
    );
    append(&cx, codex_message("assistant", "output_text", "reply"));
    assert_eq!(new_refs(), sources.map(|(s, _)| s.qualified(A)).into());
    assert_eq!(
        f.json(&["show", &format!("copilot:{A}"), "--json"])["new_reply"],
        true
    );
    assert_eq!(
        fs::read_to_string(&state).unwrap(),
        snapshot,
        "no CLI read clears the mark"
    );

    let host = f.root.join("claude/.sessio/hosts/sample/projects/folder");
    fs::create_dir_all(&host).unwrap();
    fs::copy(&claude, host.join(format!("{A}.jsonl"))).unwrap();
    assert_eq!(
        f.json(&["show", A, "--host", "sample", "--json"])["new_reply"],
        false
    );
}

#[test]
fn tail_limits_visible_entries_in_file_order_and_labels_unknown_times() {
    let f = Fixture::new("tail-claude");
    let dir = f.work("alpha");
    let at = "2026-09-01T10:00:00Z";
    let mut records: Vec<_> = (0..21)
        .map(|i| user(&format!("question {i}"), &dir, at))
        .collect();
    records.extend([
        json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","name":"Re\u{001b}ad","input":{"path":"not for the tail"}},
            {"type":"text","text":"line one\nline two\u{0007}"}
        ]}}),
        json!({"type":"user","message":{"content":[{"type":"tool_result","content":"not a prompt"}]}}),
        json!({"type":"user","promptSource":"typed","isMeta":true,"message":{"content":"not a human"}}),
    ]);
    f.transcript(D, &dir, 0, &records);
    let latest = f.json(&["tail", "dddd", "-n", "3", "--json"]);
    assert_eq!(latest["ref"], format!("claude:{D}"));
    assert_eq!(latest["source"], "claude");
    assert!(latest.get("host").is_none());
    assert!(latest["transcript"]
        .as_str()
        .unwrap()
        .ends_with(&format!("/{D}.jsonl")));
    assert!(chrono::DateTime::parse_from_rfc3339(latest["observed_at"].as_str().unwrap()).is_ok());
    assert_eq!(latest["truncated"], false);
    assert_eq!(
        latest["entries"],
        json!([
            {"kind":"you","at":at,"text":"question 20"},
            {"kind":"tool","at":null,"text":"Read"},
            {"kind":"assistant","at":null,"text":"line one\nline two"},
        ])
    );
    let default = f.json(&["tail", D, "--json"]);
    assert_eq!(default["entries"].as_array().unwrap().len(), 20);
    let all = f.json(&["tail", D, "--json", "--limit=0"]);
    assert_eq!(all["truncated"], false);
    assert_eq!(all["entries"].as_array().unwrap().len(), 23);
    let text = f.ok(&["tail", D, "-n", "1"]);
    assert!(
        !text.contains("earlier transcript omitted")
            && text.contains("time unknown  claude: line one\n  line two")
    );
    assert!(!text.contains("question") && !text.contains('\x07'));
}

#[test]
fn tail_warns_only_if_the_byte_cap_leaves_the_request_short() {
    let f = Fixture::new("tail-window");
    let dir = f.work("alpha");
    f.transcript(D, &dir, 0, &[]);
    let empty = f.json(&["tail", D, "--json"]);
    assert_eq!(empty["entries"], json!([]));
    assert_eq!(empty["truncated"], false);

    let path = Path::new(empty["transcript"].as_str().unwrap());
    use std::io::{Read, Write};
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    writeln!(file, "{}", assistant("before the cut", "not a time")).unwrap();
    file.write_all(br#"{"type":"user","message":{"content":[{"type":"tool_result","content":""#)
        .unwrap();
    std::io::copy(&mut std::io::repeat(b'x').take(16 * 1024 * 1024), &mut file).unwrap();
    file.write_all(b"\"}]}}\n").unwrap();
    writeln!(file, "{}", assistant("after the cut", "not a time")).unwrap();
    file.write_all(b"{\"type\":\"assistant\"").unwrap();
    let result = f.json(&["tail", D, "-n", "0", "--json"]);
    assert_eq!(result["truncated"], true);
    assert_eq!(
        result["entries"],
        json!([{"kind":"assistant","at":null,"text":"after the cut"}])
    );
    assert!(f
        .ok(&["tail", D, "-n", "2"])
        .contains("earlier transcript omitted"));
    assert!(!f
        .ok(&["tail", D, "-n", "1"])
        .contains("earlier transcript omitted"));
    for args in [
        &["tail"][..],
        &["tail", A, B],
        &["tail", D, "-n", "-1"],
        &["tail", D, "--follow"],
    ] {
        assert_eq!(f.run(args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn tail_grows_twice_past_tool_outputs_without_splitting_a_tool_run() {
    let f = Fixture::new("tail-grow");
    let dir = f.work("alpha");
    let at = "2026-01-03T08:01:00Z";
    let call = json!({"type":"assistant","timestamp":at,"message":{"content":[{"type":"tool_use","name":"Read"}]}});
    let output = json!({"type":"user","message":{"content":[{"type":"tool_result","content":"x".repeat(320 * 1024)}]}});
    f.transcript(
        D,
        &dir,
        0,
        &[
            user("compare", &dir, at),
            call.clone(),
            output.clone(),
            call,
            output,
            assistant("done", at),
        ],
    );
    let expected = json!([
        {"kind":"you","text":"compare","at":at},
        {"kind":"tool","text":"Read ×2","at":at},
        {"kind":"assistant","text":"done","at":at},
    ]);
    for (n, entries) in [
        ("3", expected.clone()),
        ("0", expected.clone()),
        ("2", json!([expected[1], expected[2]])),
    ] {
        let result = f.json(&["tail", D, "-n", n, "--json"]);
        assert_eq!(result["entries"], entries, "-n {n}");
        assert_eq!(result["truncated"], false);
    }
    let result = f.json(&["tail", D, "--json"]);
    assert_eq!(result["entries"], expected);
    assert_eq!(result["truncated"], false, "all available entries fit");
    let follow = sessio::parse::follow_tail(
        Path::new(result["transcript"].as_str().unwrap()),
        sessio::parse::FOLLOW_WINDOW,
        20,
    );
    assert_eq!(follow.len(), 1);
    assert_eq!(follow[0].text, "done");
}

#[test]
fn tail_reads_primary_copilot_and_codex_events_not_echoes_or_tool_payloads() {
    let f = Fixture::new("tail-sources");
    let at = "2026-01-03T08:01:00Z";
    f.copilot(
        D,
        "",
        0,
        &[
            cp_event(
                "user.message",
                json!({"content":"compare","transformedContent":"injected"}),
                at,
            ),
            cp_event(
                "user.message",
                json!({"content":"machine task","source":"agent"}),
                at,
            ),
            cp_event(
                "assistant.message",
                json!({"content":"child answer","parentToolCallId":"c"}),
                at,
            ),
            cp_event(
                "assistant.message",
                json!({"content":"","toolRequests":[{"name":"Read"}]}),
                at,
            ),
            cp_event(
                "tool.execution_start",
                json!({"toolName":"Read","arguments":{"file":"secret input"}}),
                at,
            ),
            cp_event(
                "tool.execution_start",
                json!({"toolName":"child tool","parentToolCallId":"c"}),
                at,
            ),
            cp_event(
                "tool.execution_complete",
                json!({"result":"secret output"}),
                at,
            ),
            cp_event("assistant.message", json!({"content":"done"}), at),
        ],
    );
    rollout(
        &f,
        "03",
        D,
        &[
            codex_message("user", "input_text", "<environment_context>injected"),
            codex_message("user", "input_text", "compare"),
            json!({"type":"event_msg","payload":{"type":"user_message","message":"compare"}}),
            json!({"type":"response_item","timestamp":at,"payload":{"type":"function_call","name":"Read","arguments":"secret input"}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","output":"secret output"}}),
            json!({"type":"response_item","payload":{"type":"reasoning","text":"not a reply"}}),
            codex_message("assistant", "output_text", "done"),
        ],
    );
    assert_eq!(f.run(&["tail", D, "--json"]).status.code(), Some(1));
    for source in ["copilot", "codex"] {
        let result = f.json(&["tail", &format!("{source}:dddd"), "--json"]);
        assert_eq!(result["ref"], format!("{source}:{D}"));
        assert_eq!(result["source"], source);
        assert_eq!(result["truncated"], false);
        assert_eq!(
            result["entries"],
            json!([
                {"kind":"you","text":"compare","at":at},
                {"kind":"tool","text":"Read","at":at},
                {"kind":"assistant","text":"done","at":at},
            ])
        );
    }
}

#[test]
fn tail_counts_five_consecutive_tool_calls_as_one_entry_for_every_source() {
    let f = Fixture::new("tail-tool-runs");
    let dir = f.work("alpha");
    let at = "2026-01-03T08:00:00Z";
    let earliest = "2026-01-03T09:00:01+01:00";
    let mut claude = vec![user("check", &dir, at)];
    let mut copilot = vec![cp_event("user.message", json!({"content":"check"}), at)];
    let mut codex = vec![codex_message("user", "input_text", "check")];
    for (name, time) in [
        ("bash", "2026-01-03T08:00:02Z"),
        ("bash", earliest),
        ("bash", "2026-01-03T08:00:03Z"),
        ("rg", "2026-01-03T08:00:04Z"),
        ("read_bash", "2026-01-03T08:00:05Z"),
    ] {
        claude.push(json!({"type":"assistant","timestamp":time,
            "message":{"content":[{"type":"tool_use","name":name}]}}));
        copilot.push(cp_event(
            "tool.execution_start",
            json!({"toolName":name}),
            time,
        ));
        codex.push(json!({"type":"response_item","timestamp":time,
            "payload":{"type":"function_call","name":name}}));
    }
    let end = "2026-01-03T08:01:00Z";
    claude.push(assistant("done", end));
    copilot.push(cp_event(
        "assistant.message",
        json!({"content":"done"}),
        end,
    ));
    codex.push(codex_message("assistant", "output_text", "done"));
    f.transcript(D, &dir, 0, &claude);
    f.copilot(D, "", 0, &copilot);
    rollout(&f, "03", D, &codex);
    for source in ["claude", "copilot", "codex"] {
        let tail = f.json(&["tail", &format!("{source}:{D}"), "-n", "3", "--json"]);
        assert_eq!(tail["truncated"], false, "{source}");
        let entries = tail["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0]["text"], "check");
        assert_eq!(
            entries[1],
            json!({"kind":"tool","text":"bash ×3 · rg · read_bash","at":earliest})
        );
        assert_eq!(entries[2]["text"], "done");
    }

    // A new run can end at EOF, and a single Claude record can hold several calls.
    claude.push(json!({"type":"assistant","message":{"content":[
        {"type":"tool_use","name":"rg"},{"type":"tool_use","name":"bash"},
        {"type":"tool_use","name":"bash"},{"type":"tool_use","name":"rg"}
    ]}}));
    f.transcript(D, &dir, 0, &claude);
    let tail = f.json(&["tail", "claude:dddd", "-n", "1", "--json"]);
    assert_eq!(tail["truncated"], false);
    assert_eq!(
        tail["entries"],
        json!([{"kind":"tool","text":"rg · bash ×2 · rg","at":null}])
    );
}

#[test]
fn codex_rollouts_list_once_and_show_visible_messages_and_latest_usage() {
    let f = Fixture::new("codex-read");
    let old = rollout(
        &f,
        "01",
        D,
        &[codex_message("user", "input_text", "Old copy")],
    );
    fs::File::options()
        .write(true)
        .open(old)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let usage = |input| {
        json!({"type":"event_msg","payload":{"type":"token_count","info":{
        "total_token_usage":{"input_tokens":input,"cached_input_tokens":4,"output_tokens":7},
        "last_token_usage":{"input_tokens":1,"output_tokens":2}}}})
    };
    let path = rollout(
        &f,
        "03",
        D,
        &[
            json!({"type":"session_meta","payload":{"id":D,"cwd":f.work("alpha"),"originator":"Claude Code",
              "git":{"branch":"sample-branch"},"unknown_field":"metadata-only-needle"}}),
            codex_message("developer", "input_text", "metadata-only-needle"),
            codex_message(
                "user",
                "input_text",
                "<environment_context>metadata-only-needle</environment_context>",
            ),
            codex_message("user", "input_text", "Compare samples"),
            json!({"type":"event_msg","payload":{"type":"user_message","message":"Compare samples"}}),
            usage(10),
            json!({"type":"future","padding":".".repeat(70_000)}),
            codex_message("user", "input_text", "Check the index"),
            json!({"type":"new_event","payload":{"text":"metadata-only-needle"}}),
            json!({"type":"response_item","payload":{"type":"custom_tool_call","input":"tool-only-needle"}}),
            codex_message("assistant", "output_text", "Found the rollout-only-needle"),
            usage(30),
            json!({"type":"event_msg","payload":{"type":"token_count","info":null}}),
        ],
    );
    fs::write(f.root.join("codex/session_index.jsonl"), format!(
        "{{\"id\":\"{D}\",\"thread_name\":\"Old name\"}}\ninvalid\n{{\"id\":\"{D}\",\"thread_name\":\"Sample review\"}}\n"
    )).unwrap();
    assert!(!f.ids(&["ls", "--json"]).contains(&D.to_string()));
    let rows = f.json(&["ls", "--helpers", "--json"]);
    let hits: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["source"] == "codex")
        .collect();
    assert_eq!(hits.len(), 1);
    let row = hits[0];
    assert_eq!(row["ref"], format!("codex:{D}"));
    assert_eq!(row["via"], "claude");
    assert_eq!(row["helper"], true);
    assert_eq!(row["title"], "Sample review");
    assert_eq!(row["first_prompt"], "Compare samples");
    assert_eq!(row["project"], "alpha");
    assert_eq!(row["branch"], "sample-branch");
    assert_eq!(row["transcript"], path.to_str().unwrap());
    let shown = f.json(&["show", "codex:dddd", "--json"]);
    assert_eq!(shown["prompts"], 2);
    assert_eq!(shown["last_prompt"], "Check the index");
    assert_eq!(shown["last_reply"], "Found the rollout-only-needle");
    assert_eq!(
        shown["tokens"],
        json!({"input":26,"output":7,"cache_read":4,"cache_write":0})
    );
    let tail = sessio::codex::tail(&path).rollout.unwrap();
    assert_eq!(tail.count, 1, "the early prompt is outside the tail window");
    assert_eq!(tail.last.as_deref(), shown["last_prompt"].as_str());
    assert_eq!(tail.reply.as_deref(), shown["last_reply"].as_str());
    assert_eq!(json!(tail.tokens), shown["tokens"]);
    assert!(f.ids(&["find", "Sample review", "--json"]).is_empty());
    assert_eq!(
        f.ids(&["find", "Sample review", "--helpers", "--json"]),
        [D]
    );
    if sessio::search::rg_path().is_some() {
        for needle in ["rollout-only-needle", "tool-only-needle"] {
            assert_eq!(f.ids(&["find", "--text", needle, "--json"]), [D]);
        }
        assert!(f
            .ok(&["find", "--text", "rollout-only-needle"])
            .contains("[helper] Sample review"));
        assert!(f
            .ids(&["find", "--text", "metadata-only-needle", "--json"])
            .is_empty());
        fs::create_dir_all(f.root.join("claude/.sessio/hosts/sample-peer/projects")).unwrap();
        assert!(f
            .ids(&[
                "find",
                "--text",
                "rollout-only-needle",
                "--host",
                "sample-peer",
                "--json"
            ])
            .is_empty());
    }
}

#[test]
fn only_known_codex_helper_originators_leave_default_browsing() {
    let f = Fixture::new("codex-originators");
    let mut expected = Vec::new();
    for (n, (originator, via)) in [
        (Some("Claude Code"), Some("claude")),
        (Some("codex_exec"), Some("exec")),
        (Some("codex-tui"), None),
        (Some("future_runner"), None),
        (None, None),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("eeee0000-0000-4000-8000-{n:012}");
        let mut meta = json!({"type":"session_meta","payload":{"id":id}});
        if let Some(originator) = originator {
            meta["payload"]["originator"] = json!(originator);
        }
        rollout(
            &f,
            "01",
            &id,
            &[meta, codex_message("user", "input_text", "Compare samples")],
        );
        expected.push((id, via));
    }

    let default = f.ids(&["ls", "--json"]);
    let all = f.json(&["ls", "--source", "codex", "--json"]);
    let rows = all.as_array().unwrap();
    assert_eq!(rows.len(), expected.len());
    for (id, via) in expected {
        let row = rows.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(default.contains(&id), via.is_none(), "{id}");
        assert_eq!(row.get("via"), via.map(Value::from).as_ref(), "{id}");
        assert_eq!(row.get("helper"), via.map(|_| json!(true)).as_ref(), "{id}");
    }
}

#[test]
fn helper_opt_ins_compose_with_source_project_and_archive_without_changing_direct_access() {
    let f = Fixture::new("helper-scope");
    let cwd = f.work("companion-only");
    fs::create_dir(&cwd).unwrap();
    rollout(
        &f,
        "01",
        D,
        &[
            json!({"type":"session_meta","payload":{"id":D,"originator":"codex_exec","cwd":cwd}}),
            codex_message("user", "input_text", "Compare samples"),
        ],
    );
    let reference = format!("codex:{D}");
    for opts in [
        vec!["ls", "--source", "codex"],
        vec!["find", "samples", "--source=codex"],
        vec!["find", &reference],
        vec!["find", D],
    ] {
        let mut args = opts;
        args.push("--json");
        assert_eq!(f.ids(&args), [D], "{args:?}");
    }
    let all = f.ids(&["ls", "--helpers", "--json"]);
    assert!(all.contains(&D.to_string()) && all.contains(&A.to_string()));
    assert!(f.ids(&["find", "codex:dddd", "--json"]).is_empty());
    assert!(f
        .ids(&["find", D, "--source", "claude", "--json"])
        .is_empty());
    let here = f
        .cmd(&["ls", "--helpers", "--here", "--json"])
        .current_dir(&cwd)
        .output()
        .unwrap();
    assert!(here.status.success(), "{}", stderr(&here));
    assert_eq!(
        serde_json::from_slice::<Value>(&here.stdout).unwrap()[0]["ref"],
        reference
    );
    f.ok(&["archive", &reference]);
    assert!(f
        .ids(&["find", &reference, "--helpers", "--json"])
        .is_empty());
    assert_eq!(f.ids(&["ls", "--helpers", "--archived", "--json"]), [D]);
    assert_eq!(f.json(&["show", &reference, "--json"])["helper"], true);
    assert_eq!(
        f.json(&["tail", &reference, "--json"])["entries"][0]["text"],
        "Compare samples"
    );
    assert!(f
        .ok(&["resume", &reference, "--print"])
        .contains(&format!("codex resume '{D}'")));
}

#[test]
fn unrecognized_codex_rollout_stays_in_the_list_without_inventing_a_prompt() {
    let f = Fixture::new("codex-unknown");
    rollout(
        &f,
        "02",
        D,
        &[
            json!({"type":"future","payload":{"id":D}}),
            json!({"type":"response_item"}),
        ],
    );
    let row = f.json(&["show", "--json", "codex:dddd"]);
    assert_eq!(row["title"], "(unreadable codex session)");
    assert!(row["first_prompt"].is_null() && row["cwd"].is_null() && row["tokens"].is_null());
    assert!(row.get("via").is_none());
    assert!(row.get("helper").is_none());
    fs::write(
        f.root.join("codex/session_index.jsonl"),
        format!("{{\"id\":\"{D}\",\"thread_name\":\"Sample review\"}}\n"),
    )
    .unwrap();
    assert_eq!(
        f.json(&["show", "--json", "codex:dddd"])["title"],
        "Sample review (unreadable codex session)"
    );
}

#[test]
fn codex_text_match_in_an_older_copy_loads_one_thread_beyond_the_browse_cap() {
    if sessio::search::rg_path().is_none() {
        return;
    }
    let f = Fixture::new("codex-cap");
    let ago = SystemTime::now() - Duration::from_secs(86_400);
    for (day, prompt, when) in [
        ("01", "older-only-needle", ago - Duration::from_secs(1)),
        ("02", "Newest copy", ago),
    ] {
        let file = rollout(
            &f,
            day,
            D,
            &[
                json!({"type":"session_meta","payload":{"id":D,"originator":"Claude Code"}}),
                codex_message("user", "input_text", prompt),
            ],
        );
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }
    agy_helpers(&f, sessio::discover::CAP);
    assert!(!f
        .ids(&["ls", "--helpers", "--json", "-n", "0"])
        .contains(&D.to_string()));
    for q in [D, &format!("codex:{D}")] {
        assert_eq!(f.ids(&["find", q, "--json"]), [D]);
    }
    assert_eq!(
        f.ids(&["find", "--text", "older-only-needle", "--json"]),
        [D]
    );
}

#[test]
fn codex_resume_uses_its_own_program_even_when_claude_has_the_same_id() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new("codex-target");
    let cwd = f.work("alpha");
    rollout(
        &f,
        "02",
        A,
        &[
            json!({"type":"session_meta","payload":{"id":A,"cwd":cwd}}),
            codex_message("user", "input_text", "Sample review"),
        ],
    );
    let _decoy = Decoy::start(&f, A, "busy");
    assert!(stderr(&f.run(&["show", A])).contains("qualified"));
    assert!(f.json(&["show", "codex:aaaa", "--json"])["running"].is_null());
    let fake = f.root.join("codex-bin");
    fs::create_dir(&fake).unwrap();
    fs::write(
        fake.join("codex"),
        "#!/bin/sh\npwd -P\nprintf '%s\\n' \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(fake.join("codex"), fs::Permissions::from_mode(0o755)).unwrap();
    let command = f.ok(&["resume", "--print", "codex:aaaa"]);
    assert_eq!(
        f.ok(&["resume", "--check", "codex:aaaa"]),
        format!("would resume here:\n  {command}")
    );
    assert_eq!(
        f.json(&["resume", "--check", "codex:aaaa", "--json"]),
        json!({"ref":format!("codex:{A}"), "verdict":"resume", "command":command.trim_end(), "cwd":cwd})
    );
    assert!(stderr(&f.run(&["resume", "--check", A])).contains("qualified"));
    let out = Command::new("/bin/sh")
        .args(["-c", &command])
        .env("PATH", &fake)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("{}\nresume\n{A}\n", cwd.display())
    );
    assert!(stderr(&f.run(&["reply", "codex:aaaa", "Sample"])).contains("Claude-only"));
    assert!(stderr(&f.run(&["kill", "codex:aaaa"])).contains("Claude-only"));
    f.ok(&["archive", "codex:aaaa"]);
    assert_eq!(
        f.json(&["ls", "--archived", "--json"])[0]["source"],
        "codex"
    );
    assert!(!f.json(&["show", "claude:aaaa1111", "--json"])["archived"]
        .as_bool()
        .unwrap());
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn ls_json_is_newest_first_with_the_state_of_each_session() {
    let f = Fixture::new("json");
    let v = f.json(&["ls", "--json"]);
    let rows = v.as_array().unwrap();
    let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [A, B, C]);

    assert_eq!(rows[0]["title"], "Refactor the parser");
    assert_eq!(rows[0]["project"], "alpha");
    assert_eq!(rows[0]["first_prompt"], "please refactor\nthe parser");
    assert_eq!(rows[0]["branch"], "main");
    assert_eq!(rows[0]["open"], false);
    assert_eq!(rows[0]["running"], Value::Null);
    assert_eq!(rows[0]["archived"], false);
    assert!(rows[0]["transcript"].as_str().unwrap().ends_with(&format!("{A}.jsonl")));
    assert!(rows[0]["modified"].as_str().unwrap().ends_with('Z'));

    // The one-shot load waits for git: a dashboard's first frame would still call this clean.
    assert_eq!(rows[1]["open_reason"], "uncommitted changes");
    assert_eq!(rows[2]["open_reason"], "your prompt got no reply");
}

#[test]
fn ls_prints_one_line_per_session() {
    let f = Fixture::new("plain");
    let out = f.ok(&["ls"]);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{out}");
    assert!(lines[0].contains("aaaa1111") && !lines[0].contains(A), "short ids: {}", lines[0]);
    assert!(lines[0].contains("alpha") && lines[0].contains("Refactor the parser"));
    assert!(lines[1].starts_with('▶') && lines[2].starts_with('▶'), "open sessions are marked");
    // An untitled session shows its first prompt, and a multi-line one stays on its own row.
    assert!(lines[2].ends_with("  first question"), "{}", lines[2]);
}

#[test]
fn filters_narrow_the_list() {
    let f = Fixture::new("filters");
    assert_eq!(f.ids(&["ls", "--json", "--open"]), [B, C]);
    assert_eq!(f.ids(&["ls", "--json", "-p", "beta"]), [B]);
    assert_eq!(f.ids(&["ls", "--json", "--project=alpha", "-n", "1"]), [A]);
    assert!(f.ids(&["ls", "--json", "--running"]).is_empty());

    let here = f.cmd(&["ls", "--json", "--here"]).current_dir(f.work("alpha/sub")).output().unwrap();
    assert!(here.status.success(), "{}", stderr(&here));
    let ids: Vec<String> = serde_json::from_slice::<Value>(&here.stdout).unwrap().as_array().unwrap()
        .iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, [A, C], "a subfolder lists its project");

    let empty = f.run(&["ls", "--running"]);
    assert!(empty.status.success() && empty.stdout.is_empty());
    assert!(stderr(&empty).contains("no matching sessions"));

    let nosuch = f.run(&["ls", "-p", "gamma"]);
    assert_eq!(nosuch.status.code(), Some(1));
    assert!(stderr(&nosuch).contains("no project named 'gamma'"));
}

#[test]
fn repo_scope_uses_git_identity_and_keeps_each_checkout_and_recorded_cwd() {
    let f = Fixture::new("repo");
    let main = f.work("beta");
    let linked = f.work("review tree");
    let clone = main.join("independent/beta");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&main)
            .env("HOME", f.home())
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=Sample",
                "-c",
                "user.email=sample@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
    };
    git(&["commit", "-q", "--allow-empty", "-m", "fixture"]);
    git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        linked.to_str().unwrap(),
    ]);
    git(&["clone", "-q", ".", clone.to_str().unwrap()]);
    let sub = linked.join("src");
    fs::create_dir(&sub).unwrap();
    let alias = f.work("linked by symlink");
    std::os::unix::fs::symlink(&sub, &alias).unwrap();
    rollout(
        &f,
        "01",
        D,
        &[
            json!({"type":"session_meta","payload":{"cwd":alias,"git":{"branch":"recorded-branch"}}}),
            codex_message("user", "input_text", "Read the sample"),
        ],
    );
    let gone = linked.join("removed");
    for (id, cwd) in [(R1, &clone), (R2, &gone)] {
        f.transcript(
            id,
            cwd,
            5,
            &[user("Another session", cwd, "2026-09-01T10:00:00Z")],
        );
    }

    let list = |dir: &Path, args: &[&str]| {
        let out = f
            .cmd(args)
            .current_dir(dir)
            // Inherited checkout overrides must not give an unrelated cwd a match.
            .env("GIT_DIR", main.join(".git"))
            .env("GIT_WORK_TREE", &main)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        String::from_utf8(out.stdout).unwrap()
    };
    let rows = |dir: &Path, args: &[&str]| serde_json::from_str::<Value>(&list(dir, args)).unwrap();
    for dir in [&main, &sub] {
        let rows = rows(dir, &["ls", "--repo", "--json"]);
        assert_eq!(rows.as_array().unwrap().len(), 2, "{rows}");
        assert_eq!(rows[0]["ref"], format!("codex:{D}"));
        assert_eq!(rows[1]["id"], B);
        assert_eq!(rows[0]["git_common_dir"], json!(main.join(".git")));
        assert_eq!(rows[0]["git_common_dir"], rows[1]["git_common_dir"]);
        assert_eq!(rows[0]["worktree_root"], json!(linked));
        assert_eq!(rows[1]["worktree_root"], json!(main));
        assert_eq!(rows[0]["cwd"], json!(alias));
        assert_eq!(rows[0]["branch"], "recorded-branch");
    }
    let filtered = rows(
        &linked,
        &["ls", "--repo", "--source", "claude", "-n", "1", "--json"],
    );
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    assert_eq!(filtered[0]["id"], B, "apply the limit within the scope");
    assert_eq!(rows(&clone, &["ls", "--repo", "--json"])[0]["id"], R1);
    let plain = list(&sub, &["ls", "--repo"]);
    assert!(
        plain
            .lines()
            .next()
            .unwrap()
            .contains(linked.to_str().unwrap()),
        "{plain}"
    );
    let historical = f.json(&["show", R2, "--json"]);
    assert_eq!(historical["cwd"], json!(gone));
    assert!(historical.get("worktree_root").is_none());
}

#[test]
fn repo_scope_never_guesses_or_probes_a_pulled_path() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new("repo-scope");
    let outside = f.run(&["ls", "--repo", "--json"]);
    assert_eq!(outside.status.code(), Some(1));
    assert!(outside.stdout.is_empty() && stderr(&outside).contains("local checkout"));

    let path = f.work("beta");
    let copy = f
        .root
        .join("claude/.sessio/hosts/sample-peer/projects/beta");
    fs::create_dir_all(&copy).unwrap();
    let line = user("Remote session", &path, "2026-09-01T10:00:00Z");
    fs::write(copy.join(format!("{A}.jsonl")), format!("{line}\n")).unwrap();
    let bin = f.root.join("bin");
    fs::create_dir(&bin).unwrap();
    fs::write(
        bin.join("git"),
        "#!/bin/sh\ntouch \"$GIT_CALLED\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
    let called = f.root.join("git-called");
    let run = |args: &[&str]| {
        f.cmd(args)
            .current_dir(&path)
            .env("GIT_CALLED", &called)
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .output()
            .unwrap()
    };
    let remote = run(&["ls", "--host", "sample-peer", "--json"]);
    assert!(remote.status.success(), "{}", stderr(&remote));
    let copy = &serde_json::from_slice::<Value>(&remote.stdout).unwrap()[0];
    assert_eq!(copy["cwd"], json!(path));
    assert!(copy.get("git_common_dir").is_none());
    for args in [
        &["ls", "--repo", "--host", "sample-peer"][..],
        &["ls", "--here", "--repo"],
        &["ls", "--repo", "-p", "beta"],
        &["find", "--repo", "sample"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains("--repo"));
    }
    assert!(
        !called.exists(),
        "pulled rows and invalid scopes must never run git"
    );
}

#[test]
fn find_ranks_titles_and_text_search_reads_the_bodies() {
    let f = Fixture::new("find");
    assert_eq!(f.ids(&["find", "--json", "parser"]), [A]);
    assert_eq!(f.ids(&["find", "--json", "docs"]), [B]);
    assert!(f.ids(&["find", "--json", "needle-in-body"]).is_empty(), "plain find reads titles only");

    if sessio::search::rg_path().is_some() {
        assert_eq!(f.ids(&["find", "--json", "--text", "needle-in-body"]), [A]);
    }
}

#[test]
fn find_matches_recorded_metadata_and_ranks_identity_before_prose() {
    let f = Fixture::new("metadata");
    with_copilot(&f);
    rollout(
        &f,
        "01",
        D,
        &[
            json!({"type":"session_meta","payload":{"cwd":"/sample/worktrees/Blue/alpha","git":{"branch":"topic/Violet"}}}),
            codex_message("user", "input_text", "Read the sample"),
        ],
    );

    for query in ["worktrees/blue", "TOPIC/violet", "codex"] {
        let rows = f.json(&["find", query, "--json"]);
        assert_eq!(rows.as_array().unwrap().len(), 1, "{query}");
        assert_eq!(rows[0]["ref"], format!("codex:{D}"));
    }

    f.ok(&["name", B, "Alpha"]);
    assert_eq!(
        f.ids(&["find", "ALPHA", "-n", "1", "--json"]),
        [B],
        "an exact alias beats a literal project name, even on a newer session"
    );
    let reference = format!("copilot:{D}");
    f.ok(&["name", A, &reference]);
    let rows = f.json(&["find", &reference, "--json"]);
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(
        rows[0]["ref"], reference,
        "a label cannot outrank the real ref"
    );
    assert_eq!(rows[1]["id"], A);
    assert_eq!(
        f.ids(&["find", D, "--json"]),
        [D, D, A],
        "both owners of the complete native id precede a text mention"
    );
    assert!(
        f.ids(&["find", "cccc3333", "--json"]).is_empty(),
        "ids are not added to the substring or fuzzy haystack"
    );
    let alpha = f.work("alpha");
    f.transcript(
        &reference,
        &alpha,
        0,
        &[user("Another session", &alpha, "2026-01-01T10:00:00Z")],
    );
    assert_eq!(
        f.json(&["find", &reference, "-n", "1", "--json"])[0]["ref"],
        reference,
        "a native id containing a colon cannot shadow another session's qualified ref"
    );
}

#[test]
fn source_is_a_strict_composable_filter_for_lists_and_both_search_modes() {
    let f = Fixture::new("source-filter");
    with_copilot(&f);
    assert_eq!(
        f.ids(&["ls", "--source=claude", "-p", "alpha", "--json"]),
        [A, C]
    );
    assert_eq!(
        f.ids(&["find", "alpha", "--source", "copilot", "--json"]),
        [D]
    );
    assert!(f.ids(&["ls", "--source", "codex", "--json"]).is_empty());
    if sessio::search::rg_path().is_some() {
        assert_eq!(
            f.ids(&["find", "--text", "lexer", "--source", "copilot", "--json"]),
            [D]
        );
        assert!(f
            .ids(&["find", "--text", "lexer", "--source", "claude", "--json"])
            .is_empty());
        assert!(
            f.ids(&["find", "--text", "feat", "--source", "copilot", "--json"])
                .is_empty(),
            "a metadata-only branch never becomes a conversation hit"
        );
    }
    for args in [
        &["ls", "--source"][..],
        &["find", "x", "--source=other"],
        &["ls", "--source=claude", "--source=copilot"],
        &["show", A, "--source=claude"],
    ] {
        assert_eq!(f.run(args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn ls_and_find_use_the_last_late_rename_without_opening_the_session() {
    let f = Fixture::new("late-rename");
    late_rename::write(&f.root.join("claude/projects"), D);

    let rows = f.json(&["ls", "-p", "sample-index", "--json"]);
    assert_eq!(rows[0]["title"], "Index audit");
    assert_eq!(f.ids(&["find", "Index audit", "--json"]), [D]);
}

#[test]
fn pins_outlive_the_browse_cap_and_archive_without_changing_normal_ls() {
    let f = Fixture::new("pins-cap");
    let alpha = f.work("alpha");
    let before = f.json(&["show", C, "--json"]);
    let file = Path::new(before["transcript"].as_str().unwrap());
    let bytes = fs::read(file).unwrap();
    let modified = fs::metadata(file).unwrap().modified().unwrap();
    for n in 0..sessio::discover::CAP {
        f.transcript(&format!("filler-{n}"), &alpha, 100, &[]);
    }

    f.ok(&["pin", "claude:cccc"]);
    assert!(f.ok(&["pin", C]).contains("already pinned"));
    f.ok(&["pin", B]);
    assert_eq!(f.ids(&["ls", "-n", "0", "--json"]), [A]);
    assert_eq!(f.ids(&["ls", "--pinned", "--json"]), [B, C]);
    assert_eq!(f.ids(&["ls", "--pinned", "-n", "1", "--json"]), [B]);
    assert_eq!(
        f.ids(&["ls", "--pinned", "-p", "alpha", "--open", "--json"]),
        [C]
    );
    let mut expected = before.clone();
    expected["pinned"] = json!(true);
    assert_eq!(f.json(&["show", C, "--json"]), expected);
    assert_eq!(fs::read(file).unwrap(), bytes);
    assert_eq!(fs::metadata(file).unwrap().modified().unwrap(), modified);

    f.ok(&["archive", C]);
    assert_eq!(f.ids(&["ls", "--pinned", "--json"]), [B]);
    assert_eq!(f.ids(&["ls", "--pinned", "--archived", "--json"]), [C]);
    f.ok(&["unarchive", C]);
    assert_eq!(f.ids(&["ls", "--pinned", "--json"]), [B, C]);
    f.ok(&["unpin", C]);
    assert_eq!(f.ids(&["ls", "--pinned", "--json"]), [B]);
    assert_eq!(f.json(&["show", C, "--json"])["pinned"], false);
}

#[test]
fn pin_refs_are_local_private_and_include_explicitly_bookmarked_helpers() {
    use std::os::unix::fs::PermissionsExt;

    let f = Fixture::new("pins-ref");
    with_copilot(&f);
    rollout(
        &f,
        "01",
        D,
        &[
            json!({"type":"session_meta","payload":{"id":D,"originator":"codex_exec"}}),
            codex_message("user", "input_text", "Read the sample"),
        ],
    );
    assert_eq!(f.run(&["pin", D]).status.code(), Some(1));
    for args in [
        vec!["pin", A, "--host", "peer"],
        vec!["unpin", A, "--host", "peer"],
        vec!["ls", "--pinned", "--host", "peer"],
        vec!["find", "docs", "--pinned"],
    ] {
        assert_eq!(f.run(&args).status.code(), Some(2), "{args:?}");
    }
    // Nothing, including an agent binary, needs to be on PATH to set a pin.
    std::thread::scope(|s| {
        for r in ["copilot:dddd", "codex:dddd"] {
            let f = &f;
            s.spawn(move || {
                assert!(f
                    .cmd(&["pin", r])
                    .env("PATH", &f.root)
                    .output()
                    .unwrap()
                    .status
                    .success())
            });
        }
    });
    let path = f.root.join("claude/.sessio/pins.json");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let pins = f.json(&["ls", "--pinned", "--json"]);
    assert_eq!(pins.as_array().unwrap().len(), 2);
    let helper = f.json(&["ls", "--pinned", "--source", "codex", "--json"]);
    assert_eq!(helper[0]["helper"], true);
    assert_eq!(helper[0]["pinned"], true);
    f.ok(&["unpin", "copilot:dddd"]);
    assert_eq!(f.json(&["ls", "--pinned", "--json"]), helper);
    fs::write(&path, "broken").unwrap();
    assert_eq!(f.run(&["pin", B]).status.code(), Some(1));
    assert_eq!(f.run(&["ls", "--pinned"]).status.code(), Some(1));
    assert_eq!(fs::read_to_string(path).unwrap(), "broken");
}

#[test]
fn a_missing_pin_never_matches_a_prefix_neighbour_and_can_be_removed() {
    let f = Fixture::new("pins-missing");
    let reference = format!("claude:{C}");
    f.ok(&["pin", &reference]);
    let row = f.json(&["show", &reference, "--json"]);
    fs::remove_file(row["transcript"].as_str().unwrap()).unwrap();
    let neighbour = format!("{C}-other");
    let alpha = f.work("alpha");
    f.transcript(
        &neighbour,
        &alpha,
        0,
        &[user("Another session", &alpha, "2026-01-01T10:00:00Z")],
    );
    assert!(f.ok(&["pin", &reference]).contains("already pinned"));
    let output = f.run(&["ls", "--pinned", "--json"]);
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!([])
    );
    assert!(stderr(&output).contains(&format!("unavailable: {reference}")));
    f.ok(&["pin", &neighbour]);
    f.ok(&["unpin", &reference]);
    assert_eq!(f.ids(&["ls", "--pinned", "--json"]), [neighbour]);
    assert!(f.run(&["ls", "--pinned", "--json"]).stderr.is_empty());
}

#[test]
fn aliases_survive_native_renames_without_touching_transcripts_or_changing_refs() {
    let f = Fixture::new("alias-rename");
    let before = f.json(&["show", A, "--json"]);
    let file = Path::new(before["transcript"].as_str().unwrap());
    let bytes = fs::read(file).unwrap();
    let modified = fs::metadata(file).unwrap().modified().unwrap();
    let label = "Revisión 日本語";
    f.ok(&["name", "claude:aaaa1", label]);
    let mut expected = before.clone();
    expected["alias"] = json!(label);
    assert_eq!(f.json(&["show", A, "--json"]), expected);
    assert!(f.ok(&["ls"]).lines().any(|line| line.ends_with(label)));
    assert!(f
        .ok(&["show", A])
        .starts_with(&format!("{label}\n  title     Refactor the parser\n")));
    assert_eq!(f.ids(&["find", "revisión 日本語", "--json"]), [A]);
    assert_eq!(f.ids(&["find", "Refactor the parser", "--json"]), [A]);
    assert_eq!(fs::read(file).unwrap(), bytes);
    assert_eq!(fs::metadata(file).unwrap().modified().unwrap(), modified);

    f.transcript(
        A,
        &f.work("alpha"),
        10,
        &[
            user("check the sample", &f.work("alpha"), "2026-01-01T10:00:00Z"),
            json!({"type": "custom-title", "customTitle": "Index audit"}),
        ],
    );
    let found = f.json(&["find", "Index audit", "--json"]);
    assert_eq!(found[0]["title"], "Index audit");
    assert_eq!(found[0]["alias"], label);
    f.ok(&["name", A, "--clear"]);
    assert!(f.ok(&["show", A]).starts_with("Index audit\n"));
    assert_eq!(
        f.json(&["show", A, "--json"]).get("alias"),
        Some(&Value::Null)
    );
    assert!(f.ids(&["find", label, "--json"]).is_empty());
}

#[test]
fn concurrent_names_with_a_shared_id_and_duplicate_label_stay_independent() {
    use std::os::unix::fs::PermissionsExt;

    let f = Fixture::new("alias-shared-id");
    with_copilot(&f);
    rollout(
        &f,
        "01",
        D,
        &[codex_message("user", "input_text", "Read the sample")],
    );
    let label = "校正";
    assert_eq!(f.run(&["name", D, label]).status.code(), Some(1));
    std::thread::scope(|s| {
        s.spawn(|| f.ok(&["name", "copilot:dddd", label]));
        s.spawn(|| f.ok(&["name", "codex:dddd", label]));
    });
    let rows = f.json(&["find", label, "--json"]);
    let refs: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["ref"].as_str().unwrap())
        .collect();
    assert_eq!(refs.len(), 2);
    for source in ["copilot", "codex"] {
        assert!(refs.contains(&format!("{source}:{D}").as_str()));
    }
    let mode = fs::metadata(f.root.join("claude/.sessio/aliases.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    f.ok(&["name", "codex:dddd", "--clear"]);
    let rows = f.json(&["find", label, "--json"]);
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["ref"], format!("copilot:{D}"));
}

#[test]
fn naming_never_replaces_unreadable_state_or_confuses_a_label_with_clear() {
    let f = Fixture::new("alias-error");
    f.ok(&["name", A, "--", "--clear"]);
    for args in [
        vec!["name", A],
        vec!["name", A, "--clear", "other"],
        vec!["name", A, "　"],
        vec!["name", A, "line\nbreak"],
        vec!["name", A, "\x1b[31mred"],
    ] {
        assert_eq!(f.run(&args).status.code(), Some(2), "{args:?}");
    }
    assert_eq!(f.json(&["show", A, "--json"])["alias"], "--clear");
    let path = f.root.join("claude/.sessio/aliases.json");
    fs::write(&path, "broken").unwrap();
    let result = f.run(&["name", B, "another"]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert_eq!(fs::read_to_string(path).unwrap(), "broken");
}

#[test]
fn show_takes_a_prefix_only_one_session_has() {
    let f = Fixture::new("show");
    let out = f.ok(&["show", "aaaa1"]);
    assert!(out.starts_with("Refactor the parser\n"), "{out}");
    for part in [A, "alpha", "first prompt", "  please refactor\n  the parser", "last reply", "needle-in-body"] {
        assert!(out.contains(part), "missing {part:?} in\n{out}");
    }

    let v = f.json(&["show", "--json", C]);
    assert_eq!(v["prompts"], 2);
    assert_eq!(v["last_prompt"], "and a follow-up nobody answered");
    assert_eq!(v["open_reason"], "your prompt got no reply");

    let ambiguous = f.run(&["show", "aaaa"]);
    assert_eq!(ambiguous.status.code(), Some(1));
    assert!(stderr(&ambiguous).contains("matches 2 sessions"), "{}", stderr(&ambiguous));
    assert_eq!(f.run(&["show", "ffff"]).status.code(), Some(1));
}

#[test]
fn shared_ids_need_a_source_and_never_share_a_process_or_archive_entry() {
    let f = Fixture::new("shared-id");
    with_copilot(&f);
    let beta = f.work("beta");
    f.transcript(
        D,
        &beta,
        30,
        &[user("compare the samples", &beta, "2026-01-01T10:00:00Z")],
    );
    let mut decoy = Decoy::start(&f, D, "waiting");
    let claude = format!("claude:{D}");
    let copilot = format!("copilot:{D}");

    for arg in [D, "dddd"] {
        let out = f.run(&["archive", arg]);
        assert_eq!(out.status.code(), Some(1));
        assert!(stderr(&out).contains(&claude) && stderr(&out).contains(&copilot));
    }
    let listed = f.ok(&["ls"]);
    for (short, full) in [("claude:dddd4444", &claude), ("copilot:dddd4444", &copilot)] {
        assert!(listed.split_whitespace().any(|w| w == short), "{listed}");
        let shown = f.json(&["show", short, "--json"]);
        assert_eq!(shown["id"], D);
        assert_eq!(shown["ref"], full.as_str());
    }
    let waiting = f.json(&["ls", "--waiting", "--json"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["ref"], claude);
    assert_eq!(waiting[0]["running"]["pid"], decoy.child.id());
    let found = f.json(&["find", "lexer", "--json"]);
    assert_eq!(found[0]["ref"], copilot);
    assert!(found[0]["running"].is_null());
    let printed = f.run(&["resume", "--print", &copilot]);
    assert!(printed.status.success() && printed.stderr.is_empty());
    assert!(String::from_utf8_lossy(&printed.stdout).contains(&format!("copilot --resume='{D}'")));
    assert!(stderr(&f.run(&["kill", &copilot])).contains("Claude-only"));
    assert!(decoy.running());

    // A pre-Copilot archive entry belongs only to Claude. Toggling the other row must leave it.
    let state = f.root.join("claude/.sessio");
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("archived.json"), json!([D]).to_string()).unwrap();
    f.ok(&["archive", &copilot]);
    f.ok(&["unarchive", &copilot]);
    let archived = f.json(&["ls", "--archived", "--json"]);
    assert_eq!(archived.as_array().unwrap().len(), 1);
    assert_eq!(archived[0]["ref"], claude);
}

#[test]
fn printed_prefixes_account_for_older_files_and_duplicates_resolve_to_the_newest() {
    let f = Fixture::new("short-ref");
    let alpha = f.work("alpha");
    let beta = f.work("beta");
    let session = |id, dir, age, prompt| {
        f.transcript(id, dir, age, &[user(prompt, dir, "2026-01-01T10:00:00Z")]);
    };
    session(A, &beta, 5, "newest copy");
    session(
        "aaaa1111-1000-4000-8000-000000000001",
        &alpha,
        86_400,
        "old neighbour",
    );
    // Empty files count towards the browse cap, but never appear in the filtered result.
    for n in 0..sessio::discover::CAP {
        f.transcript(&format!("filler-{n}"), &alpha, 3600, &[]);
    }
    let text = f.ok(&["find", "newest", "-n", "1"]);
    assert!(text.split_whitespace().any(|s| s == "aaaa1111-0"), "{text}");
    for selector in ["aaaa1111-0", "claude:aaaa1111-0", A] {
        let shown = f.json(&["show", selector, "--json"]);
        assert_eq!(shown["title"], "newest copy");
        assert_eq!(shown["ref"], format!("claude:{A}"));
    }
    assert_eq!(f.run(&["show", "claude:aaaa1111"]).status.code(), Some(1));
    assert_eq!(
        f.run(&["show", "copilot:aaaa1111-0"]).status.code(),
        Some(1)
    );
    for bad in ["claude:", ":aaaa", "other:aaaa"] {
        assert_eq!(f.run(&["show", bad]).status.code(), Some(2), "{bad}");
    }
}

#[test]
fn a_pulled_ref_resolves_only_in_the_named_copy() {
    let f = Fixture::new("host-ref");
    let projects = f
        .root
        .join("claude/.sessio/hosts/sample-peer/projects/sample-project");
    fs::create_dir_all(&projects).unwrap();
    let line = user(
        "copied sample",
        Path::new("/sample/project"),
        "2026-01-01T10:00:00Z",
    );
    fs::write(projects.join(format!("{A}.jsonl")), format!("{line}\n")).unwrap();
    job(
        &f,
        "local",
        json!({"sessionId":A,"updatedAt":chrono::Utc::now().to_rfc3339(),"state":"running"}),
    );
    let _decoy = Decoy::start(&f, A, "busy");
    let reference = format!("claude:{A}");
    f.ok(&["name", &reference, "Local notebook"]);
    f.ok(&["pin", &reference]);
    assert_eq!(
        f.run(&["name", &reference, "--clear", "--host", "sample-peer"])
            .status
            .code(),
        Some(2)
    );
    let copy = f.json(&["show", &reference, "--host", "sample-peer", "--json"]);
    assert_eq!(copy["pinned"], false);
    assert_eq!(copy.get("alias"), Some(&Value::Null));
    assert_eq!(copy["ref"], reference);
    assert_eq!(copy["host"], "sample-peer");
    assert_eq!(copy["first_prompt"], "copied sample");
    assert!(f
        .ok(&["ls", "--host", "sample-peer"])
        .contains("host last pull unknown"));
    let marker = projects.parent().unwrap().parent().unwrap().join(".sessio");
    fs::create_dir_all(&marker).unwrap();
    let then = chrono::Utc::now() - chrono::Duration::days(2);
    fs::write(
        marker.join("pulled.json"),
        json!({"at":then.timestamp_millis(),"days":1}).to_string(),
    )
    .unwrap();
    let listed = f.json(&["ls", "--host", "sample-peer", "--json"]);
    assert_eq!(
        listed[0]["host_pulled_at"],
        then.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    assert_ne!(listed[0]["host_pulled_at"], listed[0]["modified"]);
    assert!(f
        .ok(&["ls", "--host", "sample-peer"])
        .contains("host last pulled 2d ago"));
    assert!(copy["running"].is_null());
    assert!(copy.get("background").is_none());
    let local = f.json(&["show", &reference, "--json"]);
    assert_eq!(local["background"]["state"], "running");
    assert_eq!(local["alias"], "Local notebook");
    assert!(local.get("host").is_none());
    assert_ne!(local["first_prompt"], copy["first_prompt"]);
    assert_eq!(
        f.ok(&["resume", "--host", "sample-peer", "--check", &reference]),
        format!("pulled copy — run on sample-peer:\n  cd -- '/sample/project' && claude --resume '{A}'\n")
    );
    assert_eq!(
        f.json(&[
            "resume",
            "--host",
            "sample-peer",
            "--check",
            "--json",
            &reference
        ]),
        json!({"ref":reference, "verdict":"pulled", "host":"sample-peer", "cwd":"/sample/project",
               "command":format!("cd -- '/sample/project' && claude --resume '{A}'")})
    );
    let tail = f.json(&["tail", &reference, "--host", "sample-peer", "--json"]);
    assert_eq!(tail["ref"], reference);
    assert_eq!(tail["host"], "sample-peer");
    assert_eq!(tail["entries"][0]["text"], "copied sample");
    assert!(f
        .ok(&["tail", &reference, "--host", "sample-peer"])
        .contains("pulled snapshot @sample-peer"));
    let running = f.json(&["tail", &reference, "-n", "1", "--json"]);
    assert_eq!(running["entries"][0]["text"], local["last_reply"]);
    assert!(running.get("host").is_none());
    assert_eq!(
        f.run(&["show", "claude:cccc", "--host", "sample-peer"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        f.run(&["resume", &reference, "--host", "sample-peer", "--print"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn show_totals_tokens_once_per_api_response() {
    let f = Fixture::new("tokens");
    let alpha = f.work("alpha");
    // Two lines of one response (same message id, same usage), then a second response.
    let turn = |id: &str, block: &str, input: u64, output: u64, write: u64, read: u64| {
        json!({"type": "assistant", "timestamp": "2026-09-01T11:01:00.000Z", "message": {
            "id": id, "content": [{"type": block, "text": "ok"}],
            "usage": {"input_tokens": input, "output_tokens": output,
                      "cache_creation_input_tokens": write, "cache_read_input_tokens": read}}})
    };
    let d = "dddd4444-0000-4000-8000-000000000004";
    f.transcript(d, &alpha, 30, &[
        user("count my tokens", &alpha, "2026-09-01T11:00:00.000Z"),
        turn("msg_1", "tool_use", 10, 800, 31_000, 700_000),
        turn("msg_1", "text", 10, 800, 31_000, 700_000),
        turn("msg_2", "text", 800, 5_000, 600_000, 27_000_000),
    ]);

    let v = f.json(&["show", "--json", d]);
    assert_eq!(
        v["tokens"],
        json!({"input": 810, "output": 5_800, "cache_write": 631_000, "cache_read": 27_700_000})
    );
    let out = f.ok(&["show", d]);
    assert!(out.contains("tokens    in 810 · out 5.8k · cache w 631k · r 27.7M"), "{out}");

    // A transcript without usage data has no totals, and no line for them.
    assert_eq!(f.json(&["show", "--json", A])["tokens"], Value::Null);
    assert!(!f.ok(&["show", A]).contains("\n  tokens "));
}

#[test]
fn archive_hides_a_session_and_unarchive_brings_it_back() {
    let f = Fixture::new("archive");
    assert!(f.ok(&["archive", "aaaa1"]).starts_with("archived  aaaa1111"));
    assert_eq!(f.ids(&["ls", "--json"]), [B, C]);
    assert_eq!(f.ids(&["ls", "--json", "--archived"]), [A]);
    assert!(f.root.join("claude/.sessio/archived.json").exists());

    // Explicit, not a toggle: archiving twice must not unarchive.
    assert!(f.ok(&["archive", "aaaa1"]).starts_with("already archived"));
    assert_eq!(f.ids(&["ls", "--json", "--archived"]), [A]);

    assert!(f.ok(&["unarchive", "aaaa1"]).starts_with("unarchived"));
    assert_eq!(f.ids(&["ls", "--json"]), [A, B, C]);
    assert!(f.ok(&["unarchive", "aaaa1"]).starts_with("not archived"));
}

#[test]
fn reply_runs_claude_in_the_sessions_folder_and_cleans_its_answer() {
    let f = Fixture::new("reply");
    let log = f.root.join("claude-args.log");
    let path = f.fake_claude(r#"{ pwd -P; printf '%s\n' "$@"; } > "$FAKE_LOG"; printf 'the answer\033]52;c;eA==\007 ok\n'"#);

    let o = f.cmd(&["reply", "aaaa1", "hello", "there"]).env("PATH", &path).env("FAKE_LOG", &log).output().unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    // The escape sequence is stripped: a reply is transcript text, and could set the clipboard.
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "the answer]52;c;eA== ok\n");
    let seen = fs::read_to_string(&log).unwrap();
    let expected = format!(
        "{}\n-p\n--resume\n{A}\n--\nhello there\n",
        f.work("alpha").display()
    );
    assert_eq!(seen, expected);
}

#[test]
fn reply_turns_code_mode_on_only_for_a_session_started_in_it() {
    let f = Fixture::new("reply-code-mode");
    let alpha = f.work("alpha");
    let d = "dddd1111-0000-4000-8000-000000000004";
    f.transcript(d, &alpha, 30, &[
        json!({"type": "repl-mode", "replMode": true, "sessionId": d}),
        user("started in code mode", &alpha, "2026-09-01T11:00:00.000Z"),
        assistant("Yes.", "2026-09-01T11:01:00.000Z"),
    ]);
    let log = f.root.join("args");
    let path = f.fake_claude(r#"printf '%s\n' "$@" > "$FAKE_LOG"; echo ok"#);

    // `claude -p` refuses to resume a Code Mode session unless Code Mode is in --settings' env.
    let o = f.cmd(&["reply", "dddd1", "hi"]).env("PATH", &path).env("FAKE_LOG", &log).output().unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let settings = r#"{"env":{"CLAUDE_CODE_EXPERIMENTAL_CODE_MODE":"1"}}"#;
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        format!("-p\n--settings\n{settings}\n--resume\n{d}\n--\nhi\n")
    );

    let o = f.cmd(&["reply", "aaaa1", "hi"]).env("PATH", &path).env("FAKE_LOG", &log).output().unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(fs::read_to_string(&log).unwrap(), format!("-p\n--resume\n{A}\n--\nhi\n"));
}

#[test]
fn reply_json_returns_this_turns_answer_and_keeps_option_like_prompts_literal() {
    let f = Fixture::new("reply-json");
    let log = f.root.join("args");
    let path = f.fake_claude(
        r#"printf '%s\n' "$@" >> "$FAKE_LOG"; printf 'First line\n"Second"\007 line\n'"#,
    );
    let o = f
        .cmd(&["reply", "--json", "claude:aaaa1", "--", "--help"])
        .env("PATH", path)
        .env("FAKE_LOG", &log)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let receipt: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(receipt["ref"], format!("claude:{A}"));
    assert_eq!(receipt["outcome"], "answered");
    assert_eq!(receipt["answer"], "First line\n\"Second\" line");
    assert_eq!(
        fs::read_to_string(log).unwrap(),
        format!("-p\n--resume\n{A}\n--\n--help\n")
    );
}

#[test]
fn reply_json_never_resends_or_guesses_an_answer_after_a_lost_response() {
    let f = Fixture::new("reply-unknown");
    let shown = f.json(&["show", A, "--json"]);
    let file = shown["transcript"].as_str().unwrap();
    let event = assistant("Already acted.", "2026-09-01T11:00:00Z");
    let path = f.fake_claude(
        r#"printf '%s\n' "$EVENT" >> "$TRANSCRIPT"; printf 'partial output'; echo 'response lost' >&2; exit 3"#,
    );
    let o = f
        .cmd(&["reply", A, "Check once", "--json"])
        .env("PATH", path)
        .env("EVENT", event.to_string())
        .env("TRANSCRIPT", file)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    let receipt: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(receipt["ref"], format!("claude:{A}"));
    assert_eq!(receipt["outcome"], "unknown");
    assert_eq!(receipt.get("answer"), Some(&Value::Null));
    assert!(stderr(&o).contains("response lost"));
    assert!(stderr(&o).contains(&format!("sessions tail claude:{A}")));
    assert_eq!(
        fs::read_to_string(file)
            .unwrap()
            .matches("Already acted.")
            .count(),
        1
    );
}

#[test]
fn reply_json_needs_a_usable_answer_even_on_a_successful_exit() {
    let f = Fixture::new("reply-no-answer");
    for script in [r"printf ' \007\n'", r"printf '\377'"] {
        let path = f.fake_claude(script);
        let o = f
            .cmd(&["reply", "--json", A, "Hello"])
            .env("PATH", path)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(1));
        let receipt: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(receipt["outcome"], "unknown");
        assert_eq!(receipt.get("answer"), Some(&Value::Null));
    }
}

#[test]
fn reply_json_has_no_turn_receipt_if_claude_never_started() {
    let f = Fixture::new("reply-not-started");
    let args = ["reply", "--json", A, "Hello"];
    let o = f.cmd(&args).env("PATH", &f.root).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("reply not started"));
    assert!(o.stdout.is_empty());

    let _decoy = Decoy::start(&f, A, "waiting");
    let log = f.root.join("calls");
    let path = f.fake_claude(r#"echo called >> "$FAKE_LOG""#);
    let o = f
        .cmd(&args)
        .env("PATH", path)
        .env("FAKE_LOG", &log)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("session is running"));
    assert!(o.stdout.is_empty());
    assert!(!log.exists());
}

#[test]
fn reply_reads_the_message_from_stdin_only_when_asked() {
    use std::io::Write;
    let f = Fixture::new("reply-stdin");
    let log = f.root.join("claude-args.log");
    let path = f.fake_claude(r#"printf '%s\n' "$@" > "$FAKE_LOG"; echo ok"#);
    let mut child = f.cmd(&["reply", C, "-"]).env("PATH", &path).env("FAKE_LOG", &log)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"from a pipe").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    assert!(fs::read_to_string(&log).unwrap().ends_with("from a pipe\n"));
}

#[test]
fn a_failing_claude_is_reported_not_swallowed() {
    let f = Fixture::new("reply-fail");
    let path = f.fake_claude("echo 'boom: not logged in' >&2; exit 3");
    let o = f.cmd(&["reply", "aaaa1", "hi"]).env("PATH", &path).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("boom: not logged in"), "{}", stderr(&o));
    assert!(o.stdout.is_empty());
}

#[test]
fn resume_prints_the_command_and_needs_a_terminal_to_run_it() {
    let f = Fixture::new("resume");
    let expected = format!("cd -- '{}' && claude --resume '{A}'\n", f.work("alpha").display());
    assert_eq!(f.ok(&["resume", "--print", "aaaa1"]), expected);

    let o = f.run(&["resume", "aaaa1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("needs an interactive terminal"));
    assert!(stderr(&o).contains(&format!("claude --resume '{A}'")));
}

#[test]
fn resume_check_reports_the_folder_without_launching_or_maintaining_the_archive() {
    let f = Fixture::new("resume-check");
    let state = f.root.join("claude/.sessio");
    fs::create_dir_all(&state).unwrap();
    let archive = state.join("archived.json");
    let legacy = json!([A]).to_string();
    fs::write(&archive, &legacy).unwrap();

    let cwd = f.work("notebook's folder");
    fs::create_dir(&cwd).unwrap();
    f.transcript(D, &cwd, 60, &[user("sample", &cwd, "2026-01-01T10:00:00Z")]);
    let check = f
        .cmd(&["resume", "--check", D])
        .env("PATH", f.fake_claude("touch was-launched; exit 99"))
        .output()
        .unwrap();
    assert!(check.status.success() && check.stderr.is_empty());
    let command = format!(
        "cd -- '{}/notebook'\\''s folder' && claude --resume '{D}'",
        cwd.parent().unwrap().display()
    );
    assert_eq!(
        String::from_utf8(check.stdout).unwrap(),
        format!("would resume here:\n  {command}\n")
    );
    assert!(!cwd.join("was-launched").exists());
    assert_eq!(fs::read_to_string(archive).unwrap(), legacy);

    fs::remove_dir(&cwd).unwrap();
    let mut decoy = Decoy::start(&f, D, "busy");
    let guard = f.ok(&["resume", D, "--check"]);
    assert!(guard.contains(&format!("already running (pid {}", decoy.child.id())));
    assert!(guard.contains("busy") && guard.contains("go to that window"));
    let tty = f.json(&["show", D, "--json"])["running"]["tty"].clone();
    assert_eq!(
        f.json(&["resume", "--check", D, "--json"]),
        json!({"ref":format!("claude:{D}"), "verdict":"running", "command":command, "cwd":cwd,
               "pid":decoy.child.id(), "tty":tty})
    );
    assert!(decoy.running());
}

#[test]
fn resume_check_reports_folder_blockers_on_stdout_and_exits_one() {
    let f = Fixture::new("resume-check-blocked");
    let cwd = f.work("unavailable");
    f.transcript(D, &cwd, 60, &[user("sample", &cwd, "2026-01-01T10:00:00Z")]);
    let blocked = |verdict: &str, message: &str| {
        let text = f.run(&["resume", "--check", D]);
        assert_eq!(text.status.code(), Some(1));
        assert!(String::from_utf8(text.stdout).unwrap().starts_with(message));
        let report = f.run(&["resume", "--check", D, "--json"]);
        assert_eq!(report.status.code(), Some(1));
        assert_eq!(
            serde_json::from_slice::<Value>(&report.stdout).unwrap(),
            json!({"ref":format!("claude:{D}"), "verdict":verdict, "cwd":cwd,
                   "command":format!("cd -- '{}' && claude --resume '{D}'", cwd.display())})
        );
    };
    blocked("folder_gone", "cannot resume: folder gone");
    fs::write(&cwd, "").unwrap();
    blocked("not_a_folder", "cannot resume: not a folder");
    fs::remove_file(&cwd).unwrap();
    // ELOOP even when tests run as root: permission bits alone would not block stat.
    std::os::unix::fs::symlink(&cwd, &cwd).unwrap();
    blocked("unreadable", "cannot check folder");
}

#[test]
fn resume_check_distinguishes_an_unrecorded_cwd_from_a_missing_folder() {
    let f = Fixture::new("resume-check-no-cwd");
    f.copilot(
        D,
        "",
        60,
        &[cp_event(
            "user.message",
            json!({"content":"sample"}),
            "2026-01-01T10:00:00Z",
        )],
    );
    assert_eq!(
        f.ok(&["resume", "copilot:dddd", "--check"]),
        format!("would resume here in the current folder (no folder recorded):\n  cd -- '.' && copilot --resume='{D}'\n")
    );
    assert_eq!(
        f.json(&["resume", "copilot:dddd", "--check", "--json"]),
        json!({"ref":format!("copilot:{D}"), "verdict":"resume", "command":format!("cd -- '.' && copilot --resume='{D}'"), "cwd":null})
    );
}

#[test]
fn a_wrong_command_line_exits_2() {
    let f = Fixture::new("usage");
    for args in [
        &["frob"][..],
        &["ls", "parser"],
        &["ls", "--opne"],
        &["show"],
        &["show", "a", "b"],
        &["find"],
        &["reply", "aaaa1"],
        &["resume", "--check", "--force", A],
        &["resume", "--check", "--print", A],
        &["resume", "--json", A],
        &["resume", "--print", "--json", A],
        &["archive"],
        &["ls", "--here", "-p", "alpha"],
        &["kill"],
        &["kill", "a", "b"],
        &["kill", "aaaa1", "--force"],
    ] {
        assert_eq!(f.run(args).status.code(), Some(2), "{args:?}");
    }
    assert!(f.ok(&["ls", "--help"]).contains("FILTERS"));
    assert!(f.ok(&["help"]).contains("sessions reply"));
    assert!(f.ok(&["help"]).contains("sessions kill"));
}

/// A process this test owns, dressed as a running `claude` for session `id`: `sleep` run through
/// a symlink named `claude`, plus the registry row Claude Code would have written for it. Never a
/// real claude — the kill tests signal only this. A symlink, not a copy: macOS kills a copied
/// system binary on launch for its broken signature.
struct Decoy {
    child: std::process::Child,
}

impl Decoy {
    fn start(f: &Fixture, id: &str, status: &str) -> Self {
        let bin = f.root.join("decoy");
        fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("claude");
        if !exe.exists() {
            std::os::unix::fs::symlink("/bin/sleep", &exe).unwrap();
        }
        let child = Command::new(&exe).arg("60").spawn().unwrap();
        let reg = f.root.join("claude/sessions");
        fs::create_dir_all(&reg).unwrap();
        let row = json!({"pid": child.id(), "sessionId": id, "status": status});
        fs::write(reg.join(format!("{}.json", child.id())), row.to_string()).unwrap();
        Decoy { child }
    }

    fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
}

impl Drop for Decoy {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Backdate one fixture transcript.
fn age(f: &Fixture, id: &str, secs: u64) {
    let file = fs::read_dir(f.root.join("claude/projects"))
        .unwrap()
        .flat_map(|d| fs::read_dir(d.unwrap().path()).unwrap())
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy().starts_with(id))
        .unwrap();
    let when = SystemTime::now() - Duration::from_secs(secs);
    fs::File::options().write(true).open(&file).unwrap().set_modified(when).unwrap();
}

#[test]
fn kill_ends_a_running_session_idle_for_more_than_48h() {
    let f = Fixture::new("kill");
    age(&f, C, 3 * 86_400);
    let mut decoy = Decoy::start(&f, C, "idle");
    let pid = decoy.child.id();

    let v = f.json(&["kill", "--json", "cccc3"]);
    assert_eq!(v["id"], C);
    assert_eq!(v["pid"], pid);
    assert_eq!(v["idle_days"], 3);
    assert_eq!(v["ended"], true);
    assert!(!decoy.running(), "the decoy got SIGTERM");
}

#[test]
fn kill_refuses_anything_but_a_stale_idle_session() {
    let f = Fixture::new("kill-refuse");
    // Not running at all.
    let o = f.run(&["kill", "aaaa1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("not running — there is nothing to end"),
        "{}",
        stderr(&o)
    );

    // Running, but written to two hours ago.
    let mut recent = Decoy::start(&f, C, "idle");
    let o = f.run(&["kill", "--json", C]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("active 2h ago"), "{}", stderr(&o));
    assert!(o.stdout.is_empty());
    assert!(recent.running(), "left alone");
    drop(recent);

    // Old, but busy or waiting on the user.
    age(&f, B, 5 * 86_400);
    for (status, why) in [("busy", "busy"), ("waiting", "waiting on you")] {
        let mut d = Decoy::start(&f, B, status);
        let o = f.run(&["kill", B]);
        assert_eq!(o.status.code(), Some(1), "{status}");
        assert!(stderr(&o).contains(why), "{status}: {}", stderr(&o));
        assert!(d.running(), "{status}: left alone");
        let _ = fs::remove_file(f.root.join(format!("claude/sessions/{}.json", d.child.id())));
    }
}

#[test]
fn kill_will_not_signal_a_process_that_is_not_claude() {
    // The registry says session C is pid N, but pid N is a plain `sleep`: a recycled pid, or a
    // registry row that lies. The rules pass; the re-check before signalling must not.
    let f = Fixture::new("kill-notclaude");
    age(&f, C, 3 * 86_400);
    let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let reg = f.root.join("claude/sessions");
    fs::create_dir_all(&reg).unwrap();
    let row = json!({"pid": child.id(), "sessionId": C, "status": "idle"});
    fs::write(reg.join(format!("{}.json", child.id())), row.to_string()).unwrap();

    let o = f.run(&["kill", C]);
    let alive = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("not a claude process"), "{}", stderr(&o));
    assert!(alive, "the sleep was left alone");
}

#[test]
fn copilot_sessions_merge_into_the_list_by_age_and_say_where_they_came_from() {
    let f = Fixture::new("copilot-ls");
    with_copilot(&f);
    // A folder Copilot made but never talked in is not a session.
    fs::create_dir_all(f.root.join("copilot/session-state/empty-one")).unwrap();

    let v = f.json(&["ls", "--json"]);
    let rows = v.as_array().unwrap();
    let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [A, D, B, C]);
    assert_eq!(rows[0]["source"], "claude");
    let d = &rows[1];
    assert_eq!(d["source"], "copilot");
    assert_eq!(d["title"], "Copilot fixes the lexer");
    assert_eq!(d["project"], "alpha", "grouped with the Claude sessions from the same folder");
    assert_eq!(d["branch"], "feat");
    assert_eq!(d["first_prompt"], "fix the lexer");
    assert_eq!(d["running"], Value::Null);
    assert!(d["transcript"].as_str().unwrap().ends_with(&format!("{D}/events.jsonl")));
    assert_eq!(f.ids(&["ls", "--json", "-p", "alpha"]), [A, D, C]);

    let s = f.json(&["show", "--json", "dddd"]);
    assert_eq!(s["source"], "copilot");
    assert_eq!(s["prompts"], 1);
    assert_eq!(s["recap"], "Fixed the lexer.");
    assert_eq!(s["last_reply"], "Lexer fixed; copilot-only-needle.");
    assert!(f.ok(&["show", "dddd"]).contains("  source    copilot\n"));
}

#[test]
fn copilot_sessions_resume_with_copilot_and_refuse_a_reply() {
    let f = Fixture::new("copilot-resume");
    with_copilot(&f);
    let expected = format!("cd -- '{}' && copilot --resume='{D}'\n", f.work("alpha").display());
    assert_eq!(f.ok(&["resume", "--print", "dddd"]), expected);

    let o = f.run(&["resume", "dddd"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains(&format!("copilot --resume='{D}'")), "{}", stderr(&o));

    // Nothing may be launched for a reply: a stand-in claude would record it.
    let log = f.root.join("claude-args.log");
    let path = f.fake_claude(r#"echo called > "$FAKE_LOG""#);
    let o = f.cmd(&["reply", "dddd", "hi"]).env("PATH", &path).env("FAKE_LOG", &log).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("reply is Claude-only"), "{}", stderr(&o));
    assert!(!log.exists(), "claude was not run");

    let o = f.run(&["kill", "dddd"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("kill is Claude-only"), "{}", stderr(&o));
}

#[test]
fn copilot_sessions_are_searched_and_archived_like_the_rest() {
    let f = Fixture::new("copilot-search");
    with_copilot(&f);
    if Command::new("rg").arg("--version").output().is_ok() {
        assert_eq!(f.ids(&["find", "--json", "--text", "copilot-only-needle"]), [D]);
    }
    assert_eq!(f.ids(&["find", "--json", "lexer"]), [D]);

    assert!(f.ok(&["archive", "dddd"]).starts_with("archived  dddd4444"));
    assert_eq!(f.ids(&["ls", "--json"]), [A, B, C]);
    let saved = fs::read_to_string(f.root.join("claude/.sessio/archived.json")).unwrap();
    assert!(saved.contains(&format!("copilot/{D}")), "{saved}");
    assert!(f.ok(&["unarchive", "dddd"]).starts_with("unarchived"));
    assert_eq!(f.ids(&["ls", "--json"]), [A, D, B, C]);
}

#[test]
fn layout_show_prints_the_saved_windows_and_refuses_a_broken_file() {
    let f = Fixture::new("layout");
    let saved = f.root.join("claude/.sessio/layout.json");
    fs::create_dir_all(saved.parent().unwrap()).unwrap();
    let pane = |cwd: &str, session: Option<&str>| json!({"cwd": cwd, "session": session, "flags": ["--dangerously-skip-permissions"]});
    fs::write(
        &saved,
        json!({
            "version": 1, "saved_at": "2026-10-26 16:00",
            "windows": [{
                "frame": [0.0, 0.0, 800.0, 600.0], "selected_tab": 1,
                "tabs": [
                    {"panes": [pane("/w/alpha", Some(A))], "tree": null},
                    {"panes": [pane("/w/beta", Some(B)), pane("/w/gamma", None), pane("/w/delta", None)],
                     "tree": {"split": {"dir": "right", "ratio": 0.3, "a": {"leaf": 2},
                              "b": {"split": {"dir": "down", "ratio": 0.6, "a": {"leaf": 0}, "b": {"leaf": 1}}}}}}
                ]
            }]
        })
        .to_string(),
    )
    .unwrap();

    // The default file, the tree drawn as text in pane order, and the selected tab marked.
    let text = f.ok(&["layout", "show"]);
    assert_eq!(
        text,
        "saved 2026-10-26 16:00\nwindow 1\n  tab 1\n    alpha  claude aaaa1111\n  tab 2 (selected)\n    \
         side by side 30%\n      delta  shell\n      stacked 60%\n        beta  claude aaaa2222\n        gamma  shell\n"
    );
    // --json is the file, for scripts.
    let v: Value = serde_json::from_str(&f.ok(&["layout", "show", "--json", saved.to_str().unwrap()])).unwrap();
    assert_eq!(v["windows"][0]["tabs"][1]["panes"][0]["session"], B);

    // A tree that does not cover its panes would open the wrong sessions: refused.
    let broken = f.root.join("broken.json");
    fs::write(&broken, fs::read_to_string(&saved).unwrap().replace(r#"{"leaf":2}"#, r#"{"leaf":0}"#)).unwrap();
    let o = f.run(&["layout", "show", broken.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("does not match its panes"), "{}", stderr(&o));

    let o = f.run(&["layout", "show", f.root.join("missing.json").to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("can't read"));
}

#[test]
fn layout_needs_a_known_subcommand() {
    let f = Fixture::new("layout-usage");
    for (args, want) in [
        (&["layout"][..], "layout needs save, restore or show"),
        (&["layout", "load"][..], "unknown subcommand 'load'"),
        (&["layout", "save", "--json"][..], "--json goes with `layout show`"),
        (&["layout", "show", "a", "b"][..], "at most one file"),
    ] {
        let o = f.run(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(stderr(&o).contains(want), "{args:?}: {}", stderr(&o));
    }
}

#[test]
fn text_search_skips_what_claude_code_injects() {
    if Command::new("rg").arg("--version").output().is_err() {
        return; // ripgrep is optional
    }
    let f = Fixture::new("text-injected");
    let alpha = f.work("alpha");
    // A skill name in the listing every session carries, and a real mention in one prompt.
    let listing = json!({"type": "attachment", "attachment": {"type": "skill_listing", "content": "- zebra-skill: does things"}});
    f.transcript("dddd4444-0000-4000-8000-000000000004", &alpha, 30, &[
        listing.clone(),
        user("nothing to see", &alpha, "2026-09-01T11:00:00.000Z"),
    ]);
    f.transcript("dddd5555-0000-4000-8000-000000000005", &alpha, 40, &[
        listing,
        user("run the zebra-skill please", &alpha, "2026-09-01T11:00:00.000Z"),
    ]);
    assert_eq!(f.ids(&["find", "--json", "--text", "zebra-skill"]), ["dddd5555-0000-4000-8000-000000000005"]);
}

// ---------- pull / --host / digest ----------

const R1: &str = "eeee1111-0000-4000-8000-000000000011";
const R2: &str = "eeee2222-0000-4000-8000-000000000022";
const R_OLD: &str = "eeee3333-0000-4000-8000-000000000033";

fn iso_ago(secs: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::seconds(secs)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Another machine's `~/.claude` under `<root>/remote`, and a stand-in `ssh` that runs the remote
/// command there instead of on a host. rsync goes through it too, so the copy is a real rsync.
fn remote(f: &Fixture) -> (String, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let home = f.root.join("remote");
    let write = |id: &str, project: &str, age: u64, lines: &[Value]| {
        let dir = home.join(".claude/projects").join(project);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{id}.jsonl"));
        fs::write(&file, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let when = SystemTime::now() - Duration::from_secs(age);
        fs::File::options().write(true).open(&file).unwrap().set_modified(when).unwrap();
    };
    let gamma = Path::new("/office/gamma");
    write(R1, "-office-gamma", 600, &[
        json!({"type": "ai-title", "aiTitle": "Office work"}),
        user("an old question", gamma, &iso_ago(3 * 86_400)),
        user("fix the invoice export", gamma, &iso_ago(1_800)),
        json!({"type": "assistant", "timestamp": iso_ago(1_700), "message": {"content": [
            {"type": "tool_use", "name": "Edit", "input": {"file_path": "/office/gamma/src/export.rs"}},
        ]}}),
        assistant("Fixed.", &iso_ago(1_600)),
    ]);
    write(R2, "-office-delta", 900, &[user("look but touch nothing", Path::new("/office/delta"), &iso_ago(900))]);
    // Past the 14-day window, and a subagent transcript a level deeper: neither is copied.
    write(R_OLD, "-office-gamma", 30 * 86_400, &[user("ancient", gamma, &iso_ago(30 * 86_400))]);
    let nested = home.join(".claude/projects/-office-gamma").join(R1).join("subagents");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("agent-x.jsonl"), format!("{}\n", user("sub", gamma, &iso_ago(60)))).unwrap();

    let bin = f.root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let ssh = bin.join("ssh");
    fs::write(&ssh, "#!/bin/sh\n\
        while [ $# -gt 0 ]; do case \"$1\" in -o) shift 2;; -*) shift;; *) break;; esac; done\n\
        echo \"$1\" >> \"$FAKE_LOG\"; shift\n\
        cd \"$FAKE_REMOTE_HOME\" && exec sh -c \"$*\"\n").unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    (format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()), home)
}

fn has_rsync() -> bool {
    Command::new("rsync").arg("--version").output().is_ok_and(|o| o.status.success())
}

#[test]
fn pull_copies_another_machine_and_host_reads_only_that_copy() {
    if !has_rsync() {
        eprintln!("skipped: no rsync on PATH");
        return;
    }
    let f = Fixture::new("pull");
    let (path, home) = remote(&f);
    let log = f.root.join("ssh.log");
    let pull = |args: &[&str]| {
        f.cmd(args).env("PATH", &path).env("FAKE_LOG", &log).env("FAKE_REMOTE_HOME", &home).output().unwrap()
    };

    let o = pull(&["pull", "office"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("2 transcripts"), "{}", String::from_utf8_lossy(&o.stdout));
    assert!(fs::read_to_string(&log).unwrap().lines().all(|h| h == "office"));
    let copy = f.root.join("claude/.sessio/hosts/office");
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o700);
    }
    assert!(!copy.join("projects/-office-gamma").join(format!("{R_OLD}.jsonl")).exists());

    // The copy, and only the copy: this machine's sessions stay out, and nothing on this
    // machine (a git folder, a process) says anything about the other one's.
    let v = f.json(&["ls", "--host", "office", "--json"]);
    let ids: Vec<&str> = v.as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [R1, R2]);
    assert!(v.as_array().unwrap().iter().all(|s| s["host"] == "office" && s["running"].is_null()));
    assert_eq!(f.ids(&["ls", "--json"]), [A, B, C]);
    assert!(f.json(&["ls", "--json"])[0].get("host").is_none());
    assert!(f.ok(&["show", "eeee1", "--host", "office"]).contains("fix the invoice export"));

    let v = f.json(&["digest", "--host", "office", "--json"]);
    assert_eq!(v.as_array().unwrap().len(), 2);
    let r1 = v.as_array().unwrap().iter().find(|s| s["id"] == R1).unwrap();
    assert_eq!(r1["title"], "Office work");
    assert_eq!(r1["prompts"].as_array().unwrap().len(), 1);
    assert_eq!(r1["prompts"][0]["text"], "fix the invoice export");
    assert_eq!(r1["earlier_prompts"], 1);
    assert_eq!(r1["files"], json!(["/office/gamma/src/export.rs"]));
    let text = f.ok(&["digest", "--host", "office"]);
    assert!(text.starts_with("@office · since "), "{text}");
    assert!(text.contains("files  src/export.rs"), "{text}");
    assert!(text.contains("+ 1 earlier prompt\n"), "{text}");

    // The copy is 14 days deep, and a longer window says so instead of looking like a quiet week.
    assert!(!text.contains("only holds"), "{text}");
    let deep = f.ok(&["digest", "--host", "office", "--since", "3w"]);
    assert!(deep.contains("the copy only holds the last 14 days"), "{deep}");

    let hosts = f.json(&["pull", "--json"]);
    assert_eq!(hosts[0]["host"], "office");
    assert!(hosts[0]["at"].as_str().is_some_and(|t| t.ends_with('Z')), "{hosts}");
    assert_eq!(hosts[0]["days"], 14);
    assert!(f.ok(&["pull"]).starts_with("office  pulled just now · of the last 14 days"));
}

#[test]
fn host_is_read_only_and_must_have_been_pulled() {
    let f = Fixture::new("host-guard");
    let o = f.run(&["ls", "--host", "nowhere"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("run `sessions pull nowhere` first"), "{}", stderr(&o));
    for args in [
        &["resume", A, "--host", "x"][..],
        &["reply", A, "--host", "x", "hi"][..],
        &["archive", A, "--host", "x"][..],
        &["kill", A, "--host", "x"][..],
        &["ls", "--host", "../up"][..],
        &["pull", "../up"][..],
        &["pull", "a", "b"][..],
        &["digest", "--since", "1y"][..],
    ] {
        assert_eq!(f.run(args).status.code(), Some(2), "{args:?}: {}", stderr(&f.run(args)));
    }
}

#[test]
fn digest_shows_what_was_typed_in_the_window() {
    let f = Fixture::new("digest");
    // The fixture's prompts are from 2026-09-01.
    let text = f.ok(&["digest", "--since", "1h"]);
    assert!(text.contains("nothing typed or written in that window"), "{text}");
    let v = f.json(&["digest", "--since", "1000w", "--json", "-p", "alpha"]);
    let ids: Vec<&str> = v.as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [A, C]);
    let texts: Vec<&str> = v[1]["prompts"].as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["first\n  question", "and a follow-up nobody answered"]);
}
