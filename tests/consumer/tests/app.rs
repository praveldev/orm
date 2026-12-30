//! OR-26 and OR-27: an application without `sea-orm` in its manifest, with the preludes of `pravel` and `pravel-orm`
//! in one file.

mod entities;

use entities::{
    label::{Label, label},
    post::{self, Entity as Post, Status},
    tag::{self, Entity as Tag},
    user::{self, Entity as User},
};
use pravel::Value;
use pravel::{ModuleOptions, prelude::*};
use pravel_orm::{OrmOptions, prelude::*};

/// The main database.
pub struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(
            OrmOptions::new("sqlite::memory:").migrations_run(|db| async move {
                for statement in [
                    "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
                    "CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users (id), \
                     title TEXT NOT NULL, status TEXT NOT NULL)",
                    "CREATE TABLE labels (id INTEGER PRIMARY KEY, post_id INTEGER NOT NULL REFERENCES posts (id))",
                    "CREATE TABLE tags (id INTEGER PRIMARY KEY, label TEXT NOT NULL)",
                ] {
                    db.execute_unprepared(statement).await?;
                }
                Ok(())
            }),
        )
    }
}

/// The module of the database.
pub type DatabaseModule = pravel_orm::OrmModule<MainDb>;

/// A repository of the database.
pub type Repository<E> = pravel_orm::Repository<E, MainDb>;

/// The users and what they write.
#[injectable]
impl BlogService {
    /// Takes the repositories and the database.
    fn constructor(
        users: Repository<User>,
        posts: Repository<Post>,
        tags: Repository<Tag>,
        db: pravel_orm::Database<MainDb>,
    );

    /// Returns the titles of `author` with plain SQL. Fails when the database does.
    pub async fn titles_of(&self, author: &user::Model) -> Result<Vec<Title>> {
        self.db
            .query(
                "SELECT title FROM posts WHERE user_id = ?",
                [author.id.into()],
            )
            .await
    }

    /// Inserts a user. Fails when the database does.
    pub async fn register(&self, name: &str) -> Result<user::Model> {
        let user = user::ActiveModel {
            name: Set(name.to_owned()),
            ..Default::default()
        };
        self.users.insert(user).await
    }

    /// Inserts a draft of `author`. Fails when the database does.
    pub async fn write(&self, author: &user::Model, title: &str) -> Result<post::Model> {
        let post = post::ActiveModel {
            user_id: Set(author.id),
            title: Set(title.to_owned()),
            status: Set(Status::Draft),
            ..Default::default()
        };
        self.posts.insert(post).await
    }

    /// Publishes a post. Fails when the database does.
    pub async fn publish(&self, post: post::Model) -> Result<post::Model> {
        let mut post = post.into_active_model();
        post.status = Set(Status::Published);
        self.posts.update(post).await
    }

    /// Returns the posts that readers see. Fails when the database does.
    pub async fn published(&self) -> Result<Vec<post::Model>> {
        self.posts
            .find_by(post::Column::Status.eq(Status::Published))
            .await
    }

    /// Returns every post of `author`. Fails when the database does.
    pub async fn posts_of(&self, author: &user::Model) -> Result<Vec<post::Model>> {
        Ok(author
            .find_related(Post)
            .all(self.users.connection())
            .await?)
    }

    /// Returns the author of `post`, or `None`. Fails when the database does.
    pub async fn author_of(&self, post: &post::Model) -> Result<Option<user::Model>> {
        Ok(post.find_related(User).one(self.posts.connection()).await?)
    }

    /// Inserts a tag and returns it as the JSON value of `pravel`. Fails when the database does.
    pub async fn tag(&self, label: &str) -> Result<Value> {
        let tag = tag::ActiveModel {
            label: Set(label.to_owned()),
            ..Default::default()
        };
        Ok(Value::from(self.tags.insert(tag).await?.label))
    }
}

/// The posts, next to the alias `Repository` of this file.
#[repository(Post, MainDb)]
impl PostsRepository {
    /// Returns the posts that readers see. Fails when the database does.
    pub async fn published() -> Result<Vec<post::Model>> {
        self.find_by(post::Column::Status.eq(Status::Published))
            .await
    }
}

/// The module of the blog.
#[module(
    imports = [DatabaseModule],
    providers = [BlogService, PostsRepository, Repository<User>, Repository<Post>, Repository<Tag>],
    exports = [BlogService, PostsRepository],
)]
pub struct BlogModule;

/// A row of plain SQL, with the derive of the prelude.
#[derive(Debug, PartialEq, FromQueryResult)]
pub struct Title {
    title: String,
}

/// OR-41: `FromQueryResult` is derived with both preludes and without `sea-orm` in the manifest.
#[tokio::test]
async fn plain_sql_needs_no_sea_orm_of_its_own() -> Result<()> {
    let app = Factory::create_application_context::<BlogModule>().await?;
    let blog = app.get::<BlogService>();
    let ada = blog.register("Ada").await?;
    blog.write(&ada, "First").await?;

    assert_eq!(
        blog.titles_of(&ada).await?,
        [Title {
            title: "First".to_owned()
        }]
    );
    Ok(())
}

/// Entities, their relations and an enum work through `pravel-orm` alone, on SQLite in memory.
#[tokio::test]
async fn an_application_needs_no_sea_orm_of_its_own() -> Result<()> {
    let app = Factory::create_application_context::<BlogModule>().await?;
    let blog = app.get::<BlogService>();

    let ada = blog.register("Ada").await?;
    let first = blog.write(&ada, "First").await?;
    let second = blog.write(&ada, "Second").await?;
    assert_eq!(blog.published().await?, []);

    let first = blog.publish(first).await?;
    assert_eq!(first.status, Status::Published);
    assert_eq!(blog.published().await?, std::slice::from_ref(&first));
    assert_eq!(blog.posts_of(&ada).await?, [first, second.clone()]);
    assert_eq!(blog.author_of(&second).await?, Some(ada));
    assert_eq!(blog.tag("rust").await?, Value::from("rust"));
    Ok(())
}

/// EN17: `#[entity]` works through `pravel-orm` alone, also with a relation to an entity by hand.
#[tokio::test]
async fn an_entity_needs_no_sea_orm_of_its_own() -> Result<()> {
    let app = Factory::create_application_context::<BlogModule>().await?;
    let blog = app.get::<BlogService>();
    let ada = blog.register("Ada").await?;
    let post = blog.write(&ada, "First").await?;

    let labels = blog.db.repository::<Label>();
    let row = label::ActiveModel {
        post_id: Set(post.id),
        ..Default::default()
    };
    let label = labels.insert(row).await?;
    let connection = labels.connection();
    assert_eq!(
        post.find_related(Label).all(connection).await?,
        std::slice::from_ref(&label)
    );
    assert_eq!(label.find_related(Post).one(connection).await?, Some(post));
    Ok(())
}

/// RP13: `#[repository]` works through `pravel-orm` alone, over an entity by hand and inside a transaction.
#[tokio::test]
async fn a_repository_needs_no_sea_orm_of_its_own() -> Result<()> {
    let app = Factory::create_application_context::<BlogModule>().await?;
    let blog = app.get::<BlogService>();
    let posts = app.get::<PostsRepository>();
    let ada = blog.register("Ada").await?;
    let post = blog.write(&ada, "First").await?;
    assert_eq!(posts.published().await?, []);

    let change = post::ActiveModel {
        status: Set(Status::Published),
        ..Default::default()
    };
    let published = blog
        .db
        .transaction(async |tx| {
            let posts = posts.with_transaction(tx);
            posts.update_by_id(post.id, change).await?;
            posts.published().await
        })
        .await?;
    assert_eq!(published, posts.published().await?);
    assert_eq!(published.len(), 1);
    Ok(())
}
