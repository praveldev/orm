//! Migrations written in Rust: `use pravel_orm::migrations::*;` at the top of each file (`import { MigrationInterface,
//! QueryRunner } from 'typeorm'`). It is the prelude of `sea-orm-migration`, its helpers for columns such as
//! `big_pk_auto` and `text_uniq`, and the name `sea_orm_migration`, which its derives write.

use std::{collections::HashSet, marker::PhantomData, sync::Arc};

use pravel::{BoxFuture, Result};
use sea_orm::{
    ConnectionTrait as _, DatabaseConnection, DatabaseExecutor, DatabaseTransaction,
    IsolationLevel, TransactionTrait,
};

pub use sea_orm::DbBackend;

pub use sea_orm_migration::{self, prelude::*, schema::*};

/// The key of the lock under which one node migrates: `pravel` in ASCII.
const MIGRATION_LOCK: i64 = 0x7072_6176_656c;

/// Runs statements that were written for one kind of database, in order. `pravel migration:generate` writes it, as
/// `queryRunner.query` in a generated migration of TypeORM. Fails before the first one when the migration runs on
/// another kind, and with the error of the first that fails.
pub async fn run_sql(
    manager: &SchemaManager<'_>,
    database: DbBackend,
    statements: &[&str],
) -> std::result::Result<(), DbErr> {
    let backend = manager.get_database_backend();
    if backend != database {
        return Err(DbErr::Custom(format!(
            "this migration was written for {} and the database is {}: write it again for this kind",
            database.as_str(),
            backend.as_str()
        )));
    }
    for statement in statements {
        manager
            .get_connection()
            .execute_unprepared(statement)
            .await?;
    }
    Ok(())
}

/// Which way to migrate.
#[derive(Clone, Copy)]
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
    let tx = lock(db).await?;
    if let Direction::Down = direction {
        in_order::<M>(&executor(db, tx.as_ref())).await?;
    }
    apply::<M>(executor(db, tx.as_ref()), direction).await?;
    if let Some(tx) = tx {
        tx.commit().await?;
    }
    Ok(())
}

/// Begins, on PostgreSQL, the transaction that holds the lock under which one node migrates. `None` on the other
/// databases, which have no such lock. Fails when the database does.
async fn lock(db: &DatabaseConnection) -> Result<Option<DatabaseTransaction>, DbErr> {
    if db.get_database_backend() != DbBackend::Postgres {
        return Ok(None);
    }
    // Written out: a node that waited must see what the first one recorded, whatever the default of the server is.
    let tx = db
        .begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await?;
    tx.execute_unprepared(&format!("SELECT pg_advisory_xact_lock({MIGRATION_LOCK})"))
        .await?;
    Ok(Some(tx))
}

/// Returns what statements run on: the transaction when there is one, else the database.
fn executor<'c>(
    db: &'c DatabaseConnection,
    tx: Option<&'c DatabaseTransaction>,
) -> DatabaseExecutor<'c> {
    match tx {
        Some(tx) => tx.into(),
        None => db.into(),
    }
}

/// Runs every pending migration of `M`, or takes the last one back. Fails with the error of the first that does.
async fn apply<M: MigratorTrait>(
    on: DatabaseExecutor<'_>,
    direction: Direction,
) -> Result<(), DbErr> {
    match direction {
        Direction::Up => M::up(on, None).await,
        Direction::Down => M::down(on, Some(1)).await,
    }
}

/// Fails when the migration that `down` would take back is not the one that ran last. SeaORM takes back the last of the
/// list that the database had, which is another one when a migration was added before it and ran later, as after the
/// merge of two branches.
async fn in_order<M: MigratorTrait>(on: &DatabaseExecutor<'_>) -> Result<(), DbErr> {
    let records = M::get_migration_models(on).await?;
    let listed = M::migrations();
    let mut applied = listed.iter().rev().filter_map(|migration| {
        let record = records
            .iter()
            .find(|record| record.version == migration.name())?;
        Some((migration.name(), record.applied_at))
    });
    let Some((last, ran_at)) = applied.next() else {
        return Ok(());
    };
    let newest = applied.max_by_key(|&(_, at)| at);
    match newest.filter(|&(_, at)| at > ran_at) {
        Some((newer, _)) => Err(DbErr::Custom(format!(
            "nothing was reverted: `{newer}` ran after `{last}`, but is before it in the list, and `revert` takes back \
             the last of the list. The times are those of the clocks of the machines that ran them: look at `applied_at` in \
             the table of migrations first. If `{newer}` has run on no other database, move it to the end of the list; else \
             write a migration that undoes it"
        ))),
        None => Ok(()),
    }
}

/// The name of every migration in the order of the list, with whether the database had it.
pub(crate) type Status = Vec<(String, bool)>;

/// What a run of [`AnyMigrator::migrate`] did.
pub(crate) struct Report {
    /// The migrations that ran, or were taken back. `None` when that is not known: the database could not be asked, or
    /// a commit failed.
    pub done: Option<Vec<String>>,
    /// The error that stopped it.
    pub error: Option<DbErr>,
}

/// A `Migrator` without its type, which is all that options can hold.
pub(crate) trait AnyMigrator: Send + Sync {
    /// Returns every migration in order, with whether this database had it. Creates nothing. Fails when the database
    /// had one that the `Migrator` does not list.
    fn status<'a>(&'a self, db: &'a DatabaseConnection) -> BoxFuture<'a, Result<Status, DbErr>>;

    /// Migrates as [`migrate`] does and names what changed. Changes nothing, not even the table of the migrations,
    /// when there is nothing to do. Fails when it could not begin: then no migration was run.
    fn migrate<'a>(
        &'a self,
        db: &'a DatabaseConnection,
        direction: Direction,
    ) -> BoxFuture<'a, Result<Report, DbErr>>;

    /// Returns the name of the table that records the migrations.
    fn table(&self) -> String;
}

/// The `Migrator` `M`, of which no value is ever made.
struct Named<M>(PhantomData<fn() -> M>);

/// Returns `M` without its type.
pub(crate) fn any_migrator<M: MigratorTrait + 'static>() -> Arc<dyn AnyMigrator> {
    Arc::new(Named::<M>(PhantomData))
}

impl<M: MigratorTrait + 'static> AnyMigrator for Named<M> {
    /// Reads the state with SeaORM, which creates no table for it.
    fn status<'a>(&'a self, db: &'a DatabaseConnection) -> BoxFuture<'a, Result<Status, DbErr>> {
        Box::pin(status::<M>(db.into()))
    }

    /// Reads the state before and after, on PostgreSQL both under the lock, so that what another node ran is not named.
    fn migrate<'a>(
        &'a self,
        db: &'a DatabaseConnection,
        direction: Direction,
    ) -> BoxFuture<'a, Result<Report, DbErr>> {
        Box::pin(report::<M>(db, direction))
    }

    /// Returns the name that `M` gives its table.
    fn table(&self) -> String {
        M::migration_table_name().to_string()
    }
}

/// Returns the state of the migrations of `M`. Fails as [`AnyMigrator::status`] does, and when two of them have one
/// name.
async fn status<M: MigratorTrait>(on: DatabaseExecutor<'_>) -> Result<Status, DbErr> {
    let mut names = HashSet::new();
    if let Some(twice) = M::migrations()
        .iter()
        .find(|migration| !names.insert(migration.name().to_owned()))
    {
        return Err(DbErr::Custom(format!(
            "two migrations are named `{}`, and a database records a migration by its name: give each its own. \
             `DeriveMigrationName` takes the name of the file",
            twice.name()
        )));
    }
    let migrations = M::get_migration_with_status_read_only(&on).await?;
    Ok(migrations
        .iter()
        .map(|migration| {
            let applied = migration.status() == sea_orm_migration::MigrationStatus::Applied;
            (migration.name().to_owned(), applied)
        })
        .collect())
}

/// Returns the names that `direction` changed: those that became applied for `Up`, those that became pending for
/// `Down`. What another process did the other way meanwhile is not among them.
fn changed(before: &Status, after: &Status, direction: Direction) -> Vec<String> {
    let applied = matches!(direction, Direction::Up);
    after
        .iter()
        .filter(|(name, is)| {
            *is == applied
                && before
                    .iter()
                    .any(|(other, was)| other == name && *was != applied)
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// The body of [`AnyMigrator::migrate`].
async fn report<M: MigratorTrait>(
    db: &DatabaseConnection,
    direction: Direction,
) -> Result<Report, DbErr> {
    let tx = lock(db).await?;
    let before = status::<M>(executor(db, tx.as_ref())).await?;
    let has_work = before.iter().any(|(_, applied)| match direction {
        Direction::Up => !applied,
        Direction::Down => *applied,
    });
    if !has_work {
        return Ok(Report {
            done: Some(Vec::new()),
            error: None,
        });
    }
    if let Direction::Down = direction {
        in_order::<M>(&executor(db, tx.as_ref())).await?;
    }
    let ran = match apply::<M>(executor(db, tx.as_ref()), direction).await {
        Ok(()) => status::<M>(executor(db, tx.as_ref())).await,
        Err(error) => Err(error),
    };
    let (done, error) = match (ran, tx) {
        (Ok(after), tx) => {
            let done = changed(&before, &after, direction);
            match tx {
                // Whether a commit that failed arrived is not known.
                Some(tx) => match tx.commit().await {
                    Ok(()) => (Some(done), None),
                    Err(error) => (None, Some(error)),
                },
                None => (Some(done), None),
            }
        }
        (Err(error), Some(tx)) => {
            // All of it was in the transaction. Reading again would name what another node did after the lock was
            // released. The error of the migration says more than one of the rollback.
            let _ = tx.rollback().await;
            (Some(Vec::new()), Some(error))
        }
        (Err(error), None) => {
            let after = status::<M>(db.into()).await.ok();
            let done = after.map(|after| changed(&before, &after, direction));
            (done, Some(error))
        }
    };
    Ok(Report { done, error })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what changed the way of the command is named: not what another process did the other way meanwhile.
    #[test]
    fn changes_of_the_other_direction_are_not_named() {
        let status = |applied: [bool; 2]| -> Status {
            vec![
                ("m1".to_owned(), applied.first() == Some(&true)),
                ("m2".to_owned(), applied.last() == Some(&true)),
            ]
        };
        // `m1` ran and `m2` was reverted between the two readings.
        let (before, after) = (status([false, true]), status([true, false]));
        assert_eq!(changed(&before, &after, Direction::Up), ["m1"]);
        assert_eq!(changed(&before, &after, Direction::Down), ["m2"]);
        // A revert that failed names nothing of a run elsewhere.
        let none = changed(
            &status([false, true]),
            &status([true, true]),
            Direction::Down,
        );
        assert_eq!(none, Vec::<String>::new());
    }
}
