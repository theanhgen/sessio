use serde_json::Value;

type Reply = Result<Vec<u8>, String>;

#[cfg(target_os = "macos")]
pub(crate) fn runner() -> impl FnMut(&[&str]) -> Reply {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let path = std::env::var_os("PATH").unwrap_or_default();
    let local = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin"));
    let rex = std::env::split_paths(&path)
        .chain(local)
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
        .filter(|p| p.is_absolute())
        .map(|p| p.join("rex"))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        });
    // Leave room for Ghostty's 20 s Automation prompt within the launcher's 25 s timeout.
    let deadline = Instant::now() + Duration::from_secs(4);
    move |args| {
        let ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(500);
        if ms == 0 {
            return Err("Rex lookup timed out".into());
        }
        let out = Command::new(rex.as_ref().ok_or("rex not found")?)
            // Even `status` run from a remote Rex pane must query this Mac's default server.
            .env_remove("REX_SERVER")
            .env_remove("REX_BLOCK")
            .env_remove("REX_CLIENT")
            .args(["--autostart=false", "--timeout", &format!("{ms}ms")])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }
}

fn json(reply: Reply) -> Result<Value, String> {
    serde_json::from_slice(&reply?).map_err(|e| e.to_string())
}

fn app_client(run: &mut impl FnMut(&[&str]) -> Reply) -> Result<String, String> {
    let list = json(run(&["client", "ls", "--json"]))?;
    let mut apps = list["clients"]
        .as_array()
        .ok_or("missing Rex client list")?
        .iter()
        .filter(|c| {
            c["info"]["kind"] == "app"
                && c["info"]["platform"] == "macos"
                && c["principal"]["transport"] == "unix"
                && c["connection_state"] != "lost"
        })
        .filter_map(|c| c["client_id"].as_str().filter(|s| !s.is_empty()));
    let app = apps.next().ok_or("no local Rex.app client")?;
    if apps.next().is_some() {
        return Err("multiple local Rex.app clients".into());
    }
    Ok(app.to_owned())
}

struct Pane {
    session: String,
    block: String,
    window: Option<String>,
}

fn find(pid: i32, run: &mut impl FnMut(&[&str]) -> Reply) -> Option<Pane> {
    if pid <= 0 {
        return None;
    }
    let server = json(run(&["api", "call", "server.status"])).ok()?;
    let host = server["host_id"].as_str().filter(|s| !s.is_empty())?;
    let list = json(run(&["ls", "--json"])).ok()?;
    for session in list["sessions"]
        .as_array()?
        .iter()
        .filter_map(|s| s["session_id"].as_str())
    {
        let Ok(list) = json(run(&["block", "ls", "-s", session, "--json"])) else {
            continue;
        };
        let Some(blocks) = list["blocks"].as_array() else {
            continue;
        };
        for b in blocks {
            if b["host_id"] != host || b["creator_name"] != "com.superlogical.terminal" {
                continue;
            }
            let Some(block) = b["block_id"].as_str().filter(|s| super::block_id(s)) else {
                continue;
            };
            if json(run(&[
                "block", "call", "-s", session, "-b", block, "process",
            ]))
            .is_ok_and(|p| super::has_pid(&p, i64::from(pid)))
            {
                return Some(Pane {
                    session: session.to_owned(),
                    block: block.to_owned(),
                    window: b["window_id"].as_str().map(str::to_owned),
                });
            }
        }
    }
    None
}

fn remote_control_refused(error: &str) -> bool {
    error.contains("Rex.app is not accepting actions")
}

/// None means no verified Rex target: only then should the helper try Ghostty.
pub(crate) fn focus(
    pid: i32,
    mut run: impl FnMut(&[&str]) -> Reply,
    activate: impl FnOnce() -> Result<(), String>,
) -> Option<Result<(), String>> {
    let pane = find(pid, &mut run)?;
    if let Err(e) = run(&["focus", "-s", &pane.block, &pane.block]) {
        return Some(Err(e));
    }
    let selected = app_client(&mut run).and_then(|client| {
        let session = format!("session_id={}", pane.session);
        let window = pane.window.map(|w| format!("window_id={w}"));
        let mut args = vec!["do", "-C", &client, "session.select", &session];
        args.extend(window.as_deref());
        match run(&args) {
            Err(e) if !remote_control_refused(&e) => Err(e),
            _ => Ok(()),
        }
    });
    Some(activate().and(selected))
}

pub(crate) fn status(mut run: impl FnMut(&[&str]) -> Reply) -> String {
    if let Err(e) = json(run(&["api", "call", "server.status"])) {
        return format!("Rex: unreachable ({e})\nRemote Control: unknown");
    }
    // Listing a client's actions succeeds even with Remote Control off. Ask for update
    // status, which reads state without checking for updates or changing the visible session.
    let probe = app_client(&mut run).and_then(|id| run(&["do", "-C", &id, "client.update.status"]));
    let control = match probe {
        Ok(_) => "accepts actions".into(),
        Err(e) if remote_control_refused(&e) => "off (needed to show another Rex session)".into(),
        Err(e) => format!("unknown ({e})"),
    };
    format!("Rex: reachable\nRemote Control: {control}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BLOCK: &str = "block:00000000-0000-4000-8000-000000000001";
    const OTHER: &str = "block:00000000-0000-4000-8000-000000000002";
    const REFUSED: &str = "Error: Rex.app is not accepting actions. Turn on Remote Control in its Settings under General.";

    fn clients() -> Value {
        let client = |id, kind, platform, transport| {
            json!({
                "client_id":id, "info":{"kind":kind,"platform":platform}, "principal":{"transport":transport}
            })
        };
        json!({"clients":[
            client("remote","app","macos","tailscale"), client("shell","cli","macos","unix"),
            client("mobile","app","ios","pairing"),
            {"client_id":"stale","info":{"kind":"app","platform":"macos"},"principal":{"transport":"unix"},"connection_state":"lost"},
            client("desktop","app","macos","unix")
        ]})
    }

    fn attempt(
        pid: i32,
        focus_result: Reply,
        select_result: Reply,
    ) -> (Option<Result<(), String>>, bool) {
        let mut raised = false;
        let result = focus(
            pid,
            |args| {
                let value = match args {
                    ["api", "call", "server.status"] => json!({"host_id":"local"}),
                    ["ls", "--json"] => {
                        json!({"sessions":[{"session_id":"one"},{"session_id":"two"}]})
                    }
                    ["block", "ls", "-s", "one", "--json"] => json!({"blocks":[
                        {"host_id":"remote","creator_name":"com.superlogical.terminal","block_id":OTHER},
                        {"host_id":"local","creator_name":"browser","block_id":BLOCK}
                    ]}),
                    ["block", "ls", "-s", "two", "--json"] => json!({"blocks":[
                        {"host_id":"local","creator_name":"com.superlogical.terminal","block_id":OTHER},
                        {"host_id":"local","creator_name":"com.superlogical.terminal","block_id":BLOCK,"window_id":"win"}
                    ]}),
                    ["block", "call", "-s", "two", "-b", OTHER, "process"] => {
                        return Err("dormant".into())
                    }
                    ["block", "call", "-s", "two", "-b", BLOCK, "process"] => json!({
                        "child":{"pid":100}, "foreground":{"pid":300}, "ancestors":[{"pid":200}]
                    }),
                    ["focus", "-s", BLOCK, BLOCK] => return focus_result.clone(),
                    ["client", "ls", "--json"] => clients(),
                    ["do", "-C", "desktop", "session.select", "session_id=two", "window_id=win"] => {
                        return select_result.clone()
                    }
                    _ => panic!("unexpected rex call: {args:?}"),
                };
                Ok(value.to_string().into_bytes())
            },
            || {
                raised = true;
                Ok(())
            },
        );
        (result, raised)
    }

    #[test]
    fn jumps_across_sessions_and_still_raises_rex_when_remote_control_is_off() {
        for (pid, select) in [
            (100, Ok(vec![])),
            (200, Err(REFUSED.into())),
            (300, Ok(vec![])),
        ] {
            assert_eq!(attempt(pid, Ok(vec![]), select), (Some(Ok(())), true));
        }
        assert_eq!(
            attempt(200, Ok(vec![]), Err("unknown window".into())),
            (Some(Err("unknown window".into())), true)
        );
    }

    #[test]
    fn only_an_unmatched_pid_falls_back_to_ghostty() {
        assert_eq!(attempt(400, Ok(vec![]), Ok(vec![])), (None, false));
        assert_eq!(
            focus(200, |_| Err("no server".into()), || panic!("not Rex")),
            None
        );
        assert_eq!(
            attempt(200, Err("block gone".into()), Ok(vec![])),
            (Some(Err("block gone".into())), false)
        );
    }

    #[test]
    fn status_probes_actions_without_selecting_a_session() {
        for (reply, control) in [
            (Ok(vec![]), "accepts actions"),
            (
                Err(REFUSED.into()),
                "off (needed to show another Rex session)",
            ),
            (Err("timeout".into()), "unknown (timeout)"),
        ] {
            let text = status(|args| match args {
                ["api", "call", "server.status"] => Ok(b"{}".to_vec()),
                ["client", "ls", "--json"] => Ok(clients().to_string().into_bytes()),
                ["do", "-C", "desktop", "client.update.status"] => reply.clone(),
                _ => panic!("unexpected rex call: {args:?}"),
            });
            assert_eq!(text, format!("Rex: reachable\nRemote Control: {control}"));
        }
        assert_eq!(
            status(|_| Err("no server".into())),
            "Rex: unreachable (no server)\nRemote Control: unknown"
        );
    }
}
