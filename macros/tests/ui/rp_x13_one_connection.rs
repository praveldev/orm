//! RP-X13: methods that do not exist for every connection.

use pravel_orm::{LockMode, prelude::*};

/// One note.
#[entity("notes")]
pub struct Note {
    #[primary_key]
    pub id: i64,
    #[delete_date]
    pub deleted_at: Option<ChronoDateTimeUtc>,
}

/// Names the database.
pub struct MainDb;

/// The notes.
#[repository(Note, MainDb, soft_delete)]
impl Notes {
    /// Locks outside a transaction.
    pub async fn lock(id: i64) -> pravel::Result<Option<Note>> {
        self.find_one_by_with_lock(note::Column::Id.eq(id), LockMode::PessimisticWrite).await
    }

    /// Reads deleted rows.
    pub async fn all() -> pravel::Result<Vec<Note>> {
        self.with_deleted().find_all().await
    }
}

/// Is never reached.
fn main() {}
