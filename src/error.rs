//! Why a database cannot be used.

use std::{error::Error, fmt};

/// Why a database cannot be used. No text contains the URL, the user or the password.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrmError {
    /// The URL cannot be used: unknown scheme, not a URL, or an option the driver refuses. Holds the whole text.
    InvalidUrl(String),
    /// The URL needs a cargo feature of `pravel-orm` that is off: `postgres`, `mysql`, `sqlite` or `tls`.
    MissingFeature(&'static str),
    /// The database cannot be reached after the last attempt. Holds the whole text.
    Connect(String),
    /// A pool of another kind of database was asked for. Holds the name of the kind that was asked for.
    WrongDatabase(&'static str),
}

impl fmt::Display for OrmError {
    /// Writes the text of the mistake, in the words of the spec.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(text) | Self::Connect(text) => f.write_str(text),
            Self::MissingFeature("tls") => {
                f.write_str("the URL asks for TLS: enable the feature `tls` of pravel-orm")
            }
            Self::MissingFeature(feature) => write!(
                f,
                "pravel-orm was built without {}: enable its feature `{feature}`",
                feature_title(feature)
            ),
            Self::WrongDatabase(kind) => write!(f, "this database is not {kind}"),
        }
    }
}

impl Error for OrmError {}

/// Returns how a database is written in text, from the name of its cargo feature.
fn feature_title(feature: &str) -> &str {
    match feature {
        "postgres" => "PostgreSQL",
        "mysql" => "MySQL",
        "sqlite" => "SQLite",
        other => other,
    }
}
