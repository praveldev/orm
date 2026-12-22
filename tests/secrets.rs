//! The table of URLs that cannot be used (OR-2, OR-X7 to OR-X12), and that no part of a URL gets into an error, a
//! log, `Debug` or an answer (OR-23).

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use common::{MainDb, capture_log, log};
use pravel::{Factory, ModuleOptions, prelude::*};
use pravel_orm::{Database, OrmError, OrmModule, OrmOptions};

/// The password of every URL of this file, which must appear nowhere.
const MARKER: &str = "s3cret-marker";

/// Connects to `url`, which must fail, and returns the error after checking that nothing printed it in full.
/// The second value is how often a connection was attempted.
async fn failure(url: &str) -> (OrmError, u32) {
    let attempts = Arc::new(AtomicU32::new(0));
    let counted = attempts.clone();
    let options = OrmOptions::new(url)
        .retry_attempts(2)
        .retry_delay(Duration::from_millis(1))
        .acquire_timeout(Duration::from_millis(50))
        .connect_options(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
    let debug = format!("{options:?} {options:#?}");
    assert!(!debug.contains(MARKER), "{debug}");
    let error = Database::<MainDb>::connect(&options).await.unwrap_err();
    let text = format!("{error} {error:?} {error:#?}");
    assert!(!text.contains(MARKER), "{url}: {text}");
    let error = error.downcast_ref::<OrmError>().unwrap().clone();
    // One call of `connect_options` is not an attempt: the one that looks for the ping.
    (error, attempts.load(Ordering::SeqCst).saturating_sub(1))
}

/// OR-X7: a URL of no known scheme fails at once.
#[tokio::test]
async fn an_unknown_scheme() {
    capture_log();
    for url in [
        "mongodb://ada:s3cret-marker@localhost/db",
        "s3cret-marker",
        "",
    ] {
        let (error, attempts) = failure(url).await;
        assert_eq!(
            error.to_string(),
            "the URL of the database must start with `postgres://`, `mysql://` or `sqlite:`"
        );
        assert_eq!(attempts, 0);
    }
    assert!(!log().contains(MARKER), "{}", log());
}

/// OR-X8: a driver that is not built fails at once, and names its feature.
#[cfg(not(all(feature = "postgres", feature = "mysql")))]
#[tokio::test]
async fn a_feature_that_is_off() {
    let table = [
        #[cfg(not(feature = "postgres"))]
        ("postgres", "PostgreSQL", "postgres"),
        #[cfg(not(feature = "postgres"))]
        ("postgresql", "PostgreSQL", "postgres"),
        #[cfg(not(feature = "mysql"))]
        ("mysql", "MySQL", "mysql"),
    ];
    for (scheme, title, feature) in table {
        let (error, attempts) = failure(&format!("{scheme}://ada:{MARKER}@localhost/db")).await;
        assert_eq!(
            error.to_string(),
            format!("pravel-orm was built without {title}: enable its feature `{feature}`")
        );
        assert_eq!(attempts, 0);
    }
}

/// OR-X9: a URL that cannot be parsed fails at once, with the reason of `url` and a hint about passwords.
#[cfg(all(feature = "postgres", feature = "mysql"))]
#[tokio::test]
async fn a_url_that_cannot_be_parsed() {
    capture_log();
    for url in [
        "postgres://ada:s3cret-marker@localhost:port/db",
        "postgres://ada:s3cret-marker/x@localhost/db",
        "mysql://ada:s3cret-marker#x@localhost/db",
    ] {
        let (error, attempts) = failure(url).await;
        assert_eq!(
            error.to_string(),
            "the URL of the database is not valid: invalid port number. Characters such as `/`, `#` and `@` in a \
             password are written as `%2F`, `%23` and `%40`",
            "{url}"
        );
        assert_eq!(attempts, 0);
    }
    assert!(!log().contains(MARKER), "{}", log());
}

/// OR-X10: an option that the driver refuses fails after one attempt, without the text of the driver.
#[tokio::test]
async fn an_option_the_driver_refuses() {
    capture_log();
    let urls = [
        "sqlite://s3cret-marker.db?mode=s3cret-marker",
        "sqlite::memory:?password=s3cret-marker",
        #[cfg(feature = "postgres")]
        "postgres://ada:s3cret-marker@localhost/db?sslmode=s3cret-marker",
        #[cfg(feature = "mysql")]
        "mysql://ada:s3cret-marker@localhost/db?ssl-mode=s3cret-marker",
    ];
    for url in urls {
        let (error, attempts) = failure(url).await;
        assert_eq!(
            error.to_string(),
            "the URL of the database has an option that the driver does not accept",
            "{url}"
        );
        assert_eq!(attempts, 1);
    }
    assert!(!log().contains(MARKER), "{}", log());
}

/// OR-X12: a URL that demands TLS fails at once without the feature `tls`.
#[cfg(all(feature = "postgres", feature = "mysql", not(feature = "tls")))]
#[tokio::test]
async fn tls_without_its_feature() {
    for url in [
        "postgres://ada:s3cret-marker@localhost/db?sslmode=require",
        "postgres://ada:s3cret-marker@localhost/db?sslmode=VERIFY-FULL",
        "mysql://ada:s3cret-marker@localhost/db?ssl-mode=REQUIRED",
    ] {
        let (error, attempts) = failure(url).await;
        assert_eq!(
            error.to_string(),
            "the URL asks for TLS: enable the feature `tls` of pravel-orm"
        );
        assert_eq!(attempts, 0);
    }
}

/// OR-23: a server that cannot be reached is logged and reported without the password.
#[cfg(any(feature = "postgres", feature = "mysql"))]
#[tokio::test]
async fn a_server_that_is_not_there() {
    capture_log();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let urls = [
        #[cfg(feature = "postgres")]
        format!("postgres://ada:{MARKER}@127.0.0.1:{port}/db"),
        #[cfg(feature = "mysql")]
        format!("mysql://ada:{MARKER}@127.0.0.1:{port}/db"),
    ];
    for url in urls {
        let (error, attempts) = failure(&url).await;
        assert!(matches!(error, OrmError::Connect(_)), "{error:?}");
        assert_eq!(attempts, 2);
    }
    assert!(log().contains("Unable to connect to the database `MainDb`"));
    assert!(!log().contains(MARKER), "{}", log());
}

/// A marker whose SQLite file cannot be opened; its path holds the password of the test.
struct SecretDb;

impl ModuleOptions for SecretDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns options that fail after two attempts.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OrmOptions::new("sqlite:///s3cret-marker/s3cret-marker.db")
            .retry_attempts(2)
            .retry_delay(Duration::from_millis(1))
            .logging(true))
    }
}

/// A module on that database.
#[module(imports = [OrmModule<SecretDb>])]
struct SecretModule;

/// OR-23: the error of the whole start has no part of the URL either.
#[tokio::test]
async fn the_error_of_the_start_has_no_url() {
    capture_log();
    let error = Factory::create_application_context::<SecretModule>()
        .await
        .err()
        .unwrap();
    let text = format!("{error} {error:?}");
    assert!(!text.contains(MARKER), "{text}");
    assert!(!log().contains(MARKER), "{}", log());
}
