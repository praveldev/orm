//! Migrations written in Rust: `use pravel_orm::migrations::*;` at the top of each file (`import { MigrationInterface,
//! QueryRunner } from 'typeorm'`). It is the prelude of `sea-orm-migration`, its helpers for columns such as
//! `big_pk_auto` and `text_uniq`, and the name `sea_orm_migration`, which its derives write.

use pravel::Result;
use sea_orm::{DatabaseConnection, DbBackend, IsolationLevel, TransactionTrait};

pub use sea_orm_migration::{self, prelude::*, schema::*};

/// The key of the lock under which one node migrates: `pravel` in ASCII.
const MIGRATION_LOCK: i64 = 0x7072_6176_656c;

/// Which way to migrate.
pub(crate) enum Direction {
    /// Runs all that are pending.
    Up,
    /// Reverts the last one.
    Down,
}

/// Migrates `db`. On PostgreSQL in one transaction that first takes a lock, so that nodes which start together wait for
/// the first one. Fails when a migration does; on PostgreSQL nothing is changed then.
pub(crate) async fn migrate<M: MigratorTrait>(
    db: &DatabaseConnection,
    direction: Direction,
) -> Result<()> {
    if db.get_database_backend() != DbBackend::Postgres {
        match direction {
            Direction::Up => M::up(db, None).await?,
            Direction::Down => M::down(db, Some(1)).await?,
        }
        return Ok(());
    }
    // Written out: a node that waited must see what the first one recorded, whatever the default of the server is.
    let tx = db
        .begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await?;
    tx.execute_unprepared(&format!("SELECT pg_advisory_xact_lock({MIGRATION_LOCK})"))
        .await?;
    match direction {
        Direction::Up => M::up(&tx, None).await?,
        Direction::Down => M::down(&tx, Some(1)).await?,
    }
    Ok(tx.commit().await?)
}
