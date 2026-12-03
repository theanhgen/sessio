//! Codex's dated JSONL rollouts. The optional name index is metadata, not a second session.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::discover::{mtime_ms, Row, Source};
use crate::parse::{Detail, Head, Tail, Usage, Who, TAIL_WINDOW};
use crate::safety::{sanitize, valid_path};

pub const UNREADABLE: &str = "(unreadable codex session)";

pub fn home() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".codex")
        })
}

fn digits(s: &str, width: usize) -> bool {
    s.len() == width && s.bytes().all(|b| b.is_ascii_digit())
}

/// The native thread UUID is also the last 36 bytes of the rollout filename. Discovery doesn't
/// need to open every session (its first line can include a large base-instructions object).
fn file_id(path: &Path) -> Option<&str> {
    let stem = path.file_stem()?.to_str()?.strip_prefix("rollout-")?;
    let (prefix, id) = stem.split_at_checked(stem.len().checked_sub(36)?)?;
    (path.extension()? == "jsonl" && prefix.ends_with('-') && crate::discover::valid_uuid(id))
        .then_some(id)
}

pub fn key_for(rel: &Path) -> Option<String> {
    let mut parts = rel.iter();
    for width in [4, 2, 2] {
        if !digits(parts.next()?.to_str()?, width) {
            return None;
        }
    }
    let id = file_id(Path::new(parts.next()?))?;
    parts.next().is_none().then(|| format!("codex/{id}"))
}

pub fn scan(sessions: &Path) -> Vec<Row> {
    fn walk(dir: &Path, widths: &[usize], out: &mut Vec<Row>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(ty) = entry.file_type() else { continue };
            if let Some((&width, rest)) = widths.split_first() {
                if ty.is_dir() && entry.file_name().to_str().is_some_and(|s| digits(s, width)) {
                    walk(&entry.path(), rest, out);
                }
            } else if ty.is_file() {
                let file = entry.path();
                let Some(id) = file_id(&file) else { continue };
                let Ok(meta) = entry.metadata() else { continue };
                out.push(Row {
                    key: format!("codex/{id}"),
                    id: id.into(),
                    file,
                    size: meta.len(),
                    mtime: mtime_ms(&meta),
                    dir: String::new(),
                    source: Source::Codex,
                    summary: None,
                });
            }
        }
    }
    let mut rows = Vec::new();
    walk(sessions, &[4, 2, 2], &mut rows);
    rows.sort_by(|a, b| b.mtime.cmp(&a.mtime).then_with(|| b.file.cmp(&a.file)));
    let mut seen = HashSet::new();
    rows.retain(|r| seen.insert(r.id.clone()));
    rows
}

/// Read once per list, not once per thread. A later name for the same id wins.
pub fn names() -> HashMap<String, String> {
    let mut names = HashMap::new();
    if let Ok(file) = File::open(home().join("session_index.jsonl")) {
        for line in BufReader::new(file).split(b'\n').map_while(Result::ok) {
            let Ok(o) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if let (Some(id), Some(name)) = (o["id"].as_str(), o["thread_name"].as_str()) {
                let name = sanitize(name);
                if !name.trim().is_empty() {
                    names.insert(id.into(), name.trim().into());
                }
            }
        }
    }
    names
}

/// User-role blocks can also be Codex-injected context. Do not treat it, reasoning, developer
/// messages or duplicate `event_msg` echoes as conversation.
fn injected(text: &str) -> bool {
    [
        "# AGENTS.md instructions",
        "<environment_context>",
        "<user_instructions>",
        "<turn_aborted>",
        "<subagent_notification>",
        "<skill>",
        "<permissions instructions>",
    ]
    .iter()
    .any(|prefix| text.trim_start().starts_with(prefix))
}

fn message<'a>(o: &'a Value, texts: &mut Vec<&'a str>) -> Option<&'a str> {
    let p = &o["payload"];
    if o["type"] != "response_item" || p["type"] != "message" {
        return None;
    }
    let role = p["role"].as_str()?;
    let block = match role {
        "user" => "input_text",
        "assistant" => "output_text",
        _ => return None,
    };
    for b in p["content"].as_array()? {
        if b["type"] == block {
            if let Some(t) = b["text"]
                .as_str()
                .filter(|t| !t.trim().is_empty() && (role != "user" || !injected(t)))
            {
                texts.push(t);
            }
        }
    }
    (!texts.is_empty()).then_some(role)
}

pub(crate) fn conversation_text<'a>(o: &'a Value, texts: &mut Vec<&'a str>) {
    message(o, texts);
    if o["type"] == "response_item" {
        let p = &o["payload"];
        match p["type"].as_str() {
            Some("function_call" | "custom_tool_call") => {
                texts.extend(p["name"].as_str());
                texts.extend(p["arguments"].as_str().or(p["input"].as_str()));
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                texts.extend(p["output"].as_str())
            }
            _ => {}
        }
    }
}

fn visible(o: &Value) -> Option<(&str, String)> {
    let mut parts = Vec::new();
    let role = message(o, &mut parts)?;
    let text = sanitize(&parts.join("\n\n"));
    (!text.trim().is_empty()).then(|| (role, text.trim().into()))
}

pub(crate) fn tail_entry(o: &Value) -> Option<(Who, String)> {
    if let Some((role, text)) = visible(o) {
        return Some((
            if role == "user" {
                Who::You
            } else {
                Who::Assistant
            },
            text,
        ));
    }
    let p = &o["payload"];
    if o["type"] == "response_item"
        && matches!(
            p["type"].as_str(),
            Some("function_call" | "custom_tool_call")
        )
    {
        let name = sanitize(p["name"].as_str()?);
        return (!name.trim().is_empty()).then(|| (Who::Tool, name.trim().into()));
    }
    None
}

fn events(reader: impl BufRead, mut visit: impl FnMut(&Value, u64) -> bool) -> bool {
    let mut reader = reader;
    let mut line = Vec::new();
    let mut end = 0;
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return true,
            Err(_) => return false,
            _ => {}
        }
        end += line.len() as u64;
        let text = crate::parse::line_str(&line);
        if !(text.contains("\"session_meta\"")
            || text.contains("\"turn_context\"")
            || text.contains("\"message\"")
            || text.contains("\"token_count\""))
        {
            continue;
        }
        if let Ok(o) = serde_json::from_slice(&line) {
            if !visit(&o, end) {
                return false;
            }
        }
    }
}

pub fn head(file: &Path) -> Head {
    read_head(file, false)
}

/// Selection needs the origin, not a prompt or a tail. Normal rollouts start with session_meta.
pub(crate) fn is_helper(file: &Path) -> bool {
    read_head(file, true).helper_via.is_some()
}

fn read_head(file: &Path, origin_only: bool) -> Head {
    let mut h = Head::default();
    let mut have_origin = false;
    if let Ok(f) = File::open(file) {
        let mut reader = BufReader::new(f);
        events(&mut reader, |o, _| {
            if o["type"] == "session_meta" {
                let p = &o["payload"];
                h.cwd = p["cwd"]
                    .as_str()
                    .filter(|s| Path::new(s).is_absolute())
                    .and_then(valid_path);
                h.branch = p["git"]["branch"].as_str().map(sanitize);
                if !have_origin {
                    h.helper_via = match p["originator"].as_str() {
                        Some("Claude Code") => Some("claude"),
                        Some("codex_exec") => Some("exec"),
                        _ => None,
                    };
                    have_origin = true;
                }
                if origin_only {
                    return false;
                }
            } else if o["type"] == "turn_context" {
                if let Some(model) = crate::parse::model_label(&o["payload"]["model"]) {
                    h.model = Some(model);
                }
            } else if let Some(("user", text)) = visible(o) {
                h.first = Some(text);
                h.first_ts = o["timestamp"].as_str().map(str::to_owned);
                return false;
            }
            true
        });
        // Some rollouts record turn_context just after the first prompt. A later long
        // tool result can push that record out of the tail; don't scan to EOF for it.
        if !origin_only && h.first.is_some() && h.model.is_none() {
            events(reader.take(TAIL_WINDOW), |o, _| {
                if o["type"] == "turn_context" {
                    h.model = crate::parse::model_label(&o["payload"]["model"]);
                }
                h.model.is_none()
            });
        }
    }
    h
}

fn read_messages(reader: impl BufRead) -> Detail {
    let mut d = Detail::default();
    let complete = events(reader, |o, end| {
        let ts = || o["timestamp"].as_str().map(str::to_owned);
        if let Some((role, text)) = visible(o) {
            if role == "user" {
                if d.count == 0 {
                    d.first = Some(text.clone());
                    d.first_ts = ts();
                }
                d.count += 1;
                d.last = Some(text);
                d.last_ts = ts();
            } else {
                d.reply = Some(text);
                d.reply_ts = ts();
                d.read_through = Some(end);
            }
        } else if o["type"] == "turn_context" {
            if let Some(model) = crate::parse::model_label(&o["payload"]["model"]) {
                d.model = Some(model);
            }
        } else if o["type"] == "event_msg" && o["payload"]["type"] == "token_count" {
            let u = &o["payload"]["info"]["total_token_usage"];
            if let (Some(input), Some(output)) =
                (u["input_tokens"].as_u64(), u["output_tokens"].as_u64())
            {
                // Codex input includes cached reads. Keep sessio's token buckets disjoint.
                let cache_read = u["cached_input_tokens"].as_u64().unwrap_or(0);
                d.tokens = Some(Usage {
                    input: input.saturating_sub(cache_read),
                    output,
                    cache_read,
                    cache_write: 0,
                });
            }
        }
        true
    });
    if complete {
        d.read_through.get_or_insert(0);
    }
    d
}

pub fn detail(path: &Path) -> Detail {
    File::open(path)
        .map(|f| read_messages(BufReader::new(f)))
        .unwrap_or_default()
}

pub fn tail(path: &Path) -> Tail {
    let mut tail = Tail::default();
    let Ok(mut f) = File::open(path) else {
        return tail;
    };
    let Ok(meta) = f.metadata() else { return tail };
    let start = meta.len().saturating_sub(TAIL_WINDOW);
    let from = start.saturating_sub(1);
    if f.seek(SeekFrom::Start(from)).is_err() {
        return tail;
    }
    let mut reader = BufReader::new(f.take(meta.len() - from));
    if start > 0 && reader.skip_until(b'\n').is_err() {
        return tail;
    }
    let d = read_messages(reader);
    tail.model = d.model.clone();
    tail.rollout = Some(Box::new(d));
    tail
}
