//! `#[repository]`: classes with methods of their own, on SQLite in memory with one connection.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]
#![deny(missing_docs, unused, unreachable_pub, clippy::all)]

use std::sync::{
    Mutex,
    atomic::{AtomicU32, Ordering},
};

use pravel::{Discovered, ModuleOptions, Outcome, prelude::*};
use pravel_orm::{
    Database, FindOptions, LockMode, OrmModule, OrmOptions, Repository, SoftDeleteRepository,
    Transaction,
    prelude::*,
    sea_orm::{DatabaseConnection, DatabaseExecutor},
};
use pravel_testing::{Test, request};

use by_hand::TagsByHand;
use names::PlainRepository;

/// One user.
#[entity("users")]
pub struct User {
    /// The key.
    #[primary_key]
    pub id: i64,
    /// The name.
    pub name: String,
    /// Whether the user may sign in.
    pub active: bool,
}

/// One note.
#[entity("notes")]
pub struct Note {
    /// The key.
    #[primary_key]
    pub id: i64,
    /// The text.
    pub text: String,
    /// When the note was deleted.
    #[delete_date]
    pub deleted_at: Option<ChronoDateTimeUtc>,
}

/// The table of tags, by hand.
pub mod tag {
    use pravel_orm::prelude::*;

    /// One tag.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "tags")]
    pub struct Model {
        /// The key.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The name.
        pub name: String,
    }

    /// Tags have no relations.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Names the database.
pub struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(options())
    }
}

/// Returns the options of a database in memory with the tables. It has one connection, so a query outside an open
/// transaction waits and fails.
fn options() -> OrmOptions {
    OrmOptions::new("sqlite::memory:")
        .synchronize(|schema| schema.register(User).register(Note).register(tag::Entity))
}

/// Returns an empty database.
async fn database() -> Database<MainDb> {
    Database::connect(&options()).await.unwrap()
}

/// Returns a new user.
fn named(name: &str, active: bool) -> user::ActiveModel {
    user::ActiveModel {
        name: Set(name.to_owned()),
        active: Set(active),
        ..Default::default()
    }
}

/// The users.
#[repository(User, MainDb)]
impl UsersRepository {
    /// The size of a page.
    pub const PAGE: u64 = 2;

    /// Returns the users that may sign in.
    pub async fn find_active() -> Result<Vec<User>> {
        self.find(user::Column::Active.eq(true)).await
    }

    /// Adds two users through a helper, one of them active. Returns how many active users there are.
    pub async fn add_two(&self) -> Result<usize> {
        for (name, active) in [("Ada", true), ("Bob", false)] {
            self.add(name, active).await?;
        }
        Ok(self.find_active().await?.len())
    }

    /// Adds one user.
    async fn add(name: &str, active: bool) -> Result<User> {
        self.insert(named(name, active)).await
    }

    /// Returns the names with a query of SeaORM.
    pub async fn names() -> Result<Vec<String>> {
        let users = User::find_all().all(self.connection()).await?;
        Ok(users.into_iter().map(|user| user.name).collect())
    }

    /// Adds a user with SeaORM, without a method of `Repository`.
    pub async fn add_on_connection(name: &str) -> Result<User> {
        Ok(named(name, true).insert(self.connection()).await?)
    }

    /// Returns one page.
    pub async fn page(number: u64) -> Result<Vec<User>> {
        let options = FindOptions::new().order_by_asc(user::Column::Id);
        let options = options.skip(Self::offset(number)).take(Self::PAGE);
        self.find_with(options).await
    }

    /// Returns how many rows come before a page.
    #[must_use]
    pub fn offset(number: u64) -> u64 {
        number * Self::PAGE
    }

    /// Applies a function to every user.
    pub async fn map<T, F: Fn(User) -> T + Send>(apply: F) -> Result<Vec<T>> {
        Ok(self.find_all().await?.into_iter().map(apply).collect())
    }

    /// Exists on another system only.
    #[cfg(any())]
    pub fn never() -> Missing {
        self.missing()
    }
}

// The lock is a statement of the transaction, so it has a block of its own.
impl UsersRepository<DatabaseExecutor<'_>> {
    /// Returns a user whom nobody else can change until the transaction ends.
    pub async fn find_locked(&self, id: i64) -> Result<Option<User>> {
        self.find_one_by_with_lock(user::Column::Id.eq(id), LockMode::PessimisticWrite)
            .await
    }
}

/// How often the module started the repository.
static STARTS: AtomicU32 = AtomicU32::new(0);

#[injectable]
impl OnModuleInit for UsersRepository {
    /// Reads the table, as a hook that fills a cache does.
    async fn on_module_init() -> Result<()> {
        assert_eq!(self.find_active().await?, []);
        STARTS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

/// Names of the methods that another crate would call.
struct Job(&'static str);

/// Stands for what a crate such as `pravel-schedule` has for `#[interval]`.
struct Schedule;

/// Marks a method that runs every so many milliseconds.
fn interval(_milliseconds: u64) -> Schedule {
    Schedule
}

impl Schedule {
    /// Adds a job.
    fn bind<F, Fut>(self, found: &mut Discovered, method: &'static str, _run: F)
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output: Outcome> + Send + 'static,
    {
        found.add(Job(method));
    }
}

#[injectable]
impl UsersRepository {
    /// Removes the users that may not sign in.
    #[interval(1000)]
    pub async fn purge() -> Result<()> {
        self.delete_by(user::Column::Active.eq(false)).await?;
        Ok(())
    }
}

/// The notes, without the deleted ones.
#[repository(Note, MainDb, soft_delete)]
impl NotesRepository {
    /// Adds a note.
    pub async fn add(text: &str) -> Result<Note> {
        let text = Set(text.to_owned());
        self.insert(note::ActiveModel {
            text,
            ..Default::default()
        })
        .await
    }

    /// Returns how many notes SeaORM finds on the connection: all of them, and those that are not deleted.
    pub async fn on_connection() -> Result<(usize, usize)> {
        let all = Note::find_all().all(self.connection()).await?;
        let live = Note::find_not_deleted().all(self.connection()).await?;
        Ok((all.len(), live.len()))
    }

    /// Returns the texts.
    pub async fn texts() -> Result<Vec<String>> {
        Ok(self
            .find_all()
            .await?
            .into_iter()
            .map(|note| note.text)
            .collect())
    }
}

// Exists outside a transaction only, as `with_deleted` of the two connections differ.
impl NotesRepository {
    /// Returns how many notes there are, the deleted ones included.
    pub async fn count_all(&self) -> Result<u64> {
        self.with_deleted().count().await
    }
}

/// The tags, over an entity by hand. Its methods have names of `Repository`, and nothing calls `with_transaction` on
/// another class of this file.
#[repository(tag::Entity, MainDb)]
impl TagsRepository {
    /// Returns the tags in the order of their names. Hides the method of `Repository`.
    pub async fn find_all() -> Result<Vec<tag::Model>> {
        let options = FindOptions::new().order_by_asc(tag::Column::Name);
        (**self).find_with(options).await
    }

    /// Returns the number of tags times ten, from the method that it hides.
    pub async fn count() -> Result<u64> {
        Ok((**self).count().await? * 10)
    }

    /// Adds a tag.
    pub async fn add(name: &str) -> Result<tag::Model> {
        let name = Set(name.to_owned());
        self.insert(tag::ActiveModel {
            name,
            ..Default::default()
        })
        .await
    }
}

/// A class as one of 0.2.0 may be: its `find` has no argument. Every method has a name of `Repository`, one of them
/// with other arguments, and calls the hidden one.
#[repository(User, MainDb)]
impl EnabledUsers {
    /// Returns the users that may sign in. Hides `find`, which takes a condition.
    pub async fn find() -> Result<Vec<User>> {
        (**self).find(user::Active.eq(true)).await
    }

    /// Returns every user, the newest first.
    pub async fn find_all() -> Result<Vec<User>> {
        let mut users = (**self).find_all().await?;
        users.sort_by_key(|user| std::cmp::Reverse(user.id));
        Ok(users)
    }

    /// Returns the user with this name, or `None`.
    pub async fn find_one(name: &str) -> Result<Option<User>> {
        (**self).find_one(user::Name.eq(name)).await
    }
}

/// Names a second database.
pub struct ArchiveDb;

impl ModuleOptions for ArchiveDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns another database in memory.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(options())
    }
}

/// The users of the second database.
#[repository(User, ArchiveDb)]
impl ArchivedUsers {
    /// Returns the names in capitals.
    pub async fn names() -> Result<Vec<String>> {
        let users = self.find_all().await?;
        Ok(users.iter().map(|user| user.name.to_uppercase()).collect())
    }
}

/// `#[injectable]` above the attribute is not needed, and changes nothing.
#[injectable]
#[repository(User, MainDb)]
impl TwiceInjectable {
    /// Returns how many users there are.
    pub async fn total() -> Result<u64> {
        self.count().await
    }
}

/// Provides one class for each database.
#[module(
    imports = [OrmModule<MainDb>, OrmModule<ArchiveDb>],
    providers = [UsersRepository, ArchivedUsers, TwiceInjectable],
    exports = [UsersRepository, ArchivedUsers, TwiceInjectable],
)]
struct TwoDatabases;

/// Two classes over one entity in one module: each has the rows of its own database.
#[tokio::test]
async fn two_databases() {
    let app = Factory::create_application_context::<TwoDatabases>()
        .await
        .unwrap();
    let (users, archived) = (app.get::<UsersRepository>(), app.get::<ArchivedUsers>());
    users.insert(named("Ada", true)).await.unwrap();
    archived.insert(named("Bob", true)).await.unwrap();
    assert_eq!(users.names().await.unwrap(), ["Ada"]);
    assert_eq!(archived.names().await.unwrap(), ["BOB"]);
    let twice = app.get::<TwiceInjectable>();
    assert_eq!(twice.total().await.unwrap(), 1);
}

/// A class with methods in blocks of one connection that have names of `Repository`.
#[repository(User, MainDb)]
impl Bypassed {
    /// Calls the name from the block of every connection.
    pub async fn inside() -> Result<(u64, bool)> {
        Ok((
            self.count().await?,
            self.exists_by(user::Column::Id.gt(0)).await?,
        ))
    }
}

impl Bypassed {
    /// Has the name of a method of `Repository`.
    pub async fn count(&self) -> Result<u64> {
        Ok((**self).count().await? + 100)
    }
}

impl Bypassed<DatabaseExecutor<'_>> {
    /// Has the name of a method of `Repository`, and returns something else.
    pub async fn exists_by(&self, _filter: impl Send) -> Result<&'static str> {
        Ok("own")
    }
}

/// The documented trap: such a method is reached on its own connection only, and never from the block of the attribute.
#[tokio::test]
async fn equal_names_in_a_second_block() {
    let db = database().await;
    let users = Bypassed::from(db.repository());
    let filter = || user::Column::Id.gt(0);
    assert_eq!(users.count().await.unwrap(), 100);
    assert!(!users.exists_by(filter()).await.unwrap());
    assert_eq!(users.inside().await.unwrap(), (0, false));
    db.transaction(async |tx| {
        let users = users.with_transaction(tx);
        assert_eq!(users.count().await?, 0);
        assert_eq!(users.exists_by(filter()).await?, "own");
        assert_eq!(users.inside().await?, (0, false));
        Ok(())
    })
    .await
    .unwrap();
}

/// A class for another system: nothing of it is left.
#[cfg(any())]
#[repository(Missing, MainDb)]
impl Never {}

/// The same with the attributes the other way round.
#[repository(Missing, MainDb)]
#[cfg(any())]
impl Never {}

/// The class of the guide without the macro.
pub mod by_hand {
    use std::{ops::Deref, sync::Arc};

    use super::{MainDb, tag};
    use pravel::{Injectable, Result};
    use pravel_orm::{
        Database, Repository, Transaction,
        prelude::*,
        sea_orm::{DatabaseConnection, DatabaseExecutor},
    };

    /// The tags.
    pub struct TagsByHand<C = DatabaseConnection> {
        inner: Repository<tag::Entity, MainDb, C>,
    }

    impl<C> Deref for TagsByHand<C> {
        type Target = Repository<tag::Entity, MainDb, C>;

        /// Returns the repository with the methods that every table has.
        fn deref(&self) -> &Self::Target {
            &self.inner
        }
    }

    impl<C> From<Repository<tag::Entity, MainDb, C>> for TagsByHand<C> {
        /// Adds the methods of this class to a repository.
        fn from(inner: Repository<tag::Entity, MainDb, C>) -> Self {
            Self { inner }
        }
    }

    impl Injectable for TagsByHand {
        type Dependencies = (Arc<Database<MainDb>>,);

        /// Takes the connection of the database. Never fails.
        async fn inject((database,): Self::Dependencies) -> Result<Self> {
            Ok(Self::from(database.repository()))
        }
    }

    impl TagsByHand {
        /// Returns this repository inside `tx`.
        pub fn with_transaction<'t>(
            &self,
            tx: &'t Transaction<MainDb>,
        ) -> TagsByHand<DatabaseExecutor<'t>> {
            TagsByHand::from(self.inner.with_transaction(tx))
        }
    }

    impl<C: ConnectionTrait> TagsByHand<C> {
        /// Returns the tags in the order of their names.
        pub async fn find_all(&self) -> Result<Vec<tag::Model>> {
            let options = pravel_orm::FindOptions::new().order_by_asc(tag::Column::Name);
            (**self).find_with(options).await
        }

        /// Returns the number of tags times ten.
        pub async fn count(&self) -> Result<u64> {
            Ok((**self).count().await? * 10)
        }

        /// Adds a tag.
        pub async fn add(&self, name: &str) -> Result<tag::Model> {
            let name = Set(name.to_owned());
            self.insert(tag::ActiveModel {
                name,
                ..Default::default()
            })
            .await
        }
    }
}

/// A file with names of its own for what the macro uses.
pub mod names {
    use super::{MainDb, User};
    use pravel_orm::{prelude::repository, sea_orm::DatabaseConnection};

    /// The alias of the guide.
    pub type Repository<E> = pravel_orm::Repository<E, MainDb, DatabaseConnection>;
    /// A result with another error.
    pub type Result<T> = std::result::Result<T, String>;
    /// Has the name of a type in the expansion.
    pub struct Database;
    /// Has the name of a type in the expansion.
    pub struct Transaction;

    /// The users, with an error of this file.
    #[repository(User, MainDb)]
    impl PlainRepository {
        /// Returns how many users there are.
        pub async fn total() -> Result<u64> {
            self.count().await
        }

        /// Hides the method of `Repository`, but in this file only, because it is not `pub`.
        async fn count() -> Result<u64> {
            let count = (**self).count().await;
            count.map(|n| n + 100).map_err(|error| error.to_string())
        }
    }
}

/// Works with the repositories.
#[injectable]
impl UsersService {
    fn constructor(users: UsersRepository, notes: NotesRepository, db: Database<MainDb>);

    /// Writes in a transaction that fails, and then in one that does not. Returns the names.
    pub async fn work() -> Result<Vec<String>> {
        let failed: Result<()> = self
            .db
            .transaction(async |tx| {
                assert_eq!(self.users.with_transaction(tx).add_two().await?, 1);
                self.notes.with_transaction(tx).add("gone").await?;
                Err(ConflictException::new("undo").into())
            })
            .await;
        assert!(failed.is_err());
        assert_eq!(self.users.names().await?, [""; 0]);
        assert_eq!(self.notes.texts().await?, [""; 0]);
        self.db
            .transaction(async |tx| {
                let users = self.users.with_transaction(tx);
                users.add_two().await?;
                users.names().await
            })
            .await
    }
}

/// Answers requests.
#[controller("users")]
impl UsersController {
    fn constructor(service: UsersService, users: UsersRepository);

    /// Returns the names, and how many users are active.
    #[get]
    pub async fn work() -> Result<(Vec<String>, usize)> {
        let names = self.service.work().await?;
        Ok((names, self.users.find_active().await?.len()))
    }
}

/// The jobs that the application found.
static JOBS: Mutex<Vec<&str>> = Mutex::new(Vec::new());

/// Collects the jobs, as the module of a scheduler does.
struct JobsModule;

impl Module for JobsModule {
    type Imports = ();

    /// Creates the module.
    async fn create((): ()) -> Result<Self> {
        Ok(Self)
    }

    /// Asks for the jobs.
    fn configure(self: &Arc<Self>, module: &mut ModuleBuilder) {
        module.collect::<Job, _>(|jobs| {
            JOBS.lock().unwrap().extend(jobs.iter().map(|job| job.0));
            Ok(())
        });
    }
}

/// Provides the repositories. `Repository<User, MainDb>` is not among them.
#[module(
    imports = [OrmModule<MainDb>],
    providers = [UsersRepository, NotesRepository, TagsRepository, TagsByHand],
    exports = [UsersRepository, NotesRepository, TagsRepository, TagsByHand],
)]
struct DataModule;

/// Uses them.
#[module(
    imports = [OrmModule<MainDb>, JobsModule, DataModule],
    controllers = [UsersController],
    providers = [UsersService],
    exports = [UsersRepository],
)]
struct AppModule;

/// RP3, RP5, RP11, RP12: the class in modules, a service and a handler, with a hook and a job. What a failed
/// transaction wrote through a helper is gone, for two repositories at once.
#[tokio::test]
async fn in_an_application() {
    let module = Test::create_testing_module::<AppModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    assert!(STARTS.load(Ordering::Relaxed) >= 1);
    assert!(JOBS.lock().unwrap().contains(&"UsersRepository::purge"));

    let answer = request(&app).get("/users").send().await.unwrap();
    assert_eq!(answer.text(), r#"[["Ada","Bob"],1]"#);
    let users = app.get::<UsersRepository>();
    assert_eq!(users.count().await.unwrap(), 2);
    users.purge().await.unwrap();
    assert_eq!(users.names().await.unwrap(), ["Ada"]);
}

/// RP3, RP10: another instance takes the place of the class, made without a module.
#[tokio::test]
async fn overridden() {
    let other = database().await;
    let users = UsersRepository::from(other.repository());
    users.add("Eve", true).await.unwrap();
    let module = Test::create_testing_module::<AppModule>()
        .override_provider::<UsersRepository>()
        .use_value(Arc::new(users))
        .compile()
        .await
        .unwrap();
    let users: Arc<UsersRepository> = module.get::<UsersRepository>().unwrap();
    assert_eq!(users.names().await.unwrap(), ["Eve"]);
}

/// Takes the plain repository.
async fn total(users: &Repository<User, MainDb>) -> u64 {
    users.count().await.unwrap()
}

/// RP4: the methods of `Repository`, and the class where a plain repository is wanted.
#[tokio::test]
async fn methods_of_the_repository() {
    let db = database().await;
    let users = UsersRepository::from(db.repository());
    let ada = users.insert(named("Ada", true)).await.unwrap();
    assert_eq!(users.find_one_by_id_or_fail(ada.id).await.unwrap(), ada);
    let change = user::ActiveModel {
        name: Set("Eve".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        users.update_by_id(ada.id, change).await.unwrap().name,
        "Eve"
    );
    assert_eq!(total(&users).await, 1);
    users.delete_by_id_or_fail(ada.id).await.unwrap();
    assert_eq!(total(&users).await, 0);
    // A method that is not `pub` hides the one of `Repository` only where it can be seen.
    let plain = PlainRepository::from(db.repository());
    assert_eq!(plain.total().await, Ok(100));
    assert_eq!(plain.count().await.unwrap(), 0);
}

/// RP6: a constant, functions without `self` inside and outside the block, a generic method and a page.
#[tokio::test]
async fn items_of_the_block() {
    let users = UsersRepository::from(database().await.repository());
    users.add_two().await.unwrap();
    users.add("Eve", true).await.unwrap();
    assert_eq!(<UsersRepository>::PAGE, 2);
    assert_eq!(<UsersRepository>::offset(3), 6);
    assert_eq!(users.page(1).await.unwrap().len(), 1);
    let lengths = users.map(|user| user.name.len()).await.unwrap();
    assert_eq!(lengths, [3, 3, 3]);
}

/// RP5, RP12: in a transaction, the methods see rows that are not committed, and one of a second block locks.
#[tokio::test]
async fn in_a_transaction() {
    let db = database().await;
    let users = UsersRepository::from(db.repository());
    let tx: Transaction<MainDb> = db.begin().await.unwrap();
    let inside = users.with_transaction(&tx);
    assert_eq!(inside.add_two().await.unwrap(), 1);
    assert_eq!(inside.names().await.unwrap(), ["Ada", "Bob"]);
    let found = inside.find_locked(1).await.unwrap();
    assert_eq!(found.map(|user| user.name).as_deref(), Some("Ada"));
    // The same through the transaction itself.
    let again = UsersRepository::from(tx.repository());
    assert_eq!(again.find_active().await.unwrap().len(), 1);
    again.add_on_connection("Eve").await.unwrap();
    assert_eq!(inside.names().await.unwrap(), ["Ada", "Bob", "Eve"]);
    drop((inside, again));
    tx.rollback().await.unwrap();
    assert_eq!(users.names().await.unwrap(), [""; 0]);
}

/// RP8: the reads of the class hide deleted rows, outside and inside a transaction, and `with_deleted` shows them.
#[tokio::test]
async fn deleted_rows() {
    let db = database().await;
    let notes = NotesRepository::from(db.soft_delete_repository());
    let first = notes.add("first").await.unwrap();
    let second = notes.add("second").await.unwrap();
    notes.soft_delete_by_id_or_fail(first.id).await.unwrap();
    assert_eq!(notes.texts().await.unwrap(), ["second"]);
    assert_eq!(notes.count_all().await.unwrap(), 2);
    assert_eq!(notes.on_connection().await.unwrap(), (2, 1));
    let _: &SoftDeleteRepository<Note, MainDb> = &notes;
    let _: Repository<Note, MainDb> = notes.with_deleted();

    db.transaction(async |tx| {
        let notes = notes.with_transaction(tx);
        notes.soft_delete_by_id_or_fail(second.id).await?;
        assert_eq!(notes.texts().await?, [""; 0]);
        assert_eq!(notes.with_deleted().count().await?, 2);
        notes.restore_by_id(first.id).await
    })
    .await
    .unwrap();
    assert_eq!(notes.texts().await.unwrap(), ["first"]);
}

/// Asserts, for a class by the macro or by hand, that its `find_all` and `count` win over those of `Repository`, outside
/// and inside a transaction, and that `Repository` does not call them.
macro_rules! own_names {
    ($class:ident) => {{
        let db = database().await;
        let tags = $class::from(db.repository());
        for name in ["b", "a"] {
            tags.add(name).await.unwrap();
        }
        let names =
            |tags: Vec<tag::Model>| tags.into_iter().map(|tag| tag.name).collect::<Vec<_>>();
        assert_eq!(names(tags.find_all().await.unwrap()), ["a", "b"]);
        assert_eq!(names((*tags).find_all().await.unwrap()), ["b", "a"]);
        assert_eq!(tags.count().await.unwrap(), 20);
        let (_, total) = tags.find_and_count(FindOptions::new()).await.unwrap();
        assert_eq!(total, 2);
        db.transaction(async |tx| {
            let tags = tags.with_transaction(tx);
            tags.add("0").await?;
            assert_eq!(names(tags.find_all().await?), ["0", "a", "b"]);
            assert_eq!(tags.count().await?, 30);
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(tags.count().await.unwrap(), 30);
    }};
}

/// RP1, RP7, RP9: methods with names of `Repository`, over an entity by hand, for both forms.
#[tokio::test]
async fn names_of_the_repository() {
    own_names!(TagsRepository);
    own_names!(TagsByHand);
}

/// QY10: a method of the class wins, also with other arguments, and `(**self)` reaches the hidden one, outside and
/// inside a transaction.
#[tokio::test]
async fn own_methods_named_find() {
    let db = database().await;
    let users = EnabledUsers::from(db.repository());
    for (name, active) in [("Ada", true), ("Bob", false)] {
        users.insert(named(name, active)).await.unwrap();
    }
    let names = |users: Vec<User>| users.into_iter().map(|user| user.name).collect::<Vec<_>>();
    assert_eq!(names(users.find().await.unwrap()), ["Ada"]);
    assert_eq!(names(users.find_all().await.unwrap()), ["Bob", "Ada"]);
    assert_eq!(users.find_one("Eve").await.unwrap(), None);
    let hidden = (*users).find(user::Active.eq(false)).await.unwrap();
    assert_eq!(names(hidden), ["Bob"]);
    db.transaction(async |tx| {
        let users = users.with_transaction(tx);
        users.insert(named("Cy", true)).await?;
        assert_eq!(names(users.find().await?), ["Ada", "Cy"]);
        assert_eq!(names(users.find_all().await?), ["Cy", "Bob", "Ada"]);
        assert!(users.find_one("Cy").await?.is_some());
        Ok(())
    })
    .await
    .unwrap();
}

/// Accepts a future that may move to another thread.
fn sendable<T>(future: impl Future<Output = T> + Send) -> impl Future<Output = T> + Send {
    future
}

/// RP11: the futures are `Send`, for each connection.
#[tokio::test]
async fn futures_are_send() {
    let db = database().await;
    let users: UsersRepository<DatabaseConnection> = UsersRepository::from(db.repository());
    assert_eq!(sendable(users.add_two()).await.unwrap(), 1);
    let work = db.transaction(async |tx| {
        let users = users.with_transaction(tx);
        users.add_two().await?;
        users.find_active().await
    });
    assert_eq!(sendable(work).await.unwrap().len(), 2);
}
