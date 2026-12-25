//! Transactions: commit, rollback on an error, a panic and a dropped future, and a handler that runs one (OR-10 to
//! OR-13 and section 8.4 of the spec).

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::{future::pending, sync::Arc, time::Duration};

use common::{Accounts, Db, MainDb, Users, account, database, item, named, names, product, user};
use pravel::prelude::*;
use pravel_orm::{FindOptions, OrmModule, sea_orm};
use pravel_testing::{Test, request};
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, IntoActiveModel, IsolationLevel, Set,
    SqliteTransactionMode, TransactionOptions,
};
use tokio::sync::oneshot;

/// Registers users with their account.
#[injectable]
impl UsersService {
    /// Takes the repositories and the database.
    fn constructor(users: Users, accounts: Accounts, db: Db);

    /// Inserts a user and its account in one transaction, as the service of section 3 of the spec does.
    pub async fn register(name: String) -> Result<i64> {
        self.db
            .transaction(async |tx| {
                let user = self.users.with_transaction(tx).insert(named(&name)).await?;
                let account = account::ActiveModel {
                    user_id: Set(user.id),
                    ..Default::default()
                };
                self.accounts.with_transaction(tx).insert(account).await?;
                Ok(user.id)
            })
            .await
    }

    /// Does the same by hand, with `begin` and `commit`.
    pub async fn register_by_hand(name: String) -> Result<i64> {
        let tx = self.db.begin().await?;
        let user = self
            .users
            .with_transaction(&tx)
            .insert(named(&name))
            .await?;
        tx.commit().await?;
        Ok(user.id)
    }
}

/// The routes of the registration.
#[controller("users")]
impl UsersController {
    /// Takes the service of the registration.
    fn constructor(users: UsersService);

    /// Registers in a closure.
    #[post(":name")]
    pub async fn register(name: String) -> Result<String> {
        Ok(self.users.register(name).await?.to_string())
    }

    /// Registers with `begin` and `commit`.
    #[post("by-hand/:name")]
    pub async fn register_by_hand(name: String) -> Result<String> {
        Ok(self.users.register_by_hand(name).await?.to_string())
    }
}

/// The application of the handler test.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [UsersController],
    providers = [UsersService, Users, Accounts],
)]
struct AppModule;

/// Section 8.4: the future of `transaction` is `Send` inside a handler, so it compiles in a route and answers.
#[tokio::test]
async fn a_handler_runs_a_transaction() {
    let module = Test::create_testing_module::<AppModule>()
        .compile()
        .await
        .unwrap();
    let db = module.get::<Db>().unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();

    let agent = request(&app);
    let first = agent.post("/users/Ada").send().await.unwrap();
    assert_eq!(first.status, StatusCode::CREATED);
    let second = agent.post("/users/by-hand/Bob").send().await.unwrap();
    assert_eq!(second.status, StatusCode::CREATED);
    assert_eq!(names(&db).await, ["Ada", "Bob"]);
}

/// Section 8.4: the same future can be moved to another thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transaction_can_be_spawned() {
    let db = database().await;
    let service = Arc::new(UsersService {
        users: Arc::new(db.repository()),
        accounts: Arc::new(db.repository()),
        db: db.clone(),
    });
    let id = tokio::spawn(async move { service.register("Ada".to_owned()).await })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(id, 1);
    assert_eq!(names(&db).await, ["Ada"]);
}

/// OR-10: `Ok` commits, and the value of `work` is returned.
#[tokio::test]
async fn ok_commits() {
    let db = database().await;
    let users: Users = db.repository();
    let user = db
        .transaction(async |tx| users.with_transaction(tx).insert(named("Ada")).await)
        .await
        .unwrap();
    assert_eq!(user.name, "Ada");
    assert_eq!(names(&db).await, ["Ada"]);
}

/// OR-10: an error rolls back every change, and it is the error that is returned.
#[tokio::test]
async fn an_error_rolls_back() {
    let db = database().await;
    let users: Users = db.repository();
    let error = db
        .transaction(async |tx| {
            users.with_transaction(tx).insert(named("Ada")).await?;
            assert_eq!(users.with_transaction(tx).count().await?, 1);
            Err::<(), _>(NotFoundException::new("no account").into())
        })
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<HttpException>().is_some(), "{error:?}");
    assert!(names(&db).await.is_empty());
}

/// OR-10: an error of the database rolls back the statements before it.
#[tokio::test]
async fn a_database_error_rolls_back() {
    let db = database().await;
    let users: Users = db.repository();
    let error = db
        .transaction(async |tx| {
            users.with_transaction(tx).insert(named("Ada")).await?;
            users.with_transaction(tx).insert(named("Ada")).await
        })
        .await
        .unwrap_err();
    assert!(
        error.downcast_ref::<sea_orm::DbErr>().is_some(),
        "{error:?}"
    );
    assert!(names(&db).await.is_empty());
}

/// OR-10: the error of `work` is the one returned also when the database has ended the transaction by itself. A
/// rollback that fails is tried in `tests/postgres.rs`: SQLite takes a `ROLLBACK` with nothing to end.
#[tokio::test]
async fn an_ended_transaction_keeps_the_first_error() {
    let db = database().await;
    let error = db
        .transaction(async |tx| {
            use sea_orm::ConnectionTrait;
            tx.connection().execute_unprepared("ROLLBACK").await?;
            Err::<(), _>(NotFoundException::new("the first error").into())
        })
        .await
        .unwrap_err();
    assert!(error.to_string().contains("the first error"), "{error}");
}

/// OR-11: a panic inside `work` rolls back, and the only connection returns to the pool.
#[tokio::test]
async fn a_panic_rolls_back() {
    let db = database().await;
    let users: Users = db.repository();
    let task = tokio::spawn({
        let db = db.clone();
        async move {
            db.transaction(async |tx| {
                users.with_transaction(tx).insert(named("Ada")).await?;
                if users.with_transaction(tx).count().await? == 1 {
                    panic!("a bug in the handler");
                }
                Ok(())
            })
            .await
        }
    });
    assert!(task.await.unwrap_err().is_panic());
    assert!(names(&db).await.is_empty());
    let after: Users = db.repository();
    after.insert(named("Bob")).await.unwrap();
    assert_eq!(names(&db).await, ["Bob"]);
}

/// OR-11: a future that is dropped, as by a timeout or a client that left, rolls back.
#[tokio::test]
async fn a_dropped_future_rolls_back() {
    let db = database().await;
    let (inserted, wait_for_insert) = oneshot::channel();
    let task = tokio::spawn({
        let db = db.clone();
        async move {
            db.transaction(async |tx| {
                let users: Users = db.repository();
                users.with_transaction(tx).insert(named("Ada")).await?;
                let _ = inserted.send(());
                pending::<()>().await;
                Ok(())
            })
            .await
        }
    });
    wait_for_insert.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    // The next query waits for the only connection, which the rollback returns.
    assert!(names(&db).await.is_empty());
    db.transaction(async |tx| {
        let users: Users = db.repository();
        users.with_transaction(tx).insert(named("Bob")).await
    })
    .await
    .unwrap();
    assert_eq!(names(&db).await, ["Bob"]);
}

/// OR-11: the future is dropped at many different points, also inside `BEGIN`, a statement and `COMMIT`. Each time
/// both rows are there or none, and the connection still works.
#[tokio::test]
async fn a_future_dropped_anywhere_leaves_nothing_half_done() {
    let db = database().await;
    let service = UsersService {
        users: Arc::new(db.repository()),
        accounts: Arc::new(db.repository()),
        db: db.clone(),
    };
    for polls in 0..40 {
        let mut future = std::pin::pin!(service.register(format!("user{polls}")));
        for _ in 0..polls {
            let ready = std::future::poll_fn(|context| {
                std::task::Poll::Ready(future.as_mut().poll(context).is_ready())
            })
            .await;
            if ready {
                break;
            }
            tokio::task::yield_now().await;
        }
    }
    // Each block above has dropped its future. What was committed is whole.
    let users = names(&db).await.len();
    let accounts = db.repository::<account::Entity>().count().await.unwrap();
    assert_eq!(users as u64, accounts);
    service.register("last".to_owned()).await.unwrap();
    assert_eq!(names(&db).await.len(), users + 1);
}

/// `begin` with `commit` keeps the changes; `rollback` and dropping discard them.
#[tokio::test]
async fn by_hand() {
    let db = database().await;
    let users: Users = db.repository();

    let tx = db.begin().await.unwrap();
    users
        .with_transaction(&tx)
        .insert(named("kept"))
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let tx = db.begin().await.unwrap();
    users
        .with_transaction(&tx)
        .insert(named("undone"))
        .await
        .unwrap();
    tx.rollback().await.unwrap();

    let tx = db.begin().await.unwrap();
    users
        .with_transaction(&tx)
        .insert(named("dropped"))
        .await
        .unwrap();
    drop(tx);

    assert_eq!(names(&db).await, ["kept"]);
}

/// The connection of a transaction takes every query of SeaORM.
#[tokio::test]
async fn the_connection_of_a_transaction_takes_queries_of_sea_orm() {
    let db = database().await;
    let tx = db.begin().await.unwrap();
    user::Entity::insert(named("Ada"))
        .exec(tx.connection())
        .await
        .unwrap();
    let found = user::Entity::find().all(tx.connection()).await.unwrap();
    assert_eq!(found.len(), 1);
    let mut changed = found.into_iter().next().unwrap().into_active_model();
    changed.name = Set("Eve".to_owned());
    let users: Users = db.repository();
    users.with_transaction(&tx).update(changed).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(names(&db).await, ["Eve"]);
}

/// `begin_with` passes the options to the database: a mode of SQLite works.
#[tokio::test]
async fn begin_with_options() {
    let db = database().await;
    let options = TransactionOptions {
        isolation_level: None::<IsolationLevel>,
        access_mode: None,
        sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
    };
    let tx = db.begin_with(options).await.unwrap();
    let users: Users = db.repository();
    users
        .with_transaction(&tx)
        .insert(named("Ada"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(names(&db).await, ["Ada"]);
}

/// OR-12: a repository without `with_transaction` asks the pool for another connection. With one connection it waits
/// for `acquire_timeout` and fails, and the transaction is rolled back.
#[tokio::test]
async fn a_repository_without_with_transaction_uses_another_connection() {
    let options = common::memory_options().acquire_timeout(Duration::from_millis(100));
    let db: Arc<Db> = Arc::new(pravel_orm::Database::connect(&options).await.unwrap());
    let users: Users = db.repository();
    let error = db
        .transaction(async |tx| {
            users.with_transaction(tx).insert(named("Ada")).await?;
            users.insert(named("Bob")).await
        })
        .await
        .unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<sea_orm::DbErr>(),
            Some(sea_orm::DbErr::ConnectionAcquire(_) | sea_orm::DbErr::Exec(_))
                | Some(sea_orm::DbErr::Query(_))
        ),
        "{error:?}"
    );
    assert!(names(&db).await.is_empty());
}

/// OR-12: with more connections, a repository without `with_transaction` does not see the changes and is not rolled
/// back.
#[tokio::test]
async fn without_with_transaction_changes_are_not_part_of_it() {
    let folder = common::Folder::new("outside");
    let options = pravel_orm::OrmOptions::new(folder.url("db.sqlite"))
        .max_connections(2)
        .connect_options(|connect| {
            connect.map_sqlx_sqlite_opts(|sqlite| {
                sqlite.journal_mode(pravel_orm::sqlx::sqlite::SqliteJournalMode::Wal)
            });
        });
    let db: Arc<Db> = Arc::new(pravel_orm::Database::connect(&options).await.unwrap());
    common::create_tables(&db).await;
    let users: Users = db.repository();
    db.transaction(async |tx| {
        assert_eq!(users.count().await?, 0);
        users.with_transaction(tx).insert(named("Ada")).await?;
        assert_eq!(
            users.count().await?,
            0,
            "another connection sees nothing yet"
        );
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(users.count().await.unwrap(), 1);
    let _ = db
        .transaction(async |_tx| {
            users.insert(named("outside")).await?;
            Err::<(), _>(NotFoundException::new("undo").into())
        })
        .await;
    assert_eq!(names(&db).await, ["Ada", "outside"]);
}

/// OR-44: the new methods see their own changes on `tx.repository`, and a rollback removes them.
#[tokio::test]
async fn a_repository_of_a_transaction() {
    let db = database().await;
    let tx = db.begin().await.unwrap();
    let products = tx.repository::<product::Entity>();
    let rows = [item("a", 1), item("b", 2)];
    assert_eq!(products.insert_many(rows).await.unwrap(), 2);
    let changes = product::ActiveModel {
        grade: Set(5),
        ..Default::default()
    };
    let changed = products.update_by(Condition::all(), changes).await.unwrap();
    assert_eq!(changed, 2);
    let stock = product::Column::Stock;
    let taken = products.decrement(stock.gte(2), stock, 2).await.unwrap();
    assert_eq!(taken, 1);
    let found = products
        .find_with(FindOptions::new().order_by_asc(product::Column::Id))
        .await
        .unwrap();
    let seen: Vec<_> = found.iter().map(|row| (row.stock, row.grade)).collect();
    assert_eq!(seen, [(1, 5), (0, 5)]);
    tx.rollback().await.unwrap();
    let after = db.repository::<product::Entity>().count().await.unwrap();
    assert_eq!(after, 0);
}
