//! Boards in SQLite. One row per board; the document is stored as the JSON board-core writes.

use std::path::Path;

use board_core::Document;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

#[derive(Debug)]
pub enum StoreError {
    NotFound,
    /// The client edited an older revision than the stored one.
    Conflict {
        revision: i64,
    },
    Invalid(String),
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Db(e)
    }
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub revision: i64,
    pub shapes: i64,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct Board {
    pub id: String,
    pub name: String,
    pub revision: i64,
    pub updated_at: String,
    pub doc: Document,
}

pub struct Store {
    conn: Connection,
}

const MAX_NAME: usize = 120;

impl Store {
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| StoreError::Invalid(e.to_string()))?;
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Store, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store, StoreError> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS boards (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                doc         TEXT NOT NULL,
                revision    INTEGER NOT NULL DEFAULT 1,
                shapes      INTEGER NOT NULL DEFAULT 0,
                created_at  TEXT NOT NULL,
                updated_at  TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS boards_updated ON boards(updated_at DESC);
            CREATE TABLE IF NOT EXISTS assets (
                id          TEXT PRIMARY KEY,
                mime        TEXT NOT NULL,
                bytes       BLOB NOT NULL,
                created_at  TEXT NOT NULL
            );",
        )?;
        Ok(Store { conn })
    }

    pub fn list(&self) -> Result<Vec<Summary>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, revision, shapes, updated_at FROM boards ORDER BY updated_at DESC, id")?;
        let rows = stmt.query_map([], |r| {
            Ok(Summary {
                id: r.get(0)?,
                name: r.get(1)?,
                revision: r.get(2)?,
                shapes: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn create(&self, name: &str) -> Result<Board, StoreError> {
        let id = new_id();
        let now = now();
        let doc = Document::default();
        let name = clean_name(name)?;
        self.conn.execute(
            "INSERT INTO boards (id, name, doc, revision, shapes, created_at, updated_at) VALUES (?1, ?2, ?3, 1, 0, ?4, ?4)",
            params![id, name, doc.to_json(), now],
        )?;
        Ok(Board {
            id,
            name,
            revision: 1,
            updated_at: now,
            doc,
        })
    }

    pub fn get(&self, id: &str) -> Result<Board, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT name, doc, revision, updated_at FROM boards WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get(2)?,
                        r.get(3)?,
                    ))
                },
            )
            .optional()?;
        let (name, doc, revision, updated_at) = row.ok_or(StoreError::NotFound)?;
        // A stored document that no longer loads is served as an empty board rather than
        // locking the board for good; the stored text stays untouched until the next save.
        let doc = Document::from_json(&doc).unwrap_or_default();
        Ok(Board {
            id: id.to_owned(),
            name,
            revision,
            updated_at,
            doc,
        })
    }

    /// Saves a new document and/or name over `revision`. Returns the new revision and time.
    pub fn save(
        &self,
        id: &str,
        revision: i64,
        name: Option<&str>,
        doc: Option<&Document>,
    ) -> Result<(i64, String), StoreError> {
        let current: i64 = self
            .conn
            .query_row("SELECT revision FROM boards WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or(StoreError::NotFound)?;
        if current != revision {
            return Err(StoreError::Conflict { revision: current });
        }
        let now = now();
        let next = current + 1;
        if let Some(doc) = doc {
            doc.validate()
                .map_err(|e| StoreError::Invalid(e.to_string()))?;
            self.conn.execute(
                "UPDATE boards SET doc = ?1, shapes = ?2 WHERE id = ?3",
                params![doc.to_json(), doc.shapes.len() as i64, id],
            )?;
        }
        if let Some(name) = name {
            self.conn.execute(
                "UPDATE boards SET name = ?1 WHERE id = ?2",
                params![clean_name(name)?, id],
            )?;
        }
        self.conn.execute(
            "UPDATE boards SET revision = ?1, updated_at = ?2 WHERE id = ?3",
            params![next, now, id],
        )?;
        Ok((next, now))
    }

    /// Stores an image under its content hash. Returns false when the id was already stored,
    /// in which case nothing changes.
    pub fn put_asset(&self, id: &str, mime: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO assets (id, mime, bytes, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, mime, bytes, now()],
        )?;
        Ok(n > 0)
    }

    /// The stored image's mime type and bytes.
    pub fn get_asset(&self, id: &str) -> Result<(String, Vec<u8>), StoreError> {
        self.conn
            .query_row("SELECT mime, bytes FROM assets WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or(StoreError::NotFound)
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        match self
            .conn
            .execute("DELETE FROM boards WHERE id = ?1", [id])?
        {
            0 => Err(StoreError::NotFound),
            _ => Ok(()),
        }
    }
}

fn clean_name(name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    if name.chars().count() > MAX_NAME {
        return Err(StoreError::Invalid(format!(
            "name longer than {MAX_NAME} characters"
        )));
    }
    Ok(name.to_owned())
}

/// Times are stored as UTC RFC 3339 with an explicit `Z` (ai-space docs/time.md).
fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// A 12-character id from the OS random source, in an alphabet without look-alikes.
fn new_id() -> String {
    const ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
    let mut bytes = [0u8; 12];
    if getrandom::fill(&mut bytes).is_err() {
        // No OS randomness: fall back to the clock, which is unique enough for one writer.
        let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
        bytes
            .iter_mut()
            .enumerate()
            .for_each(|(i, b)| *b = (nanos >> (i * 5)) as u8);
    }
    bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_needs_the_current_revision() -> Result<(), StoreError> {
        let s = Store::open_in_memory()?;
        let b = s.create("Plan")?;
        let (rev, _) = s.save(&b.id, 1, Some("Plan 2"), Some(&Document::default()))?;
        assert_eq!(rev, 2);
        assert!(matches!(
            s.save(&b.id, 1, None, None),
            Err(StoreError::Conflict { revision: 2 })
        ));
        assert_eq!(s.get(&b.id)?.name, "Plan 2");
        assert_eq!(s.list()?.len(), 1);
        s.delete(&b.id)?;
        assert!(matches!(s.get(&b.id), Err(StoreError::NotFound)));
        Ok(())
    }
}
