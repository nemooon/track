use crate::error::{CoreError, Result};
use crate::{ids, migrate, time};
use rusqlite::{Connection, OptionalExtension};
use std::path::{Path, PathBuf};

pub struct Db {
    conn: Connection,
    pub path: PathBuf,
    /// The DB has migrations this binary does not know: never write.
    pub read_only: bool,
    pub applied_now: Vec<String>,
    /// The file was let go for a restore; the connection is a throwaway in-memory one.
    pub released: bool,
}

impl Db {
    /// Opens `<data_dir>/track.db` (WAL), applies pending migrations and makes sure the
    /// single `Settings` row exists.
    pub fn open(data_dir: &Path) -> Result<Db> {
        std::fs::create_dir_all(data_dir)?;
        let path = data_dir.join("track.db");
        let conn = Connection::open(&path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        let state = migrate::run(&conn)?;
        let db = Db { conn, path, read_only: !state.unknown.is_empty(), applied_now: state.applied_now, released: false };
        if !db.read_only {
            db.ensure_settings_row()?;
        }
        Ok(db)
    }

    /// An empty DB that lives only as long as the page (the browser demo).
    pub fn open_in_memory() -> Result<Db> {
        let conn = Connection::open_in_memory()?;
        let state = migrate::run(&conn)?;
        let db = Db { conn, path: PathBuf::new(), read_only: false, applied_now: state.applied_now, released: false };
        db.ensure_settings_row()?;
        Ok(db)
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// Lets go of the database file (the connection becomes an in-memory one) so it can be replaced.
    pub fn release_file(&mut self) -> Result<()> {
        self.conn = Connection::open_in_memory()?;
        self.released = true;
        Ok(())
    }

    pub fn ensure_writable(&self) -> Result<()> {
        if self.read_only {
            Err(CoreError::code_msg("schema_too_new", "DB がこのバージョンより新しい形式です。Track を更新してください。"))
        } else {
            Ok(())
        }
    }

    /// Changes whenever another connection commits (the CLI, an AI agent).
    pub fn data_version(&self) -> Result<i64> {
        Ok(self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    fn ensure_settings_row(&self) -> Result<()> {
        let exists: Option<String> = self.conn.query_row(r#"SELECT id FROM "Settings" LIMIT 1"#, [], |r| r.get(0)).optional()?;
        if exists.is_none() {
            self.conn.execute(
                r#"INSERT INTO "Settings" (id, createdAt, candidateTitleGuide, candidateMemoGuide) VALUES (?1, ?2, ?3, ?4)"#,
                [ids::cuid(), time::now_db(), crate::repo::DEFAULT_TITLE_GUIDE.to_string(), crate::repo::DEFAULT_MEMO_GUIDE.to_string()],
            )?;
        }
        Ok(())
    }
}
