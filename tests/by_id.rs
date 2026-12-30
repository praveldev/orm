//! `update_by_id`, `delete_by_id_or_fail` and `soft_delete_by_id_or_fail`.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use common::{
    Accounts, MainDb, Products, Users, account, database, item, membership, named, product, user,
};
use pravel::prelude::*;
use pravel_orm::{
    Database, OrmExceptionFilter, OrmModule, Repository, SoftDeleteRepository, sea_orm,
};
use pravel_testing::{Test, request};
use sea_orm::{ConnectionTrait, DbErr, DeriveIntoActiveModel, NotSet, Set};

/// A request body that changes a product: `None` leaves the column as it is.
#[derive(DeriveIntoActiveModel, serde::Deserialize, Default)]
#[sea_orm(active_model = "product::ActiveModel")]
struct UpdateProduct {
    /// The new name.
    name: Option<String>,
    /// The new stock.
    stock: Option<i64>,
    /// The new ratio.
    ratio: Option<f64>,
}

/// A request body that moves an account to another user.
#[derive(DeriveIntoActiveModel)]
#[sea_orm(active_model = "account::ActiveModel")]
struct MoveAccount {
    /// The new user, a foreign key.
    user_id: i64,
}

/// Members that can be deleted softly, with a key of two columns.
mod seat {
    use pravel_orm::prelude::*;

    /// One seat.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "seats")]
    pub struct Model {
        /// The row, the first part of the key.
        #[sea_orm(primary_key, auto_increment = false)]
        pub line: i64,
        /// The number, the second part of the key.
        #[sea_orm(primary_key, auto_increment = false)]
        pub number: i64,
        /// When the seat was deleted.
        pub deleted_at: Option<ChronoDateTimeUtc>,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}

    impl pravel_orm::SoftDelete for Entity {
        const DELETED_AT: Column = Column::DeletedAt;
    }
}

/// Notes whose hook trims the text.
mod memo {
    use pravel_orm::prelude::*;
    use pravel_orm::sea_orm::entity::prelude::async_trait;

    /// One memo.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "memos")]
    pub struct Model {
        /// The key.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The text, trimmed by the hook.
        pub text: String,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    #[async_trait::async_trait]
    impl ActiveModelBehavior for ActiveModel {
        /// Trims a text that is written. Never fails.
        async fn before_save<C: ConnectionTrait>(
            mut self,
            _db: &C,
            _insert: bool,
        ) -> Result<Self, DbErr> {
            if let Set(text) = &self.text {
                self.text = Set(text.trim().to_owned());
            }
            Ok(self)
        }
    }
}

/// The repository of the seats.
type Seats = SoftDeleteRepository<seat::Entity, MainDb>;

/// The statement that creates the table of the seats.
const SEATS: &str = "CREATE TABLE seats (line INTEGER NOT NULL, number INTEGER NOT NULL, \
                     deleted_at TEXT, PRIMARY KEY (line, number))";

/// Says whether `error` is the `RecordNotFound` that names `table` and no value.
fn not_found(error: &pravel::Exception, table: &str) -> bool {
    matches!(
        error.downcast_ref::<DbErr>(),
        Some(DbErr::RecordNotFound(message)) if *message == format!("no row of `{table}` matches")
    )
}

/// Returns the seat of `line` and `number`, ready to insert.
fn seat_at(line: i64, number: i64) -> seat::ActiveModel {
    seat::ActiveModel {
        line: Set(line),
        number: Set(number),
        ..Default::default()
    }
}

/// A DTO writes its `Some` fields only, `None` and a JSON `null` write nothing, and hooks run when something is sent.
#[tokio::test]
async fn a_dto_writes_what_it_holds() {
    let db = database().await;
    let products: Products = db.repository();
    let pen = products.insert(item("pen", 3)).await.unwrap();
    product::SAVES.set(0);

    let dto = UpdateProduct {
        stock: Some(5),
        ratio: Some(0.5),
        ..Default::default()
    };
    let changed = products.update_by_id(pen.id, dto).await.unwrap();
    assert_eq!((changed.name.as_str(), changed.stock), ("pen", 5));
    assert_eq!(changed.ratio, Some(0.5));
    assert_eq!(product::SAVES.get(), 1);

    let null: UpdateProduct = serde_json::from_str(r#"{ "ratio": null }"#).unwrap();
    assert_eq!(products.update_by_id(pen.id, null).await.unwrap(), changed);
    let empty = UpdateProduct::default();
    assert_eq!(products.update_by_id(pen.id, empty).await.unwrap(), changed);
    assert_eq!(product::SAVES.get(), 1);

    for dto in [
        UpdateProduct::default(),
        UpdateProduct {
            stock: Some(1),
            ..Default::default()
        },
    ] {
        let error = products.update_by_id(99, dto).await.unwrap_err();
        assert!(not_found(&error, "products"), "{error:?}");
    }
    assert_eq!(products.count().await.unwrap(), 1);
}

/// The key is the argument, also when `changes` hold another one; a model writes all its fields.
#[tokio::test]
async fn the_key_is_the_argument_and_a_model_writes_all_fields() {
    let db = database().await;
    let users: Users = db.repository();
    let ada = users.insert(named("Ada")).await.unwrap();
    let bob = users.insert(named("Bob")).await.unwrap();

    let other_key = user::ActiveModel {
        id: Set(bob.id),
        name: Set("Eve".to_owned()),
    };
    let changed = users.update_by_id(ada.id, other_key).await.unwrap();
    assert_eq!((changed.id, changed.name.as_str()), (ada.id, "Eve"));
    let only_a_key = user::ActiveModel {
        id: Set(bob.id),
        name: NotSet,
    };
    assert_eq!(
        users.update_by_id(ada.id, only_a_key).await.unwrap(),
        changed
    );

    let model = user::Model {
        id: bob.id,
        name: "Model".to_owned(),
    };
    let changed = users.update_by_id(ada.id, model).await.unwrap();
    assert_eq!((changed.id, changed.name.as_str()), (ada.id, "Model"));
    assert_eq!(users.find_one_by_id(bob.id).await.unwrap(), Some(bob));
}

/// A foreign key can be changed, a key of two columns is a tuple, and a transaction that fails undoes all of it.
#[tokio::test]
async fn foreign_keys_composite_keys_and_transactions() {
    let db = database().await;
    let users: Users = db.repository();
    let accounts: Accounts = db.repository();
    let ada = users.insert(named("Ada")).await.unwrap();
    let bob = users.insert(named("Bob")).await.unwrap();
    let account = account::ActiveModel {
        user_id: Set(ada.id),
        ..Default::default()
    };
    let account = accounts.insert(account).await.unwrap();
    let moved = MoveAccount { user_id: bob.id };
    assert_eq!(
        accounts
            .update_by_id(account.id, moved)
            .await
            .unwrap()
            .user_id,
        bob.id
    );

    let members: Repository<membership::Entity, MainDb> = db.repository();
    for user_id in [1, 2] {
        let row = membership::Model {
            group_id: 7,
            user_id,
            role: "guest".to_owned(),
        };
        members.insert(row).await.unwrap();
    }
    let owner = membership::ActiveModel {
        role: Set("owner".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        members.update_by_id((7, 2), owner).await.unwrap().role,
        "owner"
    );
    assert_eq!(
        members.find_one_by_id_or_fail((7, 1)).await.unwrap().role,
        "guest"
    );

    let failed: Result<()> = db
        .transaction(async |tx| {
            let users = users.with_transaction(tx);
            users.update_by_id(ada.id, named("Undone")).await?;
            let members = members.with_transaction(tx);
            members.delete_by_id_or_fail((7, 1)).await?;
            members.delete_by_id_or_fail((7, 1)).await
        })
        .await;
    assert!(not_found(&failed.unwrap_err(), "memberships"));
    assert_eq!(users.find_one_by_id(ada.id).await.unwrap(), Some(ada));
    assert_eq!(members.count().await.unwrap(), 2);
    members.delete_by_id_or_fail((7, 1)).await.unwrap();
    assert_eq!(members.count().await.unwrap(), 1);
}

/// A soft delete needs a live row and keeps the first time; `update_by_id` changes a deleted row too.
#[tokio::test]
async fn soft_delete_needs_a_live_row() {
    let db = database().await;
    db.connection().execute_unprepared(SEATS).await.unwrap();
    let seats: Seats = db.soft_delete_repository();
    seats.insert(seat_at(1, 2)).await.unwrap();

    let failed: Result<()> = db
        .transaction(async |tx| {
            let seats = seats.with_transaction(tx);
            seats.soft_delete_by_id_or_fail((1, 2)).await?;
            seats.soft_delete_by_id_or_fail((1, 2)).await
        })
        .await;
    assert!(not_found(&failed.unwrap_err(), "seats"));
    assert_eq!(seats.count().await.unwrap(), 1);

    seats.soft_delete_by_id_or_fail((1, 2)).await.unwrap();
    let all = seats.with_deleted();
    let deleted = all.find_one_by_id_or_fail((1, 2)).await.unwrap();
    for id in [(1, 2), (9, 9)] {
        let error = seats.soft_delete_by_id_or_fail(id).await.unwrap_err();
        assert!(not_found(&error, "seats"), "{error:?}");
    }
    assert_eq!(all.find_one_by_id_or_fail((1, 2)).await.unwrap(), deleted);
    let empty = <seat::ActiveModel as sea_orm::ActiveModelBehavior>::new();
    assert_eq!(seats.update_by_id((1, 2), empty).await.unwrap(), deleted);
    let later = seat::ActiveModel {
        deleted_at: Set(None),
        ..Default::default()
    };
    let changed = seats.update_by_id((1, 2), later).await.unwrap();
    assert_eq!(changed.deleted_at, None);
}

/// Routes over the three methods.
#[injectable]
impl SeatsController {
    pub(self) fn constructor(db: Database<MainDb>);
}

#[controller("by-id")]
impl SeatsController {
    /// Renames a user that is not there.
    #[get("update")]
    pub async fn update() -> Result<()> {
        let users: Users = self.db.repository();
        users.update_by_id(99, named("nobody")).await?;
        Ok(())
    }

    /// Gives a user the name of another one.
    #[get("unique")]
    pub async fn unique() -> Result<()> {
        let users: Users = self.db.repository();
        users.insert(named("Ada")).await?;
        let bob = users.insert(named("Bob")).await?;
        users.update_by_id(bob.id, named("Ada")).await?;
        Ok(())
    }

    /// Deletes a user that is not there.
    #[get("delete")]
    pub async fn delete() -> Result<()> {
        self.db
            .repository::<user::Entity>()
            .delete_by_id_or_fail(99)
            .await
    }

    /// Deletes a seat softly that is not there.
    #[get("soft-delete")]
    pub async fn soft_delete() -> Result<()> {
        self.db.connection().execute_unprepared(SEATS).await?;
        let seats: Seats = self.db.soft_delete_repository();
        seats.soft_delete_by_id_or_fail((1, 1)).await
    }
}

/// The application with the filter.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [SeatsController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct ByIdModule;

/// `OrmExceptionFilter` answers a missing row with 404 and a taken name with 409.
#[tokio::test]
async fn the_filter_answers_404_and_409() {
    let module = Test::create_testing_module::<ByIdModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    for (path, status) in [
        ("update", StatusCode::NOT_FOUND),
        ("delete", StatusCode::NOT_FOUND),
        ("soft-delete", StatusCode::NOT_FOUND),
        ("unique", StatusCode::CONFLICT),
    ] {
        let response = request(&app)
            .get(&format!("/by-id/{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status, status, "{path}");
    }
}

/// What the hook of `update_by_id` changes is written.
#[tokio::test]
async fn a_hook_changes_what_update_by_id_writes() {
    let db = database().await;
    db.connection()
        .execute_unprepared("CREATE TABLE memos (id INTEGER PRIMARY KEY, text TEXT NOT NULL)")
        .await
        .unwrap();
    let memos: Repository<memo::Entity, MainDb> = db.repository();
    let text = |text: &str| memo::ActiveModel {
        text: Set(text.to_owned()),
        ..<memo::ActiveModel as sea_orm::ActiveModelBehavior>::new()
    };
    let memo = memos.insert(text("first")).await.unwrap();
    let changed = memos
        .update_by_id(memo.id, text("  second  "))
        .await
        .unwrap();
    assert_eq!(changed.text, "second");
    assert_eq!(memos.find_one_by_id(memo.id).await.unwrap(), Some(changed));
}
