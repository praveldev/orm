//! `Database::ping` in a `HealthCheckAttempt` of `pravel-terminus`.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Db, MainDb};
use pravel::prelude::*;
use pravel_orm::OrmModule;
use pravel_terminus::{HealthCheckAttempt, HealthCheckResult, HealthCheckService, TerminusModule};
use pravel_testing::{Test, request};
use serde_json::{Value, json};

/// The health route of an application with a database.
#[controller("health")]
impl HealthController {
    /// Takes the health service and the database.
    fn constructor(health: HealthCheckService, db: Db);

    /// Asks the database for a sign of life.
    #[get]
    pub async fn check() -> Result<HealthCheckResult> {
        self.health
            .check([HealthCheckAttempt::new("database", self.db.ping())])
            .await
    }
}

/// The application of the test.
#[module(imports = [OrmModule<MainDb>, TerminusModule], controllers = [HealthController])]
struct AppModule;

/// The check is up while the pool is open, and down with "Health check failed" after closing it.
#[tokio::test]
async fn ping_in_a_health_check() {
    let module = Test::create_testing_module::<AppModule>()
        .compile()
        .await
        .unwrap();
    let db = module.get::<Db>().unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    let agent = request(&app);

    let up = agent.get("/health").send().await.unwrap();
    assert_eq!(up.status, StatusCode::OK);
    let body = up.json::<Value>().unwrap();
    assert_eq!(body["status"], json!("ok"), "{body}");
    assert_eq!(body["details"]["database"]["status"], json!("up"), "{body}");

    db.connection().close_by_ref().await.unwrap();
    let down = agent.get("/health").send().await.unwrap();
    assert_eq!(down.status, StatusCode::SERVICE_UNAVAILABLE);
    let body = down.json::<Value>().unwrap();
    assert_eq!(
        body["details"]["database"]["status"],
        json!("down"),
        "{body}"
    );
    assert_eq!(
        body["details"]["database"]["message"],
        json!("Health check failed"),
        "{body}"
    );
}
