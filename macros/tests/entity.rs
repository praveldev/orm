//! `#[entity]`: rows, queries and relations on SQLite in memory.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]
#![deny(missing_docs, unused, unreachable_pub, clippy::all)]

use pravel::{ModuleOptions, Value, prelude::*};
use pravel_orm::{
    Database, EntityTarget, OrmOptions, Repository, SoftDeleteRepository,
    prelude::*,
    sea_orm::{
        DbBackend, EntityName, ExprTrait, Iterable, JoinType, LoaderTrait, QueryOrder, QuerySelect,
        QueryTrait, RelationTrait,
    },
};
use serde::{Deserialize, Serialize};

use blog::{Note, NoteTag, Tag, note, note_tag, tag};
use people::{Team, User, team, user};

/// The tables of people.
pub mod people {
    use super::*;

    /// A state, private to the module of the row.
    #[derive(
        Clone, Copy, Debug, PartialEq, Eq, Hash, EnumIter, DeriveActiveEnum, Serialize, Deserialize,
    )]
    #[sea_orm(rs_type = "String", db_type = "Text")]
    // With the schemas of `pravel-orm`, a type of a column needs one of its own.
    #[derive(pravel_orm::__private::schemars::JsonSchema)]
    #[schemars(crate = "pravel_orm::__private::schemars")]
    pub enum Status {
        /// May sign in.
        #[sea_orm(string_value = "active")]
        Active,
        /// May not sign in.
        #[sea_orm(string_value = "blocked")]
        Blocked,
    }

    /// One user.
    #[entity("users")]
    #[derive(Clone, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct User {
        /// The key.
        #[primary_key]
        pub id: i64,
        /// The name.
        #[unique]
        #[serde(rename = "fullName")]
        pub name: String,
        /// The state.
        pub status: self::Status,
    }

    impl User {
        /// Tells whether the user may sign in.
        #[must_use]
        pub fn is_active(&self) -> bool {
            self.status == Status::Active
        }
    }

    /// A team, whose key is a text. Two entities are in this file.
    #[entity("teams")]
    pub struct Team {
        /// The key.
        #[primary_key(auto_increment = false)]
        pub code: String,
    }
}

/// The tables of what people write, in a file with names of its own.
pub mod blog {
    use super::people::User;
    use pravel_orm::prelude::*;

    /// A result of this file, which the derives do not see.
    pub type Result<T> = std::result::Result<T, String>;

    /// Has the name of a type in the prelude.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DateTime;

    /// Returns a value of the two types of this file.
    pub fn own_names() -> Result<DateTime> {
        Ok(DateTime)
    }

    /// A note of a user.
    #[entity("notes")]
    pub struct Note {
        /// The key.
        #[primary_key]
        pub id: i64,
        /// The user who wrote it.
        #[belongs_to(User, on_delete = Cascade, on_update = NoAction)]
        pub user_id: i64,
        /// The time of the deletion.
        #[delete_date]
        pub deleted_at: Option<ChronoDateTimeUtc>,
    }

    /// A tag.
    #[entity]
    pub struct Tag {
        /// The key.
        #[primary_key]
        pub id: i64,
    }

    /// A tag of a note.
    #[entity]
    pub struct NoteTag {
        /// The note.
        #[primary_key]
        #[belongs_to(Note)]
        pub note_id: i64,
        /// The tag.
        #[primary_key]
        #[belongs_to(self::Tag)]
        pub tag_id: i64,
    }

    impl Related<tag::Entity> for note::Entity {
        /// Joins the tags of a note.
        fn to() -> RelationDef {
            note_tag::Relation::Tag.def()
        }

        /// Goes through the table between them.
        fn via() -> Option<RelationDef> {
            Some(note_tag::Relation::Note.def().rev())
        }
    }
}

/// An entity as SeaORM asks for it.
mod country {
    use pravel_orm::prelude::*;

    /// One country.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "countries")]
    pub struct Model {
        /// The key.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The code.
        #[sea_orm(unique)]
        pub iso_code: String,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
use country::Entity as Country;

/// Private, with two relations to one table, one to itself, and one to a column that is not the key.
#[entity]
struct Category {
    #[primary_key]
    id: i64,
    #[belongs_to(User)]
    author_id: i64,
    #[belongs_to(User, on_delete = SetNull)]
    last_edited_by: Option<i64>,
    #[belongs_to(Category)]
    parent_id: Option<i64>,
    #[belongs_to(Country, to = iso_code)]
    country: String,
}

/// Has settings of SeaORM, a keyword, and a delete date with a longer name.
#[entity("things", hooks)]
#[sea_orm(comment = "All things")]
pub(crate) struct Type {
    #[primary_key]
    pub(crate) id: i64,
    #[sea_orm(column_name = "kind", column_type = "Text", default_value = "none")]
    r#type: String,
    pub(self) size: i64,
    #[delete_date]
    moved_to_trash_at: Option<ChronoDateTimeUtc>,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for r#type::ActiveModel {
    /// Doubles the size.
    async fn before_save<C: ConnectionTrait>(mut self, _: &C, _: bool) -> Result<Self, DbErr> {
        if let Set(size) = self.size {
            self.size = Set(size * 2);
        }
        Ok(self)
    }
}

/// Rows whose names are hard: those of the prelude and of the generated module, and paths to the file above.
pub(crate) mod names {
    use super::*;

    /// Has the name of a type in the prelude, and a target one module above.
    #[entity]
    pub(super) struct Date {
        #[primary_key]
        pub(super) id: i64,
        #[belongs_to(super::people::User)]
        pub(super) user_id: Option<i64>,
    }

    /// Has the name of another one.
    #[entity]
    pub(super) struct Condition {
        #[primary_key]
        pub(super) id: i64,
    }

    /// Has the name of the row in every generated module.
    #[entity]
    pub(super) struct Model {
        #[primary_key]
        pub(super) id: i64,
        #[belongs_to(Model)]
        pub(super) parent_id: Option<i64>,
    }

    /// Refers to it.
    #[entity]
    pub(super) struct Car {
        #[primary_key]
        pub(super) id: i64,
        #[belongs_to(self::Model)]
        pub(super) model_id: i64,
    }
}

/// Two tables that refer to each other.
mod clubs {
    use pravel_orm::prelude::*;

    /// Is a member of a club.
    #[entity("members")]
    pub(crate) struct Member {
        #[primary_key]
        pub(crate) id: i64,
        #[belongs_to(Club, on_delete = SetNull)]
        pub(crate) club_id: Option<i64>,
    }

    /// Has a leader. `find_related` gives the members, since the field of the leader leaves out `Related`.
    #[entity("clubs")]
    pub(crate) struct Club {
        #[primary_key]
        pub(crate) id: i64,
        #[belongs_to(Member, related = false, on_delete = SetNull)]
        pub(crate) leader_id: Option<i64>,
    }
}
use clubs::{Club, Member, club, member};

/// Has two fields to one table, of which one is `Related`.
#[entity]
struct Loan {
    #[primary_key]
    id: i64,
    #[belongs_to(User)]
    reader_id: i64,
    #[belongs_to(User, related = false)]
    clerk_id: i64,
}

/// Leaves out columns that are not compiled.
#[entity]
struct Draft {
    #[primary_key]
    id: i64,
    #[cfg(any())]
    #[belongs_to(User)]
    user_id: i64,
    #[cfg(any())]
    #[delete_date]
    deleted_at: Option<ChronoDateTimeUtc>,
}

/// The database of the tests.
pub struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(options())
    }
}

/// Returns the options of a database in memory with every table of this file.
fn options() -> OrmOptions {
    OrmOptions::new("sqlite::memory:").synchronize(|schema| {
        schema
            .register(NoteTag)
            .register(Note)
            .register(Tag)
            .register(Category)
            .register(User)
            .register(Team)
            .register(Country)
            .register(Type)
            .register(Member)
            .register(Club)
            .register(names::Model)
            .register(names::Car)
            .register(names::Date)
            .register(names::Condition)
            .register(Loan)
            .register(Draft)
    })
}

/// Returns a new database.
async fn database() -> Database<MainDb> {
    Database::connect(&options()).await.unwrap()
}

/// Inserts an active user called `name`.
async fn add_user(db: &Database<MainDb>, name: &str) -> User {
    let user = user::ActiveModel {
        name: Set(name.to_owned()),
        status: Set(people::Status::Active),
        ..Default::default()
    };
    db.repository::<User>().insert(user).await.unwrap()
}

/// Inserts a note of `user`.
async fn add_note(db: &Database<MainDb>, user: &User) -> Note {
    let note = note::ActiveModel {
        user_id: Set(user.id),
        ..Default::default()
    };
    db.repository::<Note>().insert(note).await.unwrap()
}

/// EN1, EN3, EN4: the name of the struct is the row, with its own functions and derives.
#[tokio::test]
async fn the_name_is_the_row() {
    let db = database().await;
    let ada = add_user(&db, "Ada").await;
    let expected = User {
        id: 1,
        name: "Ada".to_owned(),
        status: people::Status::Active,
    };
    assert_eq!(ada, expected);
    assert!(ada.is_active());
    let json: Value = r#"{ "id": 1, "fullName": "Ada", "status": "Active" }"#
        .parse()
        .unwrap();
    assert_eq!(User::deserialize(json).unwrap(), ada);
    assert_eq!(std::collections::HashSet::from([ada.clone(), ada]).len(), 1);
    assert_eq!(blog::own_names(), Ok(blog::DateTime));
}

/// EN2, EN6 and EN10: the names of tables and columns, and the settings of SeaORM.
#[test]
fn names_and_settings() {
    assert_eq!(NoteTag.table_name(), "note_tag");
    assert_eq!(User.table_name(), "users");
    assert_eq!(Type.table_name(), "things");
    assert_eq!(Type.comment(), Some("All things"));
    let column = r#type::Column::Type;
    assert_eq!(column.to_string(), "kind");
    let expected = ColumnType::Text.def().default_value("none");
    assert_eq!(column.def(), expected);
    assert_eq!(
        user::Column::Name.def(),
        ColumnType::string(None).def().unique()
    );
}

/// EN7: a hook of the user runs, on a private row with a private field.
#[tokio::test]
async fn hooks_run() {
    let db = database().await;
    let row = r#type::ActiveModel {
        size: Set(2),
        ..Default::default()
    };
    let row = db.repository::<Type>().insert(row).await.unwrap();
    assert_eq!((row.id, row.r#type.as_str(), row.size), (1, "none", 4));
    let things = db.soft_delete_repository::<Type>();
    assert!(things.soft_delete_by_id(row.id).await.unwrap());
    let row = things.with_deleted().find_one_by_id(row.id).await.unwrap();
    assert!(row.unwrap().moved_to_trash_at.is_some());
}

/// EN9: a key that is not generated, and one of two columns.
#[tokio::test]
async fn keys() {
    let db = database().await;
    let teams = db.repository::<Team>();
    let team = team::ActiveModel {
        code: Set("core".to_owned()),
    };
    teams.insert(team).await.unwrap();
    let found = Team::find_by_id("core").one(teams.connection()).await;
    assert_eq!(found.unwrap().unwrap().code, "core");

    let ada = add_user(&db, "Ada").await;
    let note = add_note(&db, &ada).await;
    let tags = db.repository::<Tag>();
    let tag = tags.insert(tag::ActiveModel { id: Set(5) }).await.unwrap();
    let link = NoteTag {
        note_id: note.id,
        tag_id: tag.id,
    };
    let links = db.repository::<NoteTag>();
    links.insert(link.clone()).await.unwrap();
    let found = links.find_one_by_id((note.id, tag.id)).await.unwrap();
    assert_eq!(found, Some(link));
    // Many to many, with `Related` by hand.
    let c = db.connection();
    assert_eq!(note.find_related(Tag).all(c).await.unwrap(), [tag]);
    assert_eq!(note_tag::Relation::iter().count(), 2);
}

/// EN12 and EN13: one attribute is enough for both directions, and the foreign key is in the database.
#[tokio::test]
async fn relations_in_both_directions() {
    let db = database().await;
    let c = db.connection();
    let ada = add_user(&db, "Ada").await;
    let eve = add_user(&db, "Eve").await;
    let note = add_note(&db, &ada).await;
    assert_eq!(
        ada.find_related(Note).all(c).await.unwrap(),
        std::slice::from_ref(&note)
    );
    assert_eq!(
        note.find_related(User).one(c).await.unwrap(),
        Some(ada.clone())
    );
    let users = vec![ada.clone(), eve];
    let loaded = users.load_many(Note, c).await.unwrap();
    assert_eq!(loaded, [vec![note.clone()], vec![]]);
    let owners = vec![note.clone()].load_one(User, c).await.unwrap();
    assert_eq!(owners, [Some(ada.clone())]);
    let without = User::find_all()
        .left_join(Note)
        .filter(note::Column::Id.is_null())
        .all(c)
        .await;
    assert_eq!(without.unwrap()[0].name, "Eve");
    db.repository::<User>().delete_by_id(ada.id).await.unwrap();
    assert_eq!(db.repository::<Note>().count().await.unwrap(), 0);
}

/// EN12 to EN14: two relations to one table and one to the table itself are used through `Relation`.
#[tokio::test]
async fn relations_by_their_names() {
    let db = database().await;
    let ada = add_user(&db, "Ada").await;
    let eve = add_user(&db, "Eve").await;
    let country = country::ActiveModel {
        iso_code: Set("VN".to_owned()),
        ..Default::default()
    };
    db.repository::<Country>().insert(country).await.unwrap();
    let categories: Repository<Category, MainDb> = db.repository();
    let category = |parent_id| category::ActiveModel {
        author_id: Set(ada.id),
        last_edited_by: Set(Some(eve.id)),
        parent_id: Set(parent_id),
        country: Set("VN".to_owned()),
        ..Default::default()
    };
    let root = categories.insert(category(None)).await.unwrap();
    let child = categories.insert(category(Some(root.id))).await.unwrap();
    let c = db.connection();
    let editors = Category::find_by_id(child.id)
        .select_only()
        .column(user::Column::Name)
        .join(JoinType::InnerJoin, category::Relation::LastEditedBy.def())
        .into_tuple::<String>()
        .all(c)
        .await;
    assert_eq!(editors.unwrap(), ["Eve"]);
    let children = Category::find_all()
        .join_as(
            JoinType::InnerJoin,
            category::Relation::Parent.def(),
            "parent",
        )
        .filter(Expr::col(("parent", category::Column::AuthorId)).eq(ada.id))
        .all(c)
        .await;
    assert_eq!(children.unwrap(), std::slice::from_ref(&child));
    // A target by hand, joined by a column that is not its key.
    let country = child.find_related(Country).one(c).await.unwrap().unwrap();
    assert_eq!((country.id, country.iso_code), (1, child.country));
    // `SetNull`.
    db.repository::<User>().delete_by_id(eve.id).await.unwrap();
    let root = categories.find_one_by_id(root.id).await.unwrap().unwrap();
    assert_eq!(
        (root.author_id, root.last_edited_by, root.parent_id),
        (ada.id, None, None)
    );
}

/// EN11 and EN19: a deleted row is hidden, and the row starts queries.
#[tokio::test]
async fn soft_delete_and_queries() {
    let db = database().await;
    let ada = add_user(&db, "Ada").await;
    let note = add_note(&db, &ada).await;
    let notes = db.soft_delete_repository::<Note>();
    let c = notes.connection();
    notes.soft_delete_by_id_or_fail(note.id).await.unwrap();
    assert_eq!(notes.count().await.unwrap(), 0);
    assert_eq!(Note::find_not_deleted().all(c).await.unwrap(), []);
    let found = Note::find_by_id(note.id).one(c).await.unwrap().unwrap();
    assert!(found.deleted_at.is_some());
    assert!(notes.restore_by_id(note.id).await.unwrap());
    let joined = Note::find_not_deleted()
        .inner_join(User)
        .filter(user::Column::Name.eq("Ada"))
        .one(c)
        .await;
    assert_eq!(joined.unwrap(), Some(note));
}

/// Has the names of what `find` takes, which its module does not mean.
mod conditions {
    use pravel_orm::prelude::*;

    /// Is not the trait of SeaORM.
    pub(crate) trait IntoCondition {}
    impl IntoCondition for i64 {}

    /// Is not that of SeaORM either.
    pub(crate) trait QueryFilter {}
    impl QueryFilter for i64 {}

    /// Takes a value with both traits of this file.
    pub(crate) fn take(value: impl IntoCondition + QueryFilter) {
        drop(value);
    }

    /// A rule.
    #[entity("rules")]
    pub(crate) struct Rule {
        #[primary_key]
        pub(crate) id: i64,
    }
}

/// Returns the SQL of a query with its values.
fn sql(query: impl QueryTrait) -> String {
    query.build(DbBackend::Sqlite).to_string()
}

/// QY5, QY6 and QY8: the functions of the row are the queries of its entity, whose `find` takes no argument.
#[test]
fn queries_are_those_of_the_entity() {
    use conditions::{Rule, rule};
    conditions::take(1_i64);
    let condition = || note::UserId.eq(1).or(note::Id.gt(5));
    let long = note::Entity::find().filter(condition());
    assert_eq!(sql(Note::find(condition())), sql(long));
    assert_eq!(sql(Note::find_all()), sql(note::Entity::find()));
    let by_hand = Country::find().filter(country::Column::Id.eq(1));
    assert!(sql(by_hand).ends_with("WHERE \"countries\".\"id\" = 1"));
    assert!(sql(Rule::find(rule::Id.eq(1))).ends_with("WHERE \"rules\".\"id\" = 1"));
}

/// QY1, QY2, QY5, QY6 and QY9: conditions of each kind, what may follow them, and deleted rows, which are returned.
#[tokio::test]
async fn conditions_select_rows() {
    let db = database().await;
    let c = db.connection();
    let ada = add_user(&db, "Ada").await;
    let eve = add_user(&db, "Eve").await;
    let mut notes = Vec::new();
    for user in [&ada, &ada, &eve] {
        notes.push(add_note(&db, user).await);
    }
    let ids = async |query: Select<note::Entity>| {
        let rows = query.order_by_asc(note::Id).all(c).await.unwrap();
        rows.into_iter().map(|row| row.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(Note::find_all()).await, [1, 2, 3]);
    assert_eq!(ids(Note::find(note::UserId.eq(ada.id))).await, [1, 2]);
    let absent = Condition::all().add_option(None::<Expr>);
    assert_eq!(ids(Note::find(absent)).await, [1, 2, 3]);
    assert_eq!(ids(Note::find(Condition::any())).await, [0; 0]);
    let any = Condition::any()
        .add(note::Id.eq(1))
        .add(note::UserId.eq(eve.id));
    assert_eq!(ids(Note::find(any.clone())).await, [1, 3]);
    // A second condition narrows the first one.
    let both = Note::find(any).filter(note::UserId.eq(ada.id));
    assert_eq!(ids(both).await, [1]);
    let last = Note::find(note::UserId.eq(ada.id))
        .order_by_desc(note::Id)
        .limit(1);
    assert_eq!(ids(last).await, [2]);
    let joined = Note::find(user::Name.eq("Eve")).inner_join(User);
    assert_eq!(joined.one(c).await.unwrap().unwrap().id, 3);
    let users = vec![ada, eve];
    let loaded = users.load_many(Note::find_all(), c).await.unwrap();
    assert_eq!(loaded.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);

    let live = db.soft_delete_repository::<Note>();
    assert!(live.soft_delete_by_id(1).await.unwrap());
    assert_eq!(ids(Note::find(note::Id.eq(1))).await, [1]);
    assert_eq!(ids(Note::find_not_deleted()).await, [2, 3]);
}

/// Two tables refer to each other: both keys are in the database, `find_related` has one meaning, and the other
/// relation is joined by its name.
#[tokio::test]
async fn tables_that_refer_to_each_other() {
    let db = database().await;
    let c = db.connection();
    let clubs = db.repository::<Club>();
    let members = db.repository::<Member>();
    let club = clubs
        .insert(club::ActiveModel {
            id: Set(1),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut inserted = Vec::new();
    for _ in 0..2 {
        let row = member::ActiveModel {
            club_id: Set(Some(club.id)),
            ..Default::default()
        };
        inserted.push(members.insert(row).await.unwrap());
    }
    let leader = inserted[1].clone();
    let mut change = club.into_active_model();
    change.leader_id = Set(Some(leader.id));
    let club = clubs.update(change).await.unwrap();

    assert_eq!(club.find_related(Member).all(c).await.unwrap(), inserted);
    let of_leader = leader.find_related(Club).one(c).await.unwrap();
    assert_eq!(of_leader.unwrap(), club);
    let leaders = Club::find_all()
        .join(JoinType::InnerJoin, club::Relation::Leader.def())
        .select_also(Member)
        .all(c)
        .await;
    assert_eq!(leaders.unwrap(), [(club, Some(leader.clone()))]);
    let led = Member::find_all()
        .join(JoinType::InnerJoin, club::Relation::Leader.def().rev())
        .all(c)
        .await;
    assert_eq!(led.unwrap(), std::slice::from_ref(&leader));

    for (table, other) in [("members", "clubs"), ("clubs", "members")] {
        let keys: Vec<(String, String)> = db
            .query_tuples(
                "SELECT \"table\", on_delete FROM pragma_foreign_key_list(?)",
                [table.into()],
            )
            .await
            .unwrap();
        assert_eq!(keys, [(other.to_owned(), "SET NULL".to_owned())]);
    }
    members.delete_by_id(leader.id).await.unwrap();
    assert_eq!(clubs.find_all().await.unwrap()[0].leader_id, None);
}

/// With `related = false` on one of two fields, `find_related` uses the other.
#[tokio::test]
async fn one_of_two_relations_is_related() {
    let db = database().await;
    let ada = add_user(&db, "Ada").await;
    let eve = add_user(&db, "Eve").await;
    let row = loan::ActiveModel {
        reader_id: Set(ada.id),
        clerk_id: Set(eve.id),
        ..Default::default()
    };
    let loan = db.repository::<Loan>().insert(row).await.unwrap();
    let c = db.connection();
    assert_eq!(loan.find_related(User).one(c).await.unwrap(), Some(ada));
    assert_eq!(eve.find_related(Loan).all(c).await.unwrap(), []);
    assert_eq!((loan.id, loan.clerk_id), (1, eve.id));
}

/// Names of the prelude and of the generated module, and columns that are not compiled.
#[tokio::test]
async fn hard_names_and_conditions() {
    use names::{Car, Condition, Date, Model, car, date, model};
    let db = database().await;
    let c = db.connection();
    let ada = add_user(&db, "Ada").await;
    let row = date::ActiveModel {
        user_id: Set(Some(ada.id)),
        ..Default::default()
    };
    let row = db.repository::<Date>().insert(row).await.unwrap();
    assert_eq!((row.id, row.user_id), (1, Some(ada.id)));
    assert_eq!(row.find_related(User).one(c).await.unwrap(), Some(ada));
    let condition = Condition { id: 3 };
    let condition = db.repository::<Condition>().insert(condition).await;
    assert_eq!(condition.unwrap().id, 3);

    let row = model::ActiveModel {
        id: Set(7),
        ..Default::default()
    };
    let row = db.repository::<Model>().insert(row).await.unwrap();
    let car = car::ActiveModel {
        model_id: Set(row.id),
        ..Default::default()
    };
    let car = db.repository::<Car>().insert(car).await.unwrap();
    assert_eq!((car.id, row.id, row.parent_id), (1, 7, None));
    assert_eq!(car.model_id, 7);
    assert_eq!(car.find_related(Model).one(c).await.unwrap(), Some(row));

    assert_eq!(draft::Column::iter().count(), 1);
    assert_eq!(draft::Relation::iter().count(), 0);
    let draft = db.repository::<Draft>().insert(Draft { id: 1 }).await;
    assert_eq!(draft.unwrap().id, 1);
}

/// Works on users and their notes.
#[injectable]
impl NotesService {
    fn constructor(
        users: Repository<User, MainDb>,
        notes: SoftDeleteRepository<Note, MainDb>,
        db: Database<MainDb>,
    );

    /// Writes a user with a note in one transaction, and returns both.
    async fn register(name: String) -> Result<(User, Note)> {
        self.db
            .transaction(async |tx| {
                let user = user::ActiveModel {
                    name: Set(name),
                    status: Set(people::Status::Blocked),
                    ..Default::default()
                };
                let user = self.users.with_transaction(tx).insert(user).await?;
                let note = note::ActiveModel {
                    user_id: Set(user.id),
                    ..Default::default()
                };
                let note = self.notes.with_transaction(tx).insert(note).await?;
                assert_eq!(
                    tx.repository::<user::Entity>().find_all().await?,
                    std::slice::from_ref(&user)
                );
                Ok((user, note))
            })
            .await
    }
}

/// Provides the service.
#[module(
    imports = [pravel_orm::OrmModule<MainDb>],
    providers = [NotesService, Repository<User, MainDb>, SoftDeleteRepository<Note, MainDb>],
    exports = [NotesService],
)]
struct NotesModule;

/// EN11 and EN15: the row is what an application injects.
#[tokio::test]
async fn repositories_of_rows_are_injected() {
    let app = Factory::create_application_context::<NotesModule>();
    let service = app.await.unwrap().get::<NotesService>();
    let (user, note) = service.register("Ada".to_owned()).await.unwrap();
    assert!(!user.is_active());
    assert_eq!(service.notes.find_all().await.unwrap(), [note]);
}

/// The entity of a row, for a function that is generic over what a repository takes.
fn table<T: EntityTarget>() -> String {
    T::Entity::default().table_name().to_owned()
}

/// `EntityTarget` is the same for the row and the entity.
#[test]
fn rows_and_entities_are_targets() {
    assert_eq!(table::<User>(), table::<user::Entity>());
    assert_eq!(table::<Country>(), "countries");
}
