//! Two pools: one single-connection writer (all writes, `BEGIN IMMEDIATE`) and a read-only pool
//! (05 3.5, 4.1). Rules for every query are in 05 3.5: static SQL only, reads on `read()`,
//! no network I/O inside a write transaction, publish realtime events only after `commit()`.

use std::{str::FromStr, time::Duration};

use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous,
};
use sqlx::{Sqlite, Transaction};

/// Migrations embedded at compile time from `crates/pos-core/migrations`.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// A write transaction opened with `BEGIN IMMEDIATE` on the writer connection.
pub type WriteTx = Transaction<'static, Sqlite>;

/// Writer and reader pools over one SQLite file in WAL mode.
#[derive(Clone, Debug)]
pub struct Db {
    write: SqlitePool,
    read: SqlitePool,
}

impl Db {
    /// Opens (creating if missing) the database, applies migrations, then opens the read pool.
    pub async fn connect(database_url: &str, read_connections: u32) -> Result<Self, sqlx::Error> {
        let base = SqliteConnectOptions::from_str(database_url)?
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .synchronous(SqliteSynchronous::Full)
            .pragma("temp_store", "memory")
            .pragma("secure_delete", "on");
        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .acquire_timeout(Duration::from_secs(5))
            .connect_with(
                base.clone()
                    .create_if_missing(true)
                    .journal_mode(SqliteJournalMode::Wal),
            )
            .await?;
        MIGRATOR
            .run(&write)
            .await
            .map_err(|e| sqlx::Error::Migrate(Box::new(e)))?;
        let read = SqlitePoolOptions::new()
            .max_connections(read_connections.max(1))
            .min_connections(1)
            .acquire_timeout(Duration::from_secs(5))
            .connect_with(base.read_only(true))
            .await?;
        Ok(Self { write, read })
    }

    /// Read-only pool for every query that does not write.
    pub fn read(&self) -> &SqlitePool {
        &self.read
    }

    /// Single-statement writes that need no transaction (still serialized on the writer).
    pub fn write(&self) -> &SqlitePool {
        &self.write
    }

    /// Opens a write transaction with `BEGIN IMMEDIATE` (takes the write lock at once).
    pub async fn begin_write(&self) -> Result<WriteTx, sqlx::Error> {
        self.write.begin_with("BEGIN IMMEDIATE").await
    }

    /// `SELECT 1` on the read pool, for `/readyz`.
    pub async fn ping(&self) -> bool {
        sqlx::query_scalar::<_, i64>("SELECT 1")
            .fetch_one(&self.read)
            .await
            .is_ok()
    }

    /// `PRAGMA wal_checkpoint(TRUNCATE)` on the writer (after the PII purge, 06 SEC-82).
    pub async fn checkpoint(&self) -> Result<(), sqlx::Error> {
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.write)
            .await?;
        Ok(())
    }

    /// `PRAGMA optimize` on the writer (daily maintenance, 05 10.1).
    pub async fn optimize(&self) -> Result<(), sqlx::Error> {
        sqlx::query("PRAGMA optimize").execute(&self.write).await?;
        Ok(())
    }

    /// `VACUUM INTO ?1`: a consistent copy of the database at `path` (which must not exist).
    /// Runs in autocommit on the writer (VACUUM cannot run inside a transaction).
    pub async fn vacuum_into(&self, path: &str) -> Result<(), sqlx::Error> {
        sqlx::query("VACUUM INTO ?1")
            .bind(path)
            .execute(&self.write)
            .await?;
        Ok(())
    }

    /// Called once on graceful shutdown.
    pub async fn close(&self) {
        let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.write)
            .await;
        let _ = sqlx::query("PRAGMA optimize").execute(&self.write).await;
        self.read.close().await;
        self.write.close().await;
    }
}

/// `true` when `e` is a UNIQUE constraint violation (05 3.5 rule 6).
pub fn is_unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.is_unique_violation())
}

/// `true` when `e` is a CHECK constraint violation.
pub fn is_check_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.is_check_violation())
}
