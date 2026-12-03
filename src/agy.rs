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
pub(crate) use native::record_count;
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

    fn open(path: &Path, immutable: bool) -> rusqlite::Result<Connection> {
        const URI_PATH: &AsciiSet = &CONTROLS.add(b'%').add(b'?').add(b'#');
        let escaped = percent_encode(path.as_os_str().as_encoded_bytes(), URI_PATH);
        let uri = format!("file:{escaped}?mode=ro&immutable={}", u8::from(immutable));
        let conn = Connection::open_with_flags(
            uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?;
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
        Ok(conn)
    }

    fn read(conn: &Connection, catalog: &Path) -> rusqlite::Result<Vec<Row>> {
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

    fn query<T>(
        db: &Path,
        before: &Snapshot,
        select: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Option<T> {
        let wal = db.with_extension("db-wal");
        let result = if before.wal.is_some() {
            let tmp = tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir()
                .ok()?;
            let copy = tmp.path().join(DATABASE);
            fs::copy(db, &copy).ok()?;
            fs::copy(&wal, copy.with_extension("db-wal")).ok()?;
            select(&open(&copy, false).ok()?).ok()?
        } else {
            select(&open(db, true).ok()?).ok()?
        };
        (snapshot(db, &wal).as_ref() == Some(before)).then_some(result)
    }

    pub fn record_count(db: &Path) -> Option<usize> {
        let before = snapshot(db, &db.with_extension("db-wal"))?;
        query(db, &before, |conn| {
            // Validate the columns used by the reader, without selecting any preview or title.
            conn.prepare("SELECT conversation_id, title, preview, workspace_uris, last_modified_time FROM conversation_summaries LIMIT 0")?;
            let mut stmt = conn.prepare("SELECT conversation_id FROM conversation_summaries")?;
            let mut rows = stmt.query([])?;
            let mut count = 0;
            while let Some(row) = rows.next()? {
                if row.get_ref(0)?.as_str().is_ok_and(valid_uuid) {
                    count += 1;
                }
            }
            Ok(count)
        })
    }

    pub fn scan() -> Vec<Row> {
        let Some(db) = super::catalog_path() else {
            return vec![];
        };
        let Some(before) = snapshot(&db, &db.with_extension("db-wal")) else {
            return vec![];
        };
        static CACHE: Mutex<Option<(PathBuf, Snapshot, Vec<Row>)>> = Mutex::new(None);
        let mut cache = CACHE.lock().expect("agy catalog reader");
        if let Some((path, stamp, rows)) = cache.as_ref() {
            if *path == db && *stamp == before {
                return rows.clone();
            }
        }
        match query(&db, &before, |conn| read(conn, &db)) {
            Some(rows) => {
                *cache = Some((db, before, rows.clone()));
                rows
            }
            _ => Vec::new(),
        }
    }
}
