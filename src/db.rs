use crate::models::{DocumentRecord, LogLevel};
use chrono::Local;
use rusqlite::{params, Connection, OptionalExtension, Result};
use std::path::Path;

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS documents (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                source_domain TEXT NOT NULL,
                ministry TEXT NOT NULL,
                category TEXT NOT NULL,
                decree_number TEXT NOT NULL,
                file_name TEXT NOT NULL,
                file_ext TEXT NOT NULL,
                file_path TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                file_size INTEGER NOT NULL,
                inspection_status TEXT NOT NULL DEFAULT 'Đạt kiểm định (5/5)',
                crawled_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_documents_sha256 ON documents(sha256);
            CREATE INDEX IF NOT EXISTS idx_documents_ministry ON documents(ministry);

            CREATE TABLE IF NOT EXISTS crawl_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                level TEXT NOT NULL,
                message TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            ",
        )?;
        // Đảm bảo tương thích nếu CSDL cũ chưa có cột inspection_status
        let _ = conn.execute(
            "ALTER TABLE documents ADD COLUMN inspection_status TEXT NOT NULL DEFAULT 'Đạt kiểm định (5/5)'",
            [],
        );
        Ok(Self { conn })
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn url_exists(&self, url: &str) -> Result<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM documents WHERE url = ?1",
            params![url],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn sha256_exists(&self, sha256: &str) -> Result<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM documents WHERE sha256 = ?1",
            params![sha256],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn insert_document(&self, doc: &DocumentRecord) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO documents (
                title, url, source_domain, ministry, category, decree_number,
                file_name, file_ext, file_path, sha256, file_size, inspection_status, crawled_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                doc.title,
                doc.url,
                doc.source_domain,
                doc.ministry,
                doc.category,
                doc.decree_number,
                doc.file_name,
                doc.file_ext,
                doc.file_path,
                doc.sha256,
                doc.file_size,
                doc.inspection_status,
                doc.crawled_at,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_recent_documents(&self, limit: usize) -> Result<Vec<DocumentRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, url, source_domain, ministry, category, decree_number,
                    file_name, file_ext, file_path, sha256, file_size, inspection_status, crawled_at
             FROM documents
             ORDER BY id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(DocumentRecord {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                source_domain: row.get(3)?,
                ministry: row.get(4)?,
                category: row.get(5)?,
                decree_number: row.get(6)?,
                file_name: row.get(7)?,
                file_ext: row.get(8)?,
                file_path: row.get(9)?,
                sha256: row.get(10)?,
                file_size: row.get(11)?,
                inspection_status: row.get(12)?,
                crawled_at: row.get(13)?,
            })
        })?;

        let mut docs = Vec::new();
        for r in rows {
            docs.push(r?);
        }
        Ok(docs)
    }

    pub fn count_documents(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))?;
        Ok(count as usize)
    }

    pub fn list_all_urls_and_hashes(&self) -> Result<(Vec<String>, Vec<String>)> {
        let mut stmt = self.conn.prepare("SELECT url, sha256 FROM documents")?;
        let mut urls = Vec::new();
        let mut hashes = Vec::new();
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for r in rows {
            let (u, h) = r?;
            urls.push(u);
            hashes.push(h);
        }
        Ok((urls, hashes))
    }

    pub fn insert_log(&self, level: LogLevel, message: &str) -> Result<()> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        self.conn.execute(
            "INSERT INTO crawl_logs (level, message, created_at) VALUES (?1, ?2, ?3)",
            params![level.as_str(), message, now],
        )?;
        Ok(())
    }

    pub fn count_logs(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM crawl_logs", [], |row| row.get(0))?;
        Ok(count as usize)
    }

    pub fn delete_document_by_id(&self, id: i64) -> Result<Option<String>> {
        let file_path: Option<String> = self
            .conn
            .query_row(
                "SELECT file_path FROM documents WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        self.conn
            .execute("DELETE FROM documents WHERE id = ?1", params![id])?;
        Ok(file_path)
    }

    pub fn list_all_file_paths(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT file_path FROM documents")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut paths = Vec::new();
        for r in rows {
            paths.push(r?);
        }
        Ok(paths)
    }

    pub fn clear_all_documents(&self) -> Result<usize> {
        let deleted = self.conn.execute("DELETE FROM documents", [])?;
        Ok(deleted)
    }

    pub fn clear_all_logs(&self) -> Result<usize> {
        let deleted = self.conn.execute("DELETE FROM crawl_logs", [])?;
        Ok(deleted)
    }

    pub fn reset_all_data(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            DELETE FROM documents;
            DELETE FROM crawl_logs;
            DELETE FROM settings;
            ",
        )?;
        Ok(())
    }
}

