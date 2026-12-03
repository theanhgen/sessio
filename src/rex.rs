//! Focus an already running Claude in Rex. The dashboard stays in its own session;
//! the macOS Spotlight helper can also ask Rex.app to select another session.

use serde_json::Value;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(any(target_os = "macos", test))]
pub(crate) mod spotlight;

pub(crate) fn inside() -> bool {
    std::env::var_os("REX_BLOCK").is_some()
}

fn block_id(s: &str) -> bool {
    s.strip_prefix("block:")
        .is_some_and(crate::discover::valid_uuid)
}

pub(crate) fn focus(pid: i32) -> bool {
    let Ok(here) = std::env::var("REX_BLOCK") else {
        return false;
    };
    if !std::env::var("REX_SERVER").is_ok_and(|s| s.starts_with("unix:/")) {
        return false;
    }
    // This is on the Enter path, not the refresh loop. Share one budget across all panes.
    let deadline = Instant::now() + Duration::from_secs(1);
    switch(&here, i64::from(std::process::id()), pid, |args| {
        let ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(250);
        if ms == 0 {
            return None;
        }
        let out = Command::new("rex")
            .args(["--autostart=false", "--timeout", &format!("{ms}ms")])
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status.success().then_some(out.stdout)
    })
    .is_some()
}

fn has_pid(process: &Value, pid: i64) -> bool {
    [&process["foreground"], &process["child"]]
        .into_iter()
        .chain(process["ancestors"].as_array().into_iter().flatten())
        .any(|p| p["pid"].as_i64() == Some(pid))
}

fn switch(
    here: &str,
    dashboard_pid: i64,
    pid: i32,
    mut run: impl FnMut(&[&str]) -> Option<Vec<u8>>,
) -> Option<()> {
    if !block_id(here) || pid <= 0 {
        return None;
    }
    let info: Value = serde_json::from_slice(&run(&["whoami", "--json"])?).ok()?;
    let host = info["host_id"].as_str().filter(|s| !s.is_empty())?;
    if info["block_id"] != here || !info["endpoint"].as_str()?.starts_with("unix:/") {
        return None;
    }
    // A block's full id is also a session selector. Never use the default (focused) pane,
    // another session, or a label. A foreign block can report the same numeric PID.
    let list: Value = serde_json::from_slice(&run(&["block", "ls", "-s", here, "--json"])?).ok()?;
    let mut local = list["blocks"].as_array()?.iter().filter_map(|b| {
        (b["host_id"] == host && b["creator_name"] == "com.superlogical.terminal")
            .then(|| b["block_id"].as_str().filter(|s| block_id(s)))
            .flatten()
    });
    let mut process = |block: &str| -> Option<Value> {
        serde_json::from_slice(&run(&[
            "block", "call", "-s", here, "-b", block, "process",
        ])?)
        .ok()
    };
    // An inherited REX_BLOCK can still exist but belong to another terminal.
    if !local.clone().any(|b| b == here) || !has_pid(&process(here)?, dashboard_pid) {
        return None;
    }
    let block =
        local.find(|&b| b != here && process(b).is_some_and(|p| has_pid(&p, i64::from(pid))))?;
    run(&["focus", "-s", here, block])?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HERE: &str = "block:00000000-0000-4000-8000-000000000001";
    const AWAY: &str = "block:00000000-0000-4000-8000-000000000002";
    const REMOTE: &str = "block:00000000-0000-4000-8000-000000000003";

    // No real Rex, process table or environment. An unexpected call (including one to a
    // different session or host) fails the test rather than returning a canned success.
    fn attempt(own_pid: i32, target: Value, focus_ok: bool) -> (bool, bool) {
        let mut focused = false;
        let result = switch(HERE, 101, 202, |args| {
            let reply = match args {
                ["whoami", "--json"] => json!({
                    "host_id":"local", "block_id":HERE, "endpoint":"unix:/tmp/synthetic.sock"
                }),
                ["block", "ls", "-s", HERE, "--json"] => {
                    let block = |id, host| {
                        json!({
                            "creator_name":"com.superlogical.terminal", "block_id":id, "host_id":host
                        })
                    };
                    json!({"blocks":[block(REMOTE,"other"),block(AWAY,"local"),block(HERE,"local")]})
                }
                ["block", "call", "-s", HERE, "-b", HERE, "process"] => {
                    json!({"foreground":{"pid":own_pid}})
                }
                ["block", "call", "-s", HERE, "-b", AWAY, "process"] => target.clone(),
                ["focus", "-s", HERE, AWAY] => {
                    focused = true;
                    return focus_ok.then(Vec::new);
                }
                _ => panic!("unexpected rex command: {args:?}"),
            };
            serde_json::to_vec(&reply).ok()
        });
        (result.is_some(), focused)
    }

    #[test]
    fn focuses_the_exact_local_process_even_while_its_tool_is_in_front() {
        let process = json!({"foreground":{"pid":303},"ancestors":[{"pid":202}]});
        assert_eq!(attempt(101, process.clone(), true), (true, true));
        assert_eq!(attempt(101, process, false), (false, true));
    }

    #[test]
    fn missing_process_wrong_pid_or_stale_dashboard_context_cannot_focus() {
        assert_eq!(
            attempt(101, json!({"last_exit":null}), true),
            (false, false)
        );
        assert_eq!(
            attempt(101, json!({"foreground":{"pid":303,"name":"claude"}}), true),
            (false, false)
        );
        assert_eq!(
            attempt(404, json!({"child":{"pid":202}}), true),
            (false, false)
        );
    }
}
