//! Migrations and lists of them for the tests of the commands. Every table begins with `cli_`.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use pravel_orm::migrations::*;

/// The `Migration` of a module, under the name of the module. `DeriveMigrationName` takes the name of the file, and
/// these share one.
macro_rules! named {
    ($name:expr) => {
        /// The migration of this module.
        pub struct Migration;

        impl MigrationName for Migration {
            /// Returns the name under which it is recorded.
            fn name(&self) -> &str {
                $name
            }
        }
    };
}

/// A migration that creates one table, and drops it.
macro_rules! table_migration {
    ($module:ident, $table:literal) => {
        /// One migration.
        mod $module {
            use pravel_orm::migrations::*;

            named!(stringify!($module));

            #[async_trait::async_trait]
            impl MigrationTrait for Migration {
                /// Creates the table. Fails when the database does.
                async fn up(&self, manager: &SchemaManager) -> std::result::Result<(), DbErr> {
                    let mut table = Table::create();
                    table.table($table).col(big_pk_auto("id"));
                    manager.create_table(table).await
                }

                /// Drops the table. Fails when the database does.
                async fn down(&self, manager: &SchemaManager) -> std::result::Result<(), DbErr> {
                    manager
                        .drop_table(Table::drop().table($table).to_owned())
                        .await
                }
            }
        }
    };
}

table_migration!(m1_first, "cli_first");
table_migration!(m2_second, "cli_second");

/// A migration that changes something and then fails, and has no `down`.
mod m3_broken {
    use pravel_orm::migrations::*;

    named!("m3_broken");

    #[async_trait::async_trait]
    impl MigrationTrait for Migration {
        /// Always fails, after it created `cli_half`.
        async fn up(&self, manager: &SchemaManager) -> std::result::Result<(), DbErr> {
            let db = manager.get_connection();
            db.execute_unprepared("CREATE TABLE cli_half (id INTEGER)")
                .await?;
            db.execute_unprepared("SELECT * FROM missing").await?;
            Ok(())
        }
    }
}

/// A migration that runs and cannot be taken back.
mod m4_one_way {
    use pravel_orm::migrations::*;

    named!("m4_one_way");

    #[async_trait::async_trait]
    impl MigrationTrait for Migration {
        /// Does nothing.
        async fn up(&self, _manager: &SchemaManager) -> std::result::Result<(), DbErr> {
            Ok(())
        }
    }
}

/// A `Migrator` with the listed migrations.
macro_rules! migrator {
    ($name:ident, $($module:ident),*) => {
        /// The migrations of one test.
        pub struct $name;

        #[async_trait::async_trait]
        impl MigratorTrait for $name {
            /// Returns them, the oldest first.
            fn migrations() -> Vec<Box<dyn MigrationTrait>> {
                vec![$(Box::new($module::Migration)),*]
            }
        }
    };
}

migrator!(Two, m1_first, m2_second);
migrator!(Twice, m1_first, m1_first);
migrator!(One, m1_first);
migrator!(Broken, m1_first, m3_broken);
migrator!(OneWay, m4_one_way);

/// A migration that takes a while on PostgreSQL, so that a second run meets the first.
mod m5_slow {
    use pravel_orm::migrations::*;

    named!("m5_slow");

    #[async_trait::async_trait]
    impl MigrationTrait for Migration {
        /// Waits half a second.
        async fn up(&self, manager: &SchemaManager) -> std::result::Result<(), DbErr> {
            let db = manager.get_connection();
            db.execute_unprepared("SELECT pg_sleep(0.5)").await?;
            Ok(())
        }
    }
}

migrator!(Slow, m1_first, m5_slow);
