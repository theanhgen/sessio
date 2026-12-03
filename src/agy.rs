//! Antigravity CLI's summary catalog. Neither the binary steps nor the partial search index
//! are a source of ordered, attributable messages.

#[derive(Clone, Debug)]
pub struct Summary {
    pub title: Option<String>,
    pub preview: Option<String>,
    pub cwd: Option<String>,
}

pub const SUMMARY_ONLY: &str = "agy summaries only; conversation bodies are not read";
pub const DATABASE: &str = "conversation_summaries.db";

pub(crate) fn catalog_path() -> Option<std::path::PathBuf> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    home.is_absolute()
        .then(|| home.join(".gemini/antigravity-cli").join(DATABASE))
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::scan;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{Summary, DATABASE};
    use crate::discover::{valid_uuid, Row, Source};
    use crate::safety::sanitize;
    use percent_encoding::{percent_decode_str, percent_encode, AsciiSet, CONTROLS};
    use rusqlite::{Connection, OpenFlags};
    use std::fs;
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    fn workspace(json: &str) -> Option<String> {
        let uris: Vec<String> = serde_json::from_str(json).ok()?;
        uris.iter().find_map(|uri| {
            let file = uri.strip_prefix("file://")?;
            let path = file
                .strip_prefix("localhost")
                .filter(|p| p.starts_with('/'))
                .unwrap_or(file);
            if !path.starts_with('/') || path.starts_with("//") || path.contains(['?', '#']) {
                return None;
            }
            let path = percent_decode_str(path).decode_utf8().ok()?;
            (!path.starts_with("//") && !path.chars().any(char::is_control))
                .then(|| path.into_owned())
        })
    }

    fn read(path: &Path, catalog: &Path, immutable: bool) -> rusqlite::Result<Vec<Row>> {
        const URI_PATH: &AsciiSet = &CONTROLS.add(b'%').add(b'?').add(b'#');
        let escaped = percent_encode(path.as_os_str().as_encoded_bytes(), URI_PATH);
        let uri = format!("file:{escaped}?mode=ro&immutable={}", u8::from(immutable));
        let conn = Connection::open_with_flags(
            uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?;
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
        let mut stmt = conn.prepare(
            "SELECT conversation_id, title, preview, workspace_uris,
                    CAST(round(unixepoch(last_modified_time, 'subsec') * 1000) AS INTEGER)
             FROM conversation_summaries",
        )?;
        let records = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            if !valid_uuid(&id) {
                return Ok(None);
            }
            let text = |i| -> rusqlite::Result<Option<String>> {
                Ok(r.get::<_, Option<String>>(i)?
                    .map(|s| sanitize(s.trim()))
                    .filter(|s| !s.trim().is_empty()))
            };
            Ok(Some(Row {
                // A unique row locator for selection/pins. Its parent is the actual backing store.
                file: catalog.join(&id),
                key: format!("agy/{id}"),
                id,
                mtime: r.get(4)?,
                size: 0,
                dir: String::new(),
                source: Source::Agy,
                summary: Some(Box::new(Summary {
                    title: text(1)?,
                    preview: text(2)?,
                    cwd: r
                        .get::<_, Option<String>>(3)?
                        .as_deref()
                        .and_then(workspace),
                })),
            }))
        })?;
        let mut rows = Vec::new();
        for record in records {
            match record {
                Ok(Some(row)) => rows.push(row),
                Ok(None)
                | Err(
                    rusqlite::Error::InvalidColumnType(..)
                    | rusqlite::Error::FromSqlConversionFailure(..),
                ) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(rows)
    }

    // SQLite can create a -wal or -shm even with mode=ro. For a checkpointed database use
    // immutable mode; for an active WAL let SQLite build its own sidecars in a private copy.
    // Reject a moving snapshot rather than mixing a WAL with the wrong main file.
    type Stamp = (u64, u64, u64, std::time::SystemTime);
    fn stamp(path: &Path) -> io::Result<Stamp> {
        let m = fs::metadata(path)?;
        if !m.is_file() {
            return Err(io::Error::other("not a catalog file"));
        }
        Ok((m.dev(), m.ino(), m.len(), m.modified()?))
    }

    #[derive(PartialEq)]
    struct Snapshot {
        main: Stamp,
        wal: Option<Stamp>,
    }

    fn snapshot(db: &Path, wal: &Path) -> Option<Snapshot> {
        if db.with_extension("db-journal").try_exists().ok()? {
            return None;
        }
        let main = stamp(db).ok()?;
        let wal = match stamp(wal) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        Some(Snapshot { main, wal })
    }

    pub fn scan() -> Vec<Row> {
        let Some(db) = super::catalog_path() else {
            return vec![];
        };
        let wal = db.with_extension("db-wal");
        let Some(before) = snapshot(&db, &wal) else {
            return vec![];
        };
        static CACHE: Mutex<Option<(PathBuf, Snapshot, Vec<Row>)>> = Mutex::new(None);
        let mut cache = CACHE.lock().expect("agy catalog reader");
        if let Some((path, stamp, rows)) = cache.as_ref() {
            if *path == db && *stamp == before {
                return rows.clone();
            }
        }
        let rows = if before.wal.is_some() {
            (|| {
                let tmp = tempfile::Builder::new()
                    .permissions(fs::Permissions::from_mode(0o700))
                    .tempdir()
                    .ok()?;
                let copy = tmp.path().join(DATABASE);
                fs::copy(&db, &copy).ok()?;
                fs::copy(&wal, copy.with_extension("db-wal")).ok()?;
                read(&copy, &db, false).ok()
            })()
        } else {
            read(&db, &db, true).ok()
        };
        match rows {
            Some(rows) if snapshot(&db, &wal).as_ref() == Some(&before) => {
                *cache = Some((db, before, rows.clone()));
                rows
            }
            _ => Vec::new(),
        }
    }
}
