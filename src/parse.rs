//! Transcript parsing. Ports `head()` and `tail()` from bin/sessio.mjs:72-174.
//!
//! Both walk the JSONL line by line with a cheap `contains` prefilter before paying for
//! `serde_json`, exactly like the gated `string.includes` in the JS — that gating is what keeps
//! multi-megabyte tool-result lines from being parsed at all.

use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::discover::Source;
use crate::safety::{js_trim, sanitize, valid_path};

/// Read at least this many lines before an early exit is allowed (JS: `n >= 400`).
const MIN_LINES: usize = 400;
/// Bytes of the file end scanned by `tail()`.
pub(crate) const TAIL_WINDOW: u64 = 65536;

#[derive(Debug, Default, Clone)]
pub struct Head {
    pub model: Option<String>,
    pub helper_via: Option<&'static str>,
    pub first: Option<String>,
    pub first_ts: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub custom: Option<String>,
    pub ai: Option<String>,
}

/// Why a session counts as "open".
///
/// A discriminant rather than a string, because the JS compared the *rendered label* against a
/// different literal than the one it wrote — which silently disabled the 3-day decay for the
/// whole life of the feature. A variant cannot drift from its own label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenReason {
    /// You typed something and Claude never answered.
    Unanswered,
    /// Claude's away-recap says the next move is yours.
    Recap,
    /// Claude ended on a question or proposal you didn't answer.
    CallToAction,
    /// The session's folder has uncommitted changes.
    GitWip,
}

impl OpenReason {
    pub fn label(self) -> &'static str {
        match self {
            OpenReason::Unanswered => "your prompt got no reply",
            OpenReason::Recap => "recap says your move",
            OpenReason::CallToAction => "Claude asked / proposed next",
            OpenReason::GitWip => "uncommitted changes",
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Tail {
    pub model: Option<String>,
    /// Codex messages and usage from the bounded tail, until the full preview lands.
    pub rollout: Option<Box<Detail>>,
    pub custom: Option<String>,
    pub open: bool,
    pub reason: Option<OpenReason>,
    pub recap: Option<String>,
    pub recap_ts: Option<String>,
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub(crate) fn model_label(value: &Value) -> Option<String> {
    let s = value.as_str()?.trim();
    (!s.is_empty() && s != "<synthetic>" && s.len() <= 128 && !s.chars().any(char::is_control))
        .then(|| s.to_owned())
}

fn claude_model(o: &Value) -> Option<String> {
    if o["type"] == "assistant" && o["isMeta"] != true && o["isSidechain"] != true {
        model_label(&o["message"]["model"])
    } else {
        None
    }
}

fn assistant_reply(o: &Value) -> Option<String> {
    if str_field(o, "type") != Some("assistant") || o["isMeta"] == true || o["isSidechain"] == true
    {
        return None;
    }
    let text = o["message"]["content"]
        .as_array()?
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let text = sanitize(&text);
    let text = js_trim(&text);
    (!text.is_empty()).then(|| text.into())
}

/// Claude writes an away-recap when you leave a session: `{type: "system", subtype:
/// "away_summary"}` with a goal / state / whose-move paragraph in `content`. Returns it with the
/// trailing UI hint stripped, which is noise in a preview.
fn away_recap(o: &Value) -> Option<String> {
    if str_field(o, "type") != Some("system") || str_field(o, "subtype") != Some("away_summary") {
        return None;
    }
    let raw = sanitize(o.get("content").and_then(Value::as_str)?);
    let trimmed = raw.trim_end();
    let body = trimmed
        .strip_suffix("(disable recaps in /config)")
        .unwrap_or(trimmed);
    let text = js_trim(body);
    (!text.is_empty()).then(|| text.to_string())
}

/// A recap *states* who owes the next move, where `cta` only pattern-matches a question mark.
pub fn recap_says_your_move(recap: &str) -> bool {
    recap.to_lowercase().contains("next action is yours")
}

/// Which `promptSource` values count as something a human actually asked.
///
/// Gating on "typed" alone hid every background session: the task panel records its prompt as
/// "queued", and a session with no first prompt is dropped from the list entirely. "system" is
/// the one source that is not the user speaking.
fn is_human_prompt(o: &Value) -> bool {
    matches!(
        str_field(o, "promptSource"),
        Some("typed" | "queued" | "suggestion_accepted")
    )
}

/// Light head read for the list: first typed prompt, cwd, branch, and any early title.
/// Stops once 400 lines are in and first+cwd are known, so giant transcripts aren't fully read.
pub fn head(path: &Path) -> Head {
    let mut h = Head::default();
    let Ok(file) = File::open(path) else {
        return h;
    };
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut buf = Vec::with_capacity(8192);
    let mut n = 0usize;

    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = line_str(&buf);
        n += 1;

        if h.model.is_none()
            && line.contains("\"type\":\"assistant\"")
            && line.contains("\"model\"")
        {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if let Some(model) = claude_model(&o) {
                    h.model = Some(model);
                }
            }
        }
        // NB: an else-if chain in the JS — a title line is never also checked for a prompt.
        if line.contains("-title\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                match str_field(&o, "type") {
                    Some("custom-title") => {
                        if let Some(t) = str_field(&o, "customTitle").filter(|t| !t.is_empty()) {
                            h.custom = Some(sanitize(t)); // last one wins
                        }
                    }
                    Some("ai-title") if h.ai.is_none() => {
                        if let Some(t) = str_field(&o, "aiTitle").filter(|t| !t.is_empty()) {
                            h.ai = Some(sanitize(t)); // first one wins
                        }
                    }
                    _ => {}
                }
            }
        } else if line.contains("\"promptSource\":\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if str_field(&o, "type") == Some("user") && is_human_prompt(&o) {
                    if let Some(msg) = o.get("message").filter(|m| !m.is_null()) {
                        // Only a *string* content counts; array content is tool output.
                        let text = msg
                            .get("content")
                            .and_then(Value::as_str)
                            .map(sanitize)
                            .unwrap_or_default();
                        // `startsWith` is checked on the untrimmed text, as in the JS.
                        if !js_trim(&text).is_empty() && !text.starts_with('<') {
                            if h.first.is_none() {
                                h.first = Some(js_trim(&text).to_string());
                                h.first_ts = str_field(&o, "timestamp").map(str::to_string);
                            }
                            if h.cwd.is_none() {
                                if let Some(c) = str_field(&o, "cwd").filter(|c| !c.is_empty()) {
                                    h.cwd = valid_path(c);
                                }
                            }
                            if h.branch.is_none() {
                                if let Some(b) = str_field(&o, "gitBranch").filter(|b| !b.is_empty())
                                {
                                    h.branch = Some(sanitize(b));
                                }
                            }
                        }
                    }
                }
            }
        } else if h.cwd.is_none() && line.contains("\"cwd\":\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if let Some(c) = str_field(&o, "cwd").filter(|c| !c.is_empty()) {
                    h.cwd = valid_path(c);
                }
            }
        }

        if n >= MIN_LINES && h.first.is_some() && h.cwd.is_some() {
            break;
        }
    }
    h
}

/// Cheap tail read (last ~64KB) for the latest rename and whether the session is "open".
pub fn tail(path: &Path) -> Tail {
    let mut t = Tail::default();
    let Ok(mut file) = File::open(path) else {
        return t;
    };
    let Ok(meta) = file.metadata() else {
        return t;
    };
    let start = meta.len().saturating_sub(TAIL_WINDOW);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return t;
    }
    let mut raw = Vec::with_capacity(TAIL_WINDOW as usize);
    if file.take(TAIL_WINDOW).read_to_end(&mut raw).is_err() {
        return t;
    }

    let mut reply: Option<String> = None;
    let mut reply_ts: Option<String> = None;
    let mut user_ts: Option<String> = None;

    // The first line of a mid-file window is usually a fragment; it simply fails to parse and is
    // skipped, matching the JS try/catch.
    for chunk in raw.split(|b| *b == b'\n') {
        let line = line_str(chunk);
        if line.contains("\"customTitle\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if str_field(&o, "type") == Some("custom-title") {
                    if let Some(title) = str_field(&o, "customTitle").filter(|t| !t.is_empty()) {
                        t.custom = Some(sanitize(title));
                    }
                    continue;
                }
            }
        }
        if line.contains("\"away_summary\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if let Some(text) = away_recap(&o) {
                    t.recap = Some(text); // the last one in the window wins
                    if let Some(ts) = str_field(&o, "timestamp") {
                        t.recap_ts = Some(ts.to_string());
                    }
                }
            }
        } else if line.contains("\"type\":\"assistant\"")
            && (line.contains("\"model\"") || line.contains("\"type\":\"text\""))
        {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if let Some(model) = claude_model(&o) {
                    t.model = Some(model);
                }
                if str_field(&o, "type") == Some("assistant") {
                    if let Some(blocks) = o
                        .get("message")
                        .and_then(|m| m.get("content"))
                        .and_then(Value::as_array)
                    {
                        let joined = blocks
                            .iter()
                            .filter(|b| str_field(b, "type") == Some("text"))
                            .map(|b| str_field(b, "text").unwrap_or(""))
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        let text = sanitize(&joined);
                        if !js_trim(&text).is_empty() {
                            reply = Some(js_trim(&text).to_string());
                            if let Some(ts) = str_field(&o, "timestamp") {
                                reply_ts = Some(ts.to_string());
                            }
                        }
                    }
                }
            }
        } else if line.contains("\"promptSource\":\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                let text = o
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_str)
                    .map(sanitize)
                    .unwrap_or_default();
                if str_field(&o, "type") == Some("user")
                    && is_human_prompt(&o)
                    && !js_trim(&text).is_empty()
                    && !text.starts_with('<')
                {
                    if let Some(ts) = str_field(&o, "timestamp") {
                        user_ts = Some(ts.to_string());
                    }
                }
            }
        }
    }

    // JS: `T(x) = x ? new Date(x).getTime() : 0`, and an unparseable date yields NaN, which makes
    // every comparison false. `None` from `parse_iso_ms` models exactly that.
    let unanswered = match &user_ts {
        Some(u) => {
            let tr = reply_ts.as_deref().and_then(parse_iso_ms).unwrap_or(0);
            matches!(parse_iso_ms(u), Some(tu) if tu > tr)
        }
        None => false,
    };
    // A recap that predates Claude's last reply has been overtaken by it, so it only counts when
    // it is at least as new. `T(null) = 0` and an unparseable stamp yields NaN (all comparisons
    // false), exactly as in the JS.
    let tr = reply_ts.as_deref().and_then(parse_iso_ms).unwrap_or(0);
    let recap_is_current = match &t.recap_ts {
        Some(rt) => matches!(parse_iso_ms(rt), Some(x) if x >= tr),
        None => tr == 0,
    };
    let recap_open = t
        .recap
        .as_deref()
        .is_some_and(recap_says_your_move)
        && recap_is_current;

    if unanswered {
        t.open = true;
        t.reason = Some(OpenReason::Unanswered);
    } else if recap_open {
        t.open = true;
        t.reason = Some(OpenReason::Recap);
    } else if let Some(r) = &reply {
        if crate::cta::looks_like_call_to_action(r) {
            t.open = true;
            t.reason = Some(OpenReason::CallToAction);
        }
    }
    t
}

/// First CLI window, and the entire budget for each tick of `^t`.
pub const FOLLOW_WINDOW: u64 = 256 * 1024;
pub const CLI_TAIL_CAP: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    You,
    Assistant,
    /// Consecutive tool calls, by name only.
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Entry {
    #[serde(rename = "kind")]
    pub who: Who,
    pub at: Option<String>,
    pub text: String,
}

#[derive(serde::Serialize)]
pub struct ConversationTail {
    pub truncated: bool,
    pub entries: Vec<Entry>,
}

#[derive(Default)]
struct ToolRun {
    names: Vec<(String, usize)>,
    earliest: Option<(chrono::DateTime<chrono::FixedOffset>, String)>,
}

impl ToolRun {
    fn add(&mut self, name: String, at: Option<(chrono::DateTime<chrono::FixedOffset>, &str)>) {
        if let Some((time, raw)) = at {
            if self
                .earliest
                .as_ref()
                .is_none_or(|(first, _)| time <= *first)
            {
                self.earliest = Some((time, raw.into()));
            }
        }
        match self.names.last_mut() {
            Some((last, count)) if *last == name => *count += 1,
            _ => self.names.push((name, 1)),
        }
    }

    fn take(&mut self) -> Option<Entry> {
        if self.names.is_empty() {
            return None;
        }
        let text = self
            .names
            .drain(..)
            .rev()
            .map(|(name, count)| {
                if count == 1 {
                    name
                } else {
                    format!("{name} ×{count}")
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        Some(Entry {
            who: Who::Tool,
            at: self.earliest.take().map(|(_, raw)| raw),
            text,
        })
    }
}

/// A positive prefilter for native JSONL, not a classifier: a token inside unrelated data
/// may pass, but only the parsed event can emit an entry. Match bytes without decoding output.
fn tail_candidates(source: Source) -> &'static regex::bytes::Regex {
    use regex::bytes::Regex;
    use std::sync::OnceLock;
    static CLAUDE: OnceLock<Regex> = OnceLock::new();
    static COPILOT: OnceLock<Regex> = OnceLock::new();
    static CODEX: OnceLock<Regex> = OnceLock::new();
    let (cache, pattern) = match source {
        Source::Claude => (
            &CLAUDE,
            r#""(?:assistant|typed|queued|suggestion_accepted)""#,
        ),
        Source::Copilot => (
            &COPILOT,
            r#""(?:user\.message|assistant\.message|tool\.execution_start)""#,
        ),
        Source::Codex => (
            &CODEX,
            r#""(?:input_text|output_text|function_call|custom_tool_call)""#,
        ),
        Source::Agy => unreachable!("agy has no JSONL transcript"),
    };
    cache.get_or_init(|| Regex::new(pattern).expect("constant tail pattern"))
}

/// Inspect only bytes appended since a dashboard visit (or the previous refresh).
/// Stop at the first new answer: even gigabytes of tool output after it are irrelevant.
/// Otherwise return the complete-record boundary for the next refresh.
pub(crate) fn appended_replies(
    source: Source,
    path: &Path,
    from: u64,
    end: u64,
) -> std::io::Result<(u64, u64)> {
    if source == Source::Agy {
        return Err(std::io::Error::other(crate::agy::SUMMARY_ONLY));
    }
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(from))?;
    let mut reader = BufReader::new(f.take(end - from));
    let mut line = Vec::new();
    let mut cursor = from;
    static CANDIDATE: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    let candidate = CANDIDATE
        .get_or_init(|| regex::bytes::Regex::new(r#""(?:assistant|assistant\.message)""#).unwrap());
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        // A writer can be halfway through its final record; revisit those bytes next time.
        if !line.ends_with(b"\n") && serde_json::from_slice::<serde::de::IgnoredAny>(&line).is_err()
        {
            break;
        }
        cursor += line.len() as u64;
        if !candidate.is_match(&line) {
            continue;
        }
        let Ok(o) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let assistant = match source {
            Source::Claude => assistant_reply(&o).is_some(),
            Source::Copilot => crate::copilot::assistant_reply(&o).is_some(),
            Source::Codex => matches!(crate::codex::tail_entry(&o), Some((Who::Assistant, _))),
            Source::Agy => false,
        };
        if assistant {
            return Ok((cursor, cursor));
        }
    }
    Ok((cursor, 0))
}

/// Read from one observed EOF, even if the writer appends. Each expansion reads only the
/// older prefix. The extra look-behind byte distinguishes a line boundary from a cut record.
pub fn conversation_tail(
    source: Source,
    path: &Path,
    max_bytes: u64,
    max_entries: usize,
) -> std::io::Result<ConversationTail> {
    if source == Source::Agy {
        return Err(std::io::Error::other(crate::agy::SUMMARY_ONLY));
    }
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    read_tail_snapshot(file, len, source, max_bytes, max_entries)
}

fn read_tail_snapshot(
    mut file: impl Read + Seek,
    len: u64,
    source: Source,
    max_bytes: u64,
    max_entries: usize,
) -> std::io::Result<ConversationTail> {
    let mut right = len;
    let mut width = FOLLOW_WINDOW.min(max_bytes);
    let mut buf = Vec::new();
    let mut entries = Vec::new();
    let mut tools = ToolRun::default();
    let candidates = tail_candidates(source);
    let truncated = 'grow: loop {
        let start = len.saturating_sub(width);
        let from = start.saturating_sub(1);
        let extra = (right - from) as usize;
        let carry = buf.len();
        buf.resize(extra + carry, 0);
        buf.copy_within(..carry, extra);
        file.seek(SeekFrom::Start(from))?;
        file.read_exact(&mut buf[..extra])?;

        // Keep the cut first record for the next window; consume whole lines only once.
        let cut = if start == 0 {
            0
        } else {
            buf.iter()
                .position(|&b| b == b'\n')
                .map_or(buf.len(), |i| i + 1)
        };
        for line in buf[cut..].rsplit(|&b| b == b'\n') {
            if !candidates.is_match(line) {
                continue;
            }
            let Ok(o) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let at = str_field(&o, "timestamp")
                .filter(|s| s.len() <= 64 && !s.chars().any(char::is_control))
                .and_then(|s| {
                    chrono::DateTime::parse_from_rfc3339(s)
                        .ok()
                        .map(|time| (time, s))
                });
            let mut push = |who, text: String| {
                if entries.len() == max_entries {
                    return;
                }
                if who == Who::Tool {
                    tools.add(text, at);
                } else {
                    entries.extend(tools.take());
                    if entries.len() < max_entries {
                        entries.push(Entry {
                            who,
                            at: at.map(|(_, raw)| raw.into()),
                            text,
                        });
                    }
                }
            };
            match source {
                Source::Claude => claude_entries_rev(&o, push),
                Source::Copilot => {
                    if let Some((who, text)) = crate::copilot::tail_entry(&o) {
                        push(who, text);
                    }
                }
                Source::Codex => {
                    if let Some((who, text)) = crate::codex::tail_entry(&o) {
                        push(who, text);
                    }
                }
                Source::Agy => unreachable!("agy has no JSONL transcript"),
            }
            if entries.len() == max_entries {
                break 'grow false;
            }
        }
        if start == 0 || width == max_bytes {
            entries.extend(tools.take());
            break start > 0 && entries.len() < max_entries;
        }
        buf.truncate(cut);
        right = from;
        width = width.saturating_mul(2).min(max_bytes);
    };
    entries.reverse();
    Ok(ConversationTail { truncated, entries })
}

fn claude_entries_rev(o: &Value, mut push: impl FnMut(Who, String)) {
    if o["isMeta"] == true {
        return;
    }
    let content = &o["message"]["content"];
    match str_field(o, "type") {
        Some("user") if is_human_prompt(o) => {
            if let Some(s) = content.as_str() {
                let text = sanitize(s);
                let text = js_trim(&text);
                if !text.is_empty() && !text.starts_with('<') {
                    push(Who::You, text.into());
                }
            }
        }
        Some("assistant") => {
            let Some(blocks) = content.as_array() else {
                return;
            };
            for group in blocks.chunk_by(|a, b| a["type"] == b["type"]).rev() {
                match str_field(&group[0], "type") {
                    Some("text") => {
                        let parts: Vec<_> =
                            group.iter().filter_map(|b| str_field(b, "text")).collect();
                        let text = sanitize(&parts.join("\n\n"));
                        if !js_trim(&text).is_empty() {
                            push(Who::Assistant, js_trim(&text).into());
                        }
                    }
                    Some("tool_use") => {
                        for name in group.iter().rev().filter_map(|b| str_field(b, "name")) {
                            let name = sanitize(name);
                            if !js_trim(&name).is_empty() {
                                push(Who::Tool, js_trim(&name).into());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

pub fn follow_tail(path: &Path, max_bytes: u64, max_entries: usize) -> Vec<Entry> {
    conversation_tail(Source::Claude, path, max_bytes, max_entries)
        .map(|t| t.entries)
        .unwrap_or_default()
}

/// Decode a raw line as UTF-8 (lossy, matching Node's stream decoding) and drop a trailing CR.
pub(crate) fn line_str(bytes: &[u8]) -> String {
    let mut s = String::from_utf8_lossy(bytes).into_owned();
    if s.ends_with('\n') {
        s.pop();
    }
    if s.ends_with('\r') {
        s.pop();
    }
    s
}

/// Epoch milliseconds from an ISO-8601 UTC timestamp (`2026-08-05T16:09:02.072Z`) — the only
/// shape Claude writes. Anything else returns `None`, which reproduces JS `NaN` comparison
/// semantics rather than guessing at an offset.
pub fn parse_iso_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || !s.ends_with('Z') {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let millis = if b[19] == b'.' {
        let frac: String = s[20..s.len() - 1].chars().take(3).collect();
        format!("{frac:0<3}").parse::<i64>().ok()?
    } else {
        0
    };
    Some(days_from_civil(y, mo, d) * 86_400_000 + h * 3_600_000 + mi * 60_000 + sec * 1000 + millis)
}

/// Howard Hinnant's civil-date algorithm: days since 1970-01-01.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_timestamps() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00.000Z"), Some(0));
        // Cross-checked against Date.parse in node.
        assert_eq!(parse_iso_ms("2026-08-05T16:09:02.072Z"), Some(1785946142072));
        assert_eq!(parse_iso_ms("2026-08-05T16:09:02Z"), Some(1785946142000));
    }

    #[test]
    fn rejects_shapes_we_do_not_model() {
        assert_eq!(parse_iso_ms(""), None);
        assert_eq!(parse_iso_ms("2026-08-05T16:09:02+02:00"), None);
        assert_eq!(parse_iso_ms("not a date"), None);
    }

    #[test]
    fn strips_crlf() {
        assert_eq!(line_str(b"hello\r\n"), "hello");
        assert_eq!(line_str(b"hello\n"), "hello");
        assert_eq!(line_str(b"hello"), "hello");
    }

    #[test]
    fn away_recap_is_extracted_without_the_config_hint() {
        let line = serde_json::json!({
            "type": "system",
            "subtype": "away_summary",
            "content": "Goal was X; that's done. Next action is yours: ship it. (disable recaps in /config)",
        });
        let got = away_recap(&line).expect("recap");
        assert_eq!(got, "Goal was X; that's done. Next action is yours: ship it.");
    }

    #[test]
    fn other_system_entries_are_not_recaps() {
        for v in [
            serde_json::json!({"type": "system", "subtype": "hook", "content": "nope"}),
            serde_json::json!({"type": "assistant", "subtype": "away_summary", "content": "nope"}),
            serde_json::json!({"type": "system", "subtype": "away_summary", "content": "   "}),
        ] {
            assert!(away_recap(&v).is_none(), "{v}");
        }
    }

    #[test]
    fn recap_flags_a_session_only_when_the_move_is_yours() {
        assert!(recap_says_your_move("... Next action is yours: email HR."));
        assert!(recap_says_your_move("NEXT ACTION IS YOURS - do the thing"));
        assert!(!recap_says_your_move("Goal was X; done, nothing pending."));
    }

    /// A synthetic transcript in the temp dir; never anything under `~/.claude`.
    fn transcript(name: &str, lines: &[serde_json::Value]) -> std::path::PathBuf {
        let path = std::env::temp_dir()
            .join(format!("sessio-follow-{}-{name}.jsonl", std::process::id()));
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn a_title_that_names_an_event_is_still_a_title_in_both_reads() {
        let line = serde_json::json!({"type":"custom-title","customTitle":"away_summary"});
        let path = transcript("title-not-recap", &[line]);
        let (listed, opened) = (tail(&path), detail(&path));
        std::fs::remove_file(path).unwrap();
        assert_eq!(listed.custom.as_deref(), Some("away_summary"));
        assert_eq!(opened.custom, listed.custom);
    }

    fn prompt(text: &str) -> serde_json::Value {
        serde_json::json!({"type": "user", "promptSource": "typed", "message": {"content": text}})
    }

    fn said(text: &str) -> serde_json::Value {
        serde_json::json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})
    }

    #[test]
    fn a_partial_reply_is_not_acknowledged_or_skipped_on_refresh() {
        let path = transcript("split-reply", &[prompt("sample")]);
        let before = std::fs::metadata(&path).unwrap().len();
        let line = said("sample answer").to_string();
        let write = |bytes: &[u8]| {
            use std::io::Write;
            std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(bytes)
                .unwrap();
        };
        write(&line.as_bytes()[..line.len() - 1]);
        let end = || std::fs::metadata(&path).unwrap().len();
        assert_eq!(detail(&path).read_through, Some(0));
        assert_eq!(
            appended_replies(Source::Claude, &path, before, end()).unwrap(),
            (before, 0)
        );
        write(b"}");
        let answer = end();
        assert_eq!(detail(&path).read_through, Some(answer));
        assert_eq!(
            appended_replies(Source::Claude, &path, before, answer).unwrap(),
            (answer, answer)
        );
        write(b"\n");
        write(tool("Read").to_string().as_bytes());
        assert_eq!(detail(&path).read_through, Some(answer + 1));
        assert_eq!(
            appended_replies(Source::Claude, &path, answer, end()).unwrap(),
            (end(), 0)
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_cut_message_is_reassembled_without_reading_past_the_observed_eof() {
        let text = "sample".repeat(100_000);
        let mut bytes = format!("{}\n{}\n", prompt(&text), said("original end")).into_bytes();
        let end = bytes.len() as u64;
        bytes.extend(format!("{}\n", said("appended after the length check")).bytes());
        let snapshot = read_tail_snapshot(
            std::io::Cursor::new(bytes),
            end,
            Source::Claude,
            CLI_TAIL_CAP,
            usize::MAX,
        )
        .unwrap();
        assert!(!snapshot.truncated);
        let texts: Vec<_> = snapshot.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, [text.as_str(), "original end"]);
    }

    #[test]
    fn ordinary_tool_results_do_not_enter_the_tail_json_parser() {
        for (source, output) in [
            (
                Source::Claude,
                r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"sample"}]}}"#,
            ),
            (
                Source::Copilot,
                r#"{"type":"tool.execution_complete","data":{"result":"sample"}}"#,
            ),
            (
                Source::Codex,
                r#"{"type":"response_item","payload":{"type":"function_call_output","output":"sample"}}"#,
            ),
        ] {
            assert!(
                !tail_candidates(source).is_match(output.as_bytes()),
                "{source:?}"
            );
        }
    }

    fn tool(name: &str) -> serde_json::Value {
        serde_json::json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "name": name, "input": {"command": "ls"}}
        ]}})
    }

    #[test]
    fn follow_tail_lists_what_was_said_in_order() {
        let path = transcript("order", &[
            prompt("fix the limiter"),
            tool("Read"),
            serde_json::json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "content": "a huge tool result"}
            ]}}),
            said("Done — it was off by one."),
            prompt("<command-name>/clear</command-name>"),
        ]);
        let got = follow_tail(&path, FOLLOW_WINDOW, 10);
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            got,
            vec![
                Entry {
                    who: Who::You,
                    at: None,
                    text: "fix the limiter".into()
                },
                Entry {
                    who: Who::Tool,
                    at: None,
                    text: "Read".into()
                },
                Entry {
                    who: Who::Assistant,
                    at: None,
                    text: "Done — it was off by one.".into()
                },
            ],
            "tool results and command echoes are not things anyone said"
        );
    }

    #[test]
    fn follow_tail_keeps_only_the_newest_entries() {
        let lines: Vec<_> = (0..20).map(|n| prompt(&format!("prompt {n}"))).collect();
        let path = transcript("cap", &lines);
        let got = follow_tail(&path, FOLLOW_WINDOW, 3);
        let _ = std::fs::remove_file(&path);
        let texts: Vec<_> = got.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["prompt 17", "prompt 18", "prompt 19"]);
    }

    #[test]
    fn follow_tail_reads_a_bounded_window_and_drops_the_cut_line() {
        // A long first line holding the same markers a prompt has, so a fragment of it gets past
        // the cheap prefilter: whatever the cut, it must not surface as an entry.
        let padded = serde_json::json!({
            "type": "user", "promptSource": "typed", "message": {"content": "x".repeat(4000)},
        });
        let last = said("the end");
        let path = transcript("window", &[padded, last.clone()]);
        let len = std::fs::metadata(&path).unwrap().len();
        let last_len = format!("{last}\n").len() as u64;
        let only_last = vec![Entry {
            who: Who::Assistant,
            at: None,
            text: "the end".into(),
        }];

        // Cut anywhere inside the long line: only the whole line after it is read.
        for extra in [1, 7, 100, 3999] {
            assert_eq!(follow_tail(&path, last_len + extra, 10), only_last, "cut {extra} in");
        }
        // Cut exactly on the boundary: the last line is whole, and kept.
        assert_eq!(follow_tail(&path, last_len, 10), only_last, "cut on the boundary");
        // A window inside the last line: nothing whole fits, so nothing rather than junk.
        assert!(follow_tail(&path, 16, 10).is_empty());
        // Everything fits: both lines are whole and read normally.
        assert_eq!(follow_tail(&path, len, 10).len(), 2);
        assert_eq!(follow_tail(&path, len * 2, 10).len(), 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn follow_tail_of_a_missing_file_is_empty() {
        assert!(follow_tail(Path::new("/nonexistent/sessio/x.jsonl"), FOLLOW_WINDOW, 5).is_empty());
    }
}

/// Full read for the DETAIL panel of the highlighted session only (lazy). Port of `detail()`
/// at bin/sessio.mjs:92-146.
///
/// Two deliberate inconsistencies with `head()` are preserved because the JS has them:
/// `ai` is last-wins here but first-wins in `head()`, and `reply_ts` is *cleared* when a later
/// reply carries no timestamp, where `tail()` keeps the previous value.
#[derive(Debug, Default, Clone)]
pub struct Detail {
    pub model: Option<String>,
    /// End of the reply rendered from this snapshot. Zero means a successful read without
    /// a reply; an unreadable transcript has no cursor. Metadata alone never advances it.
    pub read_through: Option<u64>,
    pub cwd: Option<String>,
    pub first: Option<String>,
    pub last: Option<String>,
    pub first_ts: Option<String>,
    pub last_ts: Option<String>,
    pub count: usize,
    pub custom: Option<String>,
    pub ai: Option<String>,
    pub branch: Option<String>,
    pub summary: Option<String>,
    pub summary_ts: Option<String>,
    pub reply: Option<String>,
    pub reply_ts: Option<String>,
    pub recap: Option<String>,
    pub recap_ts: Option<String>,
    /// Token totals across the session's API calls; `None` when no line carried usage data.
    pub tokens: Option<Usage>,
}

/// Summed `message.usage` of a session's assistant turns. Tokens only — no prices.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    /// `cache_creation_input_tokens`
    pub cache_write: u64,
    /// `cache_read_input_tokens`
    pub cache_read: u64,
}

impl Usage {
    fn add(&mut self, u: &Value) {
        let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        self.input += n("input_tokens");
        self.output += n("output_tokens");
        self.cache_write += n("cache_creation_input_tokens");
        self.cache_read += n("cache_read_input_tokens");
    }
}

pub fn detail(path: &Path) -> Detail {
    let mut d = Detail::default();
    let Ok(file) = File::open(path) else {
        return d;
    };
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut buf = Vec::with_capacity(8192);
    // Claude Code writes one line per content block of a single API response, each repeating
    // the same `message.id` and the same `usage` object, so usage is counted once per id.
    let mut counted: HashSet<String> = HashSet::new();
    let mut end = 0;

    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => {
                d.read_through.get_or_insert(0);
                break;
            }
            Err(_) => break,
            Ok(_) => {}
        }
        end += buf.len() as u64;
        let line = line_str(&buf);

        // Parsed here when the line carries usage, and reused by the reply branch below.
        let mut assistant: Option<Value> = None;
        if line.contains("\"type\":\"assistant\"")
            && (line.contains("\"usage\"") || line.contains("\"model\""))
        {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if let Some(model) = claude_model(&o) {
                    d.model = Some(model);
                }
                if str_field(&o, "type") == Some("assistant") {
                    let msg = o.get("message");
                    if let Some(u) = msg.and_then(|m| m.get("usage")).filter(|u| u.is_object()) {
                        // A line without an id cannot be a repeat we know of, so it counts.
                        let fresh = match msg.and_then(|m| str_field(m, "id")) {
                            Some(id) => counted.insert(id.to_string()),
                            None => true,
                        };
                        let total = d.tokens.get_or_insert_with(Usage::default);
                        if fresh {
                            total.add(u);
                        }
                    }
                }
                assistant = Some(o);
            }
        }

        if line.contains("\"away_summary\"") {
            // Claude's away-recap; the last one in the file wins.
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if let Some(text) = away_recap(&o) {
                    d.recap = Some(text);
                    d.recap_ts = str_field(&o, "timestamp").map(str::to_string);
                    continue;
                }
            }
        }

        if line.contains("-title\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                match str_field(&o, "type") {
                    Some("custom-title") => {
                        if let Some(t) = str_field(&o, "customTitle").filter(|t| !t.is_empty()) {
                            d.custom = Some(sanitize(t));
                        }
                    }
                    Some("ai-title") => {
                        if let Some(t) = str_field(&o, "aiTitle").filter(|t| !t.is_empty()) {
                            d.ai = Some(sanitize(t)); // last wins, unlike head()
                        }
                    }
                    _ => {}
                }
            }
        }

        // Auto-compact recap; keep the latest and strip the boilerplate preamble.
        if line.contains("\"isCompactSummary\":true") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                // Exact field, not a mention of the word somewhere in the payload.
                if o.get("isCompactSummary") == Some(&Value::Bool(true)) {
                    let content = o.get("message").and_then(|m| m.get("content"));
                    let t = match content {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Array(a)) => a
                            .iter()
                            .map(|x| str_field(x, "text").unwrap_or(""))
                            .collect::<Vec<_>>()
                            .join("\n\n"),
                        _ => String::new(),
                    };
                    if !t.is_empty() {
                        let body = match t.find("Summary:") {
                            Some(i) => &t[i + 8..],
                            None => &t[..],
                        };
                        d.summary = Some(js_trim(&sanitize(body)).to_string());
                        d.summary_ts = str_field(&o, "timestamp").map(str::to_string);
                    }
                }
            }
            continue;
        }

        if line.contains("\"assistant\"") && line.contains("\"text\"") {
            if let Some(o) = assistant.or_else(|| serde_json::from_str::<Value>(&line).ok()) {
                if str_field(&o, "type") == Some("assistant") {
                    if let Some(text) = assistant_reply(&o) {
                        d.reply = Some(text);
                        d.read_through = Some(end);
                        d.reply_ts = str_field(&o, "timestamp").map(str::to_string);
                    }
                    if d.cwd.is_none() {
                        if let Some(c) = str_field(&o, "cwd").filter(|c| !c.is_empty()) {
                            d.cwd = valid_path(c);
                        }
                    }
                    continue;
                }
            }
        }

        if line.contains("\"promptSource\":\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if str_field(&o, "type") == Some("user") && is_human_prompt(&o) {
                    if let Some(msg) = o.get("message").filter(|m| !m.is_null()) {
                        let text = msg
                            .get("content")
                            .and_then(Value::as_str)
                            .map(sanitize)
                            .unwrap_or_default();
                        if !js_trim(&text).is_empty() && !text.starts_with('<') {
                            d.count += 1;
                            if d.first.is_none() {
                                d.first = Some(js_trim(&text).to_string());
                                d.first_ts = str_field(&o, "timestamp").map(str::to_string);
                            }
                            d.last = Some(js_trim(&text).to_string());
                            d.last_ts = str_field(&o, "timestamp").map(str::to_string);
                            if d.cwd.is_none() {
                                if let Some(c) = str_field(&o, "cwd").filter(|c| !c.is_empty()) {
                                    d.cwd = valid_path(c);
                                }
                            }
                            if d.branch.is_none() {
                                if let Some(b) =
                                    str_field(&o, "gitBranch").filter(|b| !b.is_empty())
                                {
                                    d.branch = Some(sanitize(b));
                                }
                            }
                        }
                    }
                }
            }
            continue;
        }

        if d.cwd.is_none() && line.contains("\"cwd\":\"") {
            if let Ok(o) = serde_json::from_str::<Value>(&line) {
                if let Some(c) = str_field(&o, "cwd").filter(|c| !c.is_empty()) {
                    d.cwd = valid_path(c);
                }
            }
        }
    }
    d
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    fn transcript(name: &str, lines: &[Value]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sessio-usage-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.jsonl");
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&file, body).unwrap();
        file
    }

    fn turn(id: &str, block: &str, input: u64, output: u64, write: u64, read: u64) -> Value {
        serde_json::json!({
            "type": "assistant",
            "timestamp": "2026-08-05T16:09:02.072Z",
            "message": {
                "id": id,
                "role": "assistant",
                "content": [{"type": block, "text": "hi"}],
                "usage": {
                    "input_tokens": input,
                    "output_tokens": output,
                    "cache_creation_input_tokens": write,
                    "cache_read_input_tokens": read,
                },
            },
        })
    }

    fn prompt() -> Value {
        serde_json::json!({"type": "user", "promptSource": "typed", "message": {"content": "go"}})
    }

    /// One API response is written as one line per content block, each repeating the same
    /// `message.id` and `usage`. Summing every line would count this response three times.
    #[test]
    fn usage_is_counted_once_per_message_id() {
        let f = transcript(
            "dedupe",
            &[
                prompt(),
                turn("msg_a", "thinking", 2, 400, 30_000, 25_000),
                turn("msg_a", "text", 2, 400, 30_000, 25_000),
                turn("msg_a", "tool_use", 2, 400, 30_000, 25_000),
                turn("msg_b", "text", 3, 50, 100, 60_000),
            ],
        );
        let d = detail(&f);
        assert_eq!(
            d.tokens,
            Some(Usage { input: 5, output: 450, cache_write: 30_100, cache_read: 85_000 })
        );
        // The parse shared with the reply branch still feeds the reply.
        assert_eq!(d.reply.as_deref(), Some("hi"));
    }

    #[test]
    fn no_usage_lines_means_no_totals() {
        let f = transcript("none", &[prompt()]);
        assert_eq!(detail(&f).tokens, None);
    }
}

/// What happened in a session from `since` on: the prompts typed and the files Claude wrote.
/// The read behind `sessions digest`, which answers "what did I do there" without opening each
/// session.
#[derive(Debug, Default, Clone)]
pub struct Activity {
    /// Each prompt from `since` on, oldest first, with its timestamp in ms when it has one.
    pub prompts: Vec<(Option<i64>, String)>,
    /// Prompts before `since`, counted, not kept.
    pub earlier: usize,
    /// Paths given to Edit, Write, MultiEdit and NotebookEdit from `since` on, first use first,
    /// each once. Temporary files (`/tmp`, a session's scratchpad) are left out: they are gone,
    /// and on another machine they never existed.
    pub files: Vec<String>,
    /// The newest prompt or file write from `since` on, in ms.
    pub last_ms: Option<i64>,
}

/// Paths that only ever hold throwaway files.
const TEMP_PREFIXES: &[&str] = &["/tmp/", "/private/tmp/", "/var/folders/", "/private/var/folders/"];

/// A prompt as `digest` prints it: a pasted block (`<pasted_content …>…</pasted_content …>`) is
/// one `[pasted N lines]`, not the whole paste.
pub fn prompt_brief(text: &str) -> String {
    static PASTE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = PASTE.get_or_init(|| {
        regex::Regex::new(r"(?s)<pasted_content[^>]*>(.*?)</pasted_content[^>]*>").expect("valid")
    });
    re.replace_all(text, |c: &regex::Captures| {
        let n = c[1].trim().lines().count().max(1);
        format!("[pasted {n} line{}]", if n == 1 { "" } else { "s" })
    })
    .into_owned()
}

/// The tools whose input names a file the session changed.
const WRITE_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];

pub fn activity(path: &Path, since_ms: i64) -> Activity {
    let mut a = Activity::default();
    let Ok(file) = File::open(path) else {
        return a;
    };
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut buf = Vec::with_capacity(8192);
    let mut seen: HashSet<String> = HashSet::new();
    // A line without a timestamp counts as inside the window: dropping it would hide work.
    let inside = |o: &Value| {
        str_field(o, "timestamp").and_then(parse_iso_ms).is_none_or(|t| t >= since_ms)
    };

    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = line_str(&buf);

        if line.contains("\"promptSource\":\"") {
            let Ok(o) = serde_json::from_str::<Value>(&line) else { continue };
            if str_field(&o, "type") != Some("user") || !is_human_prompt(&o) {
                continue;
            }
            let text = o
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_str)
                .map(sanitize)
                .unwrap_or_default();
            if js_trim(&text).is_empty() || text.starts_with('<') {
                continue;
            }
            if inside(&o) {
                let ts = str_field(&o, "timestamp").and_then(parse_iso_ms);
                a.last_ms = a.last_ms.max(ts);
                let text = js_trim(&text).to_string();
                // The same prompt sent twice in a row (a retry, a paste) is one line.
                if a.prompts.last().is_none_or(|(_, prev)| *prev != text) {
                    a.prompts.push((ts, text));
                }
            } else {
                a.earlier += 1;
            }
            continue;
        }

        if line.contains("\"type\":\"assistant\"") && line.contains("\"tool_use\"") {
            let Ok(o) = serde_json::from_str::<Value>(&line) else { continue };
            if str_field(&o, "type") != Some("assistant") || !inside(&o) {
                continue;
            }
            let Some(blocks) =
                o.get("message").and_then(|m| m.get("content")).and_then(Value::as_array)
            else {
                continue;
            };
            for b in blocks {
                if str_field(b, "type") != Some("tool_use") {
                    continue;
                }
                if !str_field(b, "name").is_some_and(|n| WRITE_TOOLS.contains(&n)) {
                    continue;
                }
                let input = b.get("input");
                let p = input
                    .and_then(|i| str_field(i, "file_path").or_else(|| str_field(i, "notebook_path")))
                    .map(sanitize)
                    .filter(|p| !p.is_empty() && !TEMP_PREFIXES.iter().any(|t| p.starts_with(t)));
                if let Some(p) = p {
                    a.last_ms = a.last_ms.max(str_field(&o, "timestamp").and_then(parse_iso_ms));
                    if seen.insert(p.clone()) {
                        a.files.push(p);
                    }
                }
            }
        }
    }
    a
}

#[cfg(test)]
mod activity_tests {
    use super::*;
    use serde_json::json;

    fn transcript(name: &str, lines: &[Value]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sessio-activity-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.jsonl");
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&file, body).unwrap();
        file
    }

    fn prompt(ts: &str, text: &str) -> Value {
        json!({"type": "user", "promptSource": "typed", "timestamp": ts, "message": {"content": text}})
    }

    fn tool(ts: &str, name: &str, input: Value) -> Value {
        json!({"type": "assistant", "timestamp": ts,
               "message": {"content": [{"type": "tool_use", "name": name, "input": input}]}})
    }

    #[test]
    fn keeps_prompts_and_written_files_inside_the_window() {
        let f = transcript(
            "window",
            &[
                prompt("2026-11-01T08:00:00Z", "old work"),
                tool("2026-11-01T08:01:00Z", "Edit", json!({"file_path": "/r/old.rs"})),
                prompt("2026-11-10T08:00:00Z", "fix the login"),
                tool("2026-11-10T08:01:00Z", "Read", json!({"file_path": "/r/read-only.rs"})),
                tool("2026-11-10T08:02:00Z", "Edit", json!({"file_path": "/r/login.rs"})),
                tool("2026-11-10T08:03:00Z", "Write", json!({"file_path": "/r/login.rs"})),
                tool("2026-11-10T08:04:00Z", "NotebookEdit", json!({"notebook_path": "/r/n.ipynb"})),
                tool("2026-11-10T08:05:00Z", "Write", json!({"file_path": "/private/tmp/claude-501/x/scratchpad/a.py"})),
                prompt("2026-11-10T09:00:00Z", "<command-name>/clear</command-name>"),
                prompt("2026-11-10T09:30:00Z", "ship it"),
                prompt("2026-11-10T09:31:00Z", "ship it"),
                tool("2026-11-10T09:40:00Z", "Edit", json!({"file_path": "/r/login.rs"})),
            ],
        );
        let since = parse_iso_ms("2026-11-05T00:00:00Z").unwrap();
        let a = activity(&f, since);
        let texts: Vec<&str> = a.prompts.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(texts, ["fix the login", "ship it"]);
        assert_eq!(a.earlier, 1);
        assert_eq!(a.files, ["/r/login.rs", "/r/n.ipynb"]);
        assert!(a.prompts.iter().all(|(ts, _)| ts.is_some()));
        // The last write, not the last prompt, is the newest thing that happened.
        assert_eq!(a.last_ms, parse_iso_ms("2026-11-10T09:40:00Z"));
    }

    #[test]
    fn a_paste_is_one_short_mark() {
        assert_eq!(
            prompt_brief("look <pasted_content id=\"0fa6\">a\nb\nc\n</pasted_content id=\"0fa6\"> now"),
            "look [pasted 3 lines] now"
        );
        assert_eq!(prompt_brief("<pasted_content id=\"1\">x</pasted_content id=\"1\">"), "[pasted 1 line]");
        assert_eq!(prompt_brief("no paste"), "no paste");
    }
}
