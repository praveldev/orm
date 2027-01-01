//! The time that a soft delete writes, compared with bound values, for each type a `DELETED_AT` column can have.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use common::MainDb;
use pravel_orm::{Database, OrmOptions, SoftDeleteRepository};
use sea_orm::entity::prelude::*;
use sea_orm::{Condition, DbBackend, MockDatabase, MockExecResult};

/// Declares a table with a delete date of one type and the test of it. `$start` and `$end` take the stored time and
/// return a time early and late on its day, with a fraction of a second: the test is right at any hour.
macro_rules! delete_date {
    ($name:ident, $time:ty, $start:expr, $end:expr) => {
        /// A table with this type of delete date.
        mod $name {
            use super::*;

            /// One row.
            #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
            #[sea_orm(table_name = "rows")]
            pub struct Model {
                /// The key, chosen by the database.
                #[sea_orm(primary_key)]
                pub id: i64,
                /// When the row was deleted.
                pub deleted_at: Option<$time>,
            }

            /// No relations are declared.
            #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
            pub enum Relation {}

            impl ActiveModelBehavior for ActiveModel {}

            impl pravel_orm::SoftDelete for Entity {
                const DELETED_AT: Column = Column::DeletedAt;
            }

            /// The written time compares as a time, reads back as itself and can be restored.
            #[tokio::test]
            async fn compares_with_bound_times() {
                let options =
                    OrmOptions::new("sqlite::memory:").synchronize(|s| s.register(Entity));
                let db: Database<MainDb> = Database::connect(&options).await.unwrap();
                let rows: SoftDeleteRepository<Entity, MainDb> = db.soft_delete_repository();
                let row = rows.insert(ActiveModel::new()).await.unwrap();
                assert!(rows.soft_delete_by_id(row.id).await.unwrap());
                let all = rows.with_deleted();
                let found = all.find_one_by_id(row.id).await.unwrap().unwrap();
                let stored = found.deleted_at.unwrap();
                let start: fn($time) -> $time = $start;
                let end: fn($time) -> $time = $end;
                let (start, end) = (start(stored), end(stored));
                let column = Column::DeletedAt;
                for (filter, matches, what) in [
                    (column.lt(start), 0, "lt start"),
                    (column.lt(end), 1, "lt end"),
                    (column.gt(start), 1, "gt start"),
                    (column.gt(end), 0, "gt end"),
                    (column.eq(stored), 1, "eq stored"),
                ] {
                    assert_eq!(all.find(filter).await.unwrap().len(), matches, "{what}");
                }
                assert_eq!(all.delete_by(column.lt(start)).await.unwrap(), 0);
                assert!(rows.restore_by_id(row.id).await.unwrap());
                assert_eq!(
                    rows.find_one_by_id(row.id).await.unwrap(),
                    Some(row.clone())
                );
                assert!(rows.soft_delete_by_id(row.id).await.unwrap());
                assert_eq!(all.delete_by(column.lt(end)).await.unwrap(), 1);
            }
        }
    };
}

delete_date!(
    chrono_utc,
    ChronoDateTimeUtc,
    |t| t
        .date_naive()
        .and_hms_micro_opt(0, 0, 0, 500)
        .unwrap()
        .and_local_timezone(t.timezone())
        .unwrap(),
    |t| t
        .date_naive()
        .and_hms_micro_opt(23, 59, 59, 500_000)
        .unwrap()
        .and_local_timezone(t.timezone())
        .unwrap()
);
delete_date!(
    chrono_fixed,
    ChronoDateTimeWithTimeZone,
    |t| t
        .date_naive()
        .and_hms_micro_opt(0, 0, 0, 500)
        .unwrap()
        .and_local_timezone(t.timezone())
        .unwrap(),
    |t| t
        .date_naive()
        .and_hms_micro_opt(23, 59, 59, 500_000)
        .unwrap()
        .and_local_timezone(t.timezone())
        .unwrap()
);
delete_date!(
    chrono_local,
    ChronoDateTimeLocal,
    |t| t
        .date_naive()
        .and_hms_micro_opt(0, 0, 0, 500)
        .unwrap()
        .and_local_timezone(t.timezone())
        .unwrap(),
    |t| t
        .date_naive()
        .and_hms_micro_opt(23, 59, 59, 500_000)
        .unwrap()
        .and_local_timezone(t.timezone())
        .unwrap()
);
delete_date!(
    chrono_naive,
    ChronoDateTime,
    |t| t.date().and_hms_micro_opt(0, 0, 0, 500).unwrap(),
    |t| t.date().and_hms_micro_opt(23, 59, 59, 500_000).unwrap()
);
delete_date!(
    time_offset,
    TimeDateTimeWithTimeZone,
    |t| t.replace_time(TimeTime::from_hms_micro(0, 0, 0, 500).unwrap()),
    |t| t.replace_time(TimeTime::from_hms_micro(23, 59, 59, 500_000).unwrap())
);
delete_date!(
    time_primitive,
    TimeDateTime,
    |t| t.replace_time(TimeTime::from_hms_micro(0, 0, 0, 500).unwrap()),
    |t| t.replace_time(TimeTime::from_hms_micro(23, 59, 59, 500_000).unwrap())
);

/// A table with a delete date, written with `#[entity]`.
mod marked {
    use pravel_orm::prelude::*;

    /// One row.
    #[entity("marks")]
    pub struct Mark {
        #[primary_key]
        pub id: i64,
        #[delete_date]
        pub deleted_at: Option<ChronoDateTimeUtc>,
    }
}

/// QY9: a deleted row that matches is hidden by `find`, `find_one`, `find_all` and `find_one_or_fail`, also in a
/// transaction, and returned by `with_deleted` and by a query of the row.
#[tokio::test]
async fn no_condition_brings_deleted_rows_back() {
    use marked::{Mark, mark};

    let options = OrmOptions::new("sqlite::memory:").synchronize(|s| s.register(mark::Entity));
    let db: Database<MainDb> = Database::connect(&options).await.unwrap();
    let marks: SoftDeleteRepository<Mark, MainDb> = db.soft_delete_repository();
    let row = marks.insert(mark::ActiveModel::new()).await.unwrap();
    marks.soft_delete_by_id(row.id).await.unwrap();
    let any = || Condition::any().add(mark::Id.eq(row.id));

    assert!(marks.find(any()).await.unwrap().is_empty());
    assert_eq!(marks.find_one(any()).await.unwrap(), None);
    assert!(marks.find_all().await.unwrap().is_empty());
    assert!(marks.find_one_or_fail(any()).await.is_err());
    db.transaction(async |tx| {
        let marks = marks.with_transaction(tx);
        assert!(marks.find(any()).await?.is_empty());
        assert_eq!(marks.find_one(any()).await?, None);
        assert!(marks.find_all().await?.is_empty());
        assert!(marks.find_one_or_fail(any()).await.is_err());
        Ok(())
    })
    .await
    .unwrap();

    let all = marks.with_deleted();
    assert_eq!(all.find(any()).await.unwrap().len(), 1);
    assert!(all.find_one(any()).await.unwrap().is_some());
    assert_eq!(all.find_all().await.unwrap().len(), 1);
    assert_eq!(all.find_one_or_fail(any()).await.unwrap().id, row.id);
    let found = Mark::find(any()).all(db.connection()).await.unwrap();
    assert_eq!(found.len(), 1);
}

/// PostgreSQL and MySQL get the time of the database in the statement, as before.
#[tokio::test]
async fn other_databases_write_their_own_time() {
    for (backend, sql) in [
        (
            DbBackend::Postgres,
            r#"UPDATE "rows" SET "deleted_at" = CURRENT_TIMESTAMP WHERE "rows"."id" = $1 AND "rows"."deleted_at" IS NULL"#,
        ),
        (
            DbBackend::MySql,
            "UPDATE `rows` SET `deleted_at` = CURRENT_TIMESTAMP WHERE `rows`.`id` = ? AND `rows`.`deleted_at` IS NULL",
        ),
    ] {
        let connection = MockDatabase::new(backend)
            .append_exec_results([MockExecResult {
                last_insert_id: 0,
                rows_affected: 1,
            }])
            .into_connection();
        let db: Database<MainDb> = Database::from_connection(connection.clone());
        let rows: SoftDeleteRepository<chrono_utc::Entity, MainDb> = db.soft_delete_repository();
        assert_eq!(
            rows.soft_delete_by(chrono_utc::Column::Id.eq(1))
                .await
                .unwrap(),
            1
        );
        let log = format!("{:?}", connection.into_transaction_log());
        assert!(log.contains(&format!("{sql:?}")), "{log}");
    }
}

/// The statement of the changelog converts the text of earlier versions, and only that.
#[tokio::test]
async fn the_statement_of_the_changelog_converts_old_rows() {
    let options =
        OrmOptions::new("sqlite::memory:").synchronize(|s| s.register(chrono_utc::Entity));
    let db: Database<MainDb> = Database::connect(&options).await.unwrap();
    let rows: SoftDeleteRepository<chrono_utc::Entity, MainDb> = db.soft_delete_repository();
    let all = rows.with_deleted();
    for _ in 0..3 {
        rows.insert(chrono_utc::ActiveModel::new()).await.unwrap();
    }
    db.execute(
        "UPDATE rows SET deleted_at = '2026-01-02 15:00:00' WHERE id = 1",
        [],
    )
    .await
    .unwrap();
    assert!(rows.soft_delete_by_id(2).await.unwrap());
    let kept = all.find_one_by_id(2).await.unwrap().unwrap();

    let statement = "UPDATE rows SET deleted_at = strftime('%Y-%m-%dT%H:%M:%S+00:00', deleted_at) \
                     WHERE deleted_at LIKE '____-__-__ __:__:__'";
    assert_eq!(db.execute(statement, []).await.unwrap(), 1);
    assert_eq!(db.execute(statement, []).await.unwrap(), 0);

    let time: ChronoDateTimeUtc = "2026-01-02T15:00:00Z".parse().unwrap();
    let column = chrono_utc::Column::DeletedAt;
    assert_eq!(all.find(column.eq(time)).await.unwrap().len(), 1);
    assert_eq!(all.find_one_by_id(2).await.unwrap(), Some(kept));
    assert_eq!(
        all.find_one_by_id(3).await.unwrap().unwrap().deleted_at,
        None
    );
}
