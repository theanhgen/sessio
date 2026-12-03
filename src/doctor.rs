//! Local discovery diagnostics. Inspect file structure, never a prompt, process or remote host.

use crate::{agy, codex, copilot, discover, pull, resume};
use discover::Source;
use serde::Serialize;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
pub struct Store {
    pub source: &'static str,
    pub root: Option<String>,
    pub status: &'static str,
    pub records: Option<usize>,
    pub cli_on_path: bool,
}

#[derive(Serialize)]
pub struct Report {
    pub sources: Vec<Store>,
    pub ripgrep: bool,
    pub platform: &'static str,
    pub ghostty: bool,
    pub pulled: Vec<pull::Pulled>,
}

pub fn roots() -> [(Source, Option<PathBuf>); 4] {
    [
        (Source::Claude, Some(discover::projects_root())),
        (Source::Copilot, Some(copilot::root())),
        (Source::Codex, Some(codex::home().join("sessions"))),
        (Source::Agy, agy::catalog_path()),
    ]
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| executable(&dir.join(name))))
}

fn count(root: &Path, source: Source) -> io::Result<usize> {
    fn walk(root: &Path, dir: &Path, source: Source, depth: usize) -> io::Result<usize> {
        let mut count = 0;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if source == Source::Codex && depth < 3 {
                let name = entry.file_name();
                let date = name.as_encoded_bytes();
                if date.len() == [4, 2, 2][depth]
                    && date.iter().all(u8::is_ascii_digit)
                    && entry.file_type()?.is_dir()
                {
                    count += walk(root, &path, source, depth + 1)?;
                }
            } else if depth == 0 {
                if path.is_dir() {
                    count += walk(root, &path, source, 1)?;
                }
            } else {
                let rel = path.strip_prefix(root).expect("inside source root");
                let supported = match source {
                    Source::Claude => path.extension().is_some_and(|ext| ext == "jsonl"),
                    Source::Copilot => copilot::key_for(rel).is_some(),
                    Source::Codex => codex::key_for(rel).is_some(),
                    Source::Agy => unreachable!(),
                };
                if supported && path.metadata()?.is_file() {
                    fs::File::open(&path)?;
                    count += 1;
                }
            }
        }
        Ok(count)
    }
    if source == Source::Agy {
        agy::record_count(root).ok_or_else(|| io::Error::other("unreadable catalog"))
    } else {
        walk(root, root, source, 0)
    }
}

pub fn report() -> Report {
    let sources = roots()
        .into_iter()
        .map(|(source, root)| {
            let (status, records) = match root.as_deref() {
                Some(p) => match p.metadata().and_then(|_| count(p, source)) {
                    Ok(0) => ("empty", Some(0)),
                    Ok(n) => ("readable", Some(n)),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => ("missing", None),
                    Err(_) => ("unreadable", None),
                },
                None => ("unavailable", None),
            };
            let root = root.map(|p| p.to_string_lossy().into_owned());
            Store {
                source: source.as_str(),
                root,
                status,
                records,
                cli_on_path: on_path(source.as_str()),
            }
        })
        .collect();
    Report {
        sources,
        ripgrep: on_path("rg")
            || ["/opt/homebrew/bin/rg", "/usr/local/bin/rg", "/usr/bin/rg"]
                .iter()
                .any(|p| executable(Path::new(p))),
        platform: std::env::consts::OS,
        ghostty: resume::in_ghostty(),
        pulled: pull::pulled(),
    }
}
