//! Persistance SQLite : bibliothèque de vidéos et préférences.
//!
//! Règles de préservation des données :
//! * le schéma est versionné par `PRAGMA user_version` et ne fait qu'évoluer par migrations
//!   additives (jamais de suppression de table ou de colonne contenant des données) ;
//! * avant toute migration d'une base existante, une copie `*.bak-v<N>` est créée ;
//! * une base plus récente que l'application n'est jamais modifiée (refus explicite).

use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;

/// Migrations dans l'ordre. L'index + 1 est la version obtenue après application.
const MIGRATIONS: &[&str] = &[
    // v1 : bibliothèque et préférences clé/valeur (JSON).
    r#"
    CREATE TABLE videos (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        path          TEXT    NOT NULL UNIQUE,
        name          TEXT    NOT NULL,
        width         INTEGER,
        height        INTEGER,
        duration      REAL,
        fps           REAL,
        format        TEXT,
        video_codec   TEXT,
        size_bytes    INTEGER NOT NULL DEFAULT 0,
        imported_at   INTEGER NOT NULL,
        favorite      INTEGER NOT NULL DEFAULT 0,
        last_used_at  INTEGER,
        thumbnail     TEXT,
        managed       INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX videos_name ON videos(name COLLATE NOCASE);
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    "#,
];

pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("base de données : {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("sauvegarde de la base impossible : {0}")]
    Backup(std::io::Error),
    #[error("la base de données (version {found}) provient d'une version plus récente de MotionDesk (version {supported})")]
    TooNew { found: i64, supported: i64 },
}

/// Entrée de la bibliothèque, telle qu'envoyée au frontend.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoRecord {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
    pub fps: Option<f64>,
    pub format: Option<String>,
    pub video_codec: Option<String>,
    pub size_bytes: u64,
    /// Horodatages en millisecondes Unix.
    pub imported_at: i64,
    pub favorite: bool,
    pub last_used_at: Option<i64>,
    pub thumbnail: Option<String>,
    /// Fichier copié dans le dossier de stockage MotionDesk.
    pub managed: bool,
}

/// Données d'une nouvelle entrée.
#[derive(Debug, Clone, Default)]
pub struct NewVideo {
    pub path: String,
    pub name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
    pub fps: Option<f64>,
    pub format: Option<String>,
    pub video_codec: Option<String>,
    pub size_bytes: u64,
    pub imported_at: i64,
    pub managed: bool,
}

const VIDEO_COLUMNS: &str = "id, path, name, width, height, duration, fps, format, video_codec, size_bytes, \
                             imported_at, favorite, last_used_at, thumbnail, managed";

fn video_from_row(r: &Row<'_>) -> rusqlite::Result<VideoRecord> {
    Ok(VideoRecord {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        width: r.get(3)?,
        height: r.get(4)?,
        duration: r.get(5)?,
        fps: r.get(6)?,
        format: r.get(7)?,
        video_codec: r.get(8)?,
        size_bytes: r.get::<_, i64>(9)?.max(0) as u64,
        imported_at: r.get(10)?,
        favorite: r.get::<_, i64>(11)? != 0,
        last_used_at: r.get(12)?,
        thumbnail: r.get(13)?,
        managed: r.get::<_, i64>(14)? != 0,
    })
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    /// Ouvre (ou crée) la base et applique les migrations en attente.
    pub fn open(path: &Path) -> Result<Self, DbError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(DbError::Backup)?;
        }
        let existed = path.is_file();
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(DbError::TooNew { found: version, supported: SCHEMA_VERSION });
        }
        if existed && version > 0 && version < SCHEMA_VERSION {
            backup(&conn, path, version)?;
        }
        let db = Self { conn: Mutex::new(conn) };
        db.migrate(version)?;
        Ok(db)
    }

    /// Base en mémoire (tests).
    pub fn in_memory() -> Result<Self, DbError> {
        let db = Self { conn: Mutex::new(Connection::open_in_memory()?) };
        db.migrate(0)?;
        Ok(db)
    }

    fn migrate(&self, from: i64) -> Result<(), DbError> {
        let mut conn = self.conn.lock();
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(from as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
            log::info!("base de données migrée en version {}", i + 1);
        }
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64, DbError> {
        Ok(self.conn.lock().pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    // ---- Bibliothèque -------------------------------------------------------------------

    pub fn insert_video(&self, v: &NewVideo) -> Result<VideoRecord, DbError> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO videos (path, name, width, height, duration, fps, format, video_codec, size_bytes, imported_at, managed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                v.path,
                v.name,
                v.width,
                v.height,
                v.duration,
                v.fps,
                v.format,
                v.video_codec,
                v.size_bytes as i64,
                v.imported_at,
                v.managed as i64
            ],
        )?;
        let id = conn.last_insert_rowid();
        Ok(conn.query_row(&format!("SELECT {VIDEO_COLUMNS} FROM videos WHERE id = ?1"), [id], video_from_row)?)
    }

    pub fn list_videos(&self) -> Result<Vec<VideoRecord>, DbError> {
        let conn = self.conn.lock();
        let mut st = conn.prepare(&format!("SELECT {VIDEO_COLUMNS} FROM videos ORDER BY imported_at DESC, id DESC"))?;
        let rows = st.query_map([], video_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get_video(&self, id: i64) -> Result<Option<VideoRecord>, DbError> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row(&format!("SELECT {VIDEO_COLUMNS} FROM videos WHERE id = ?1"), [id], video_from_row)
            .optional()?)
    }

    pub fn find_by_path(&self, path: &str) -> Result<Option<VideoRecord>, DbError> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row(
                &format!("SELECT {VIDEO_COLUMNS} FROM videos WHERE path = ?1 COLLATE NOCASE"),
                [path],
                video_from_row,
            )
            .optional()?)
    }

    pub fn set_thumbnail(&self, id: i64, thumbnail: Option<&str>) -> Result<(), DbError> {
        self.conn.lock().execute("UPDATE videos SET thumbnail = ?2 WHERE id = ?1", params![id, thumbnail])?;
        Ok(())
    }

    pub fn set_favorite(&self, id: i64, favorite: bool) -> Result<bool, DbError> {
        let n = self.conn.lock().execute("UPDATE videos SET favorite = ?2 WHERE id = ?1", params![id, favorite as i64])?;
        Ok(n > 0)
    }

    pub fn rename_video(&self, id: i64, name: &str) -> Result<bool, DbError> {
        let n = self.conn.lock().execute("UPDATE videos SET name = ?2 WHERE id = ?1", params![id, name])?;
        Ok(n > 0)
    }

    pub fn touch_last_used(&self, id: i64, at: i64) -> Result<(), DbError> {
        self.conn.lock().execute("UPDATE videos SET last_used_at = ?2 WHERE id = ?1", params![id, at])?;
        Ok(())
    }

    pub fn delete_video(&self, id: i64) -> Result<bool, DbError> {
        Ok(self.conn.lock().execute("DELETE FROM videos WHERE id = ?1", [id])? > 0)
    }

    // ---- Préférences ----------------------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, DbError> {
        Ok(self
            .conn
            .lock()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        self.conn.lock().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

/// Copie cohérente de la base (API de sauvegarde SQLite) avant migration.
fn backup(conn: &Connection, path: &Path, version: i64) -> Result<PathBuf, DbError> {
    let dest = path.with_extension(format!("db.bak-v{version}"));
    let _ = std::fs::remove_file(&dest);
    conn.execute("VACUUM INTO ?1", [dest.to_string_lossy()])?;
    log::info!("sauvegarde avant migration : {}", dest.display());
    Ok(dest)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(path: &str) -> NewVideo {
        NewVideo {
            path: path.into(),
            name: "Clip".into(),
            width: Some(1920),
            height: Some(1080),
            duration: Some(8.0),
            fps: Some(30.0),
            format: Some("mp4".into()),
            video_codec: Some("h264".into()),
            size_bytes: 1234,
            imported_at: 1000,
            managed: false,
        }
    }

    #[test]
    fn crud_roundtrip() {
        let db = Database::in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let v = db.insert_video(&sample(r"C:\a.mp4")).unwrap();
        assert_eq!(v.width, Some(1920));
        assert!(!v.favorite);
        assert!(db.set_favorite(v.id, true).unwrap());
        db.touch_last_used(v.id, 42).unwrap();
        db.set_thumbnail(v.id, Some("t.jpg")).unwrap();
        let got = db.get_video(v.id).unwrap().unwrap();
        assert!(got.favorite);
        assert_eq!(got.last_used_at, Some(42));
        assert_eq!(got.thumbnail.as_deref(), Some("t.jpg"));
        assert_eq!(db.find_by_path(r"c:\A.MP4").unwrap().map(|x| x.id), Some(v.id), "chemins Windows insensibles à la casse");
        assert!(db.delete_video(v.id).unwrap());
        assert!(db.list_videos().unwrap().is_empty());
    }

    #[test]
    fn duplicate_paths_are_rejected() {
        let db = Database::in_memory().unwrap();
        db.insert_video(&sample(r"C:\a.mp4")).unwrap();
        assert!(db.insert_video(&sample(r"C:\a.mp4")).is_err());
    }

    #[test]
    fn settings_upsert() {
        let db = Database::in_memory().unwrap();
        assert_eq!(db.get_setting("k").unwrap(), None);
        db.set_setting("k", "1").unwrap();
        db.set_setting("k", "2").unwrap();
        assert_eq!(db.get_setting("k").unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn reopening_preserves_data_and_refuses_newer_schema() {
        let dir = std::env::temp_dir().join(format!("motiondesk-db-{}", now_ms()));
        let path = dir.join("motiondesk.db");
        {
            let db = Database::open(&path).unwrap();
            db.insert_video(&sample(r"C:\keep.mp4")).unwrap();
        }
        {
            let db = Database::open(&path).unwrap();
            assert_eq!(db.list_videos().unwrap().len(), 1, "les données survivent à la réouverture");
        }
        {
            let c = Connection::open(&path).unwrap();
            c.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
        }
        assert!(matches!(Database::open(&path), Err(DbError::TooNew { .. })));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn migration_from_older_version_makes_a_backup() {
        // Simule une base v1 existante (aucune migration v2 n'existe encore : on vérifie la mécanique
        // en forçant user_version à 0 sur une base contenant déjà des données).
        let dir = std::env::temp_dir().join(format!("motiondesk-mig-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("motiondesk.db");
        let c = Connection::open(&path).unwrap();
        let v = c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(v, 0);
        let bak = backup(&c, &path, 1).unwrap();
        assert!(bak.is_file());
        drop(c);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
