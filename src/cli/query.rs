//! `pravel query`, the counterpart of `typeorm query`: the arguments, where the statement comes from, and text of the
//! database made safe for a terminal. It runs on SQLite only so far, in [`sqlite`].

use std::path::PathBuf;

use url::Url;

use super::Outcome;
use crate::{OrmOptions, connect::Kind};

#[cfg(feature = "sqlite")]
mod sqlite;

/// Where the statement comes from.
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
enum Source {
    /// The argument itself.
    Text(String),
    /// `--file <path>`.
    File(PathBuf),
    /// `-`, the standard input.
    Input,
}

/// The arguments of `query`.
#[derive(Default)]
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
pub(super) struct Request {
    source: Option<Source>,
    write: bool,
    limit: Option<usize>,
    confirm: Option<String>,
}

impl Request {
    /// Reads `arg` when it is an option of `query`, with its value from `rest`, and tells whether it was one. Fails
    /// when the value is missing or wrong, or the option comes twice.
    pub(super) fn option<'a>(
        &mut self,
        arg: &str,
        rest: &mut impl Iterator<Item = &'a String>,
    ) -> Result<bool, String> {
        let mut value = || {
            rest.next()
                .filter(|value| !value.starts_with('-'))
                .ok_or_else(|| format!("`{arg}` needs a value"))
        };
        let is_repeated = match arg {
            "-" => return self.from(Source::Input).map(|()| true),
            "--file" => {
                let path = PathBuf::from(value()?);
                return self.from(Source::File(path)).map(|()| true);
            }
            "--write" => std::mem::replace(&mut self.write, true),
            "--confirm" => self.confirm.replace(value()?.clone()).is_some(),
            "--limit" => {
                let limit = value()?.parse().ok().filter(|&limit| limit > 0);
                let limit = limit.ok_or("`--limit` needs a number above 0")?;
                self.limit.replace(limit).is_some()
            }
            _ => return Ok(false),
        };
        if is_repeated {
            return Err(format!("`{arg}` is given twice"));
        }
        Ok(true)
    }

    /// Takes the statement from an argument. Fails when there is one already.
    pub(super) fn text(&mut self, sql: &str) -> Result<(), String> {
        self.from(Source::Text(sql.to_owned()))
    }

    /// Sets the only source. No text of it repeats the statement.
    fn from(&mut self, source: Source) -> Result<(), String> {
        if self.source.replace(source).is_some() {
            return Err(
                "`query` takes one statement: as one argument in quotes, from `--file` or from `-`"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Takes the value of `--confirm` out, which the commands of the schema have too.
    pub(super) fn take_confirm(&mut self) -> Option<String> {
        self.confirm.take()
    }

    /// Tells whether no argument of `query` was given.
    pub(super) fn is_empty(&self) -> bool {
        self.source.is_none() && !self.write && self.limit.is_none() && self.confirm.is_none()
    }

    /// Checks that the arguments fit together.
    pub(super) fn checked(self) -> Result<Self, String> {
        if self.source.is_none() {
            return Err("`query` needs a statement, `--file <path>` or `-`".to_owned());
        }
        if self.confirm.is_some() && !self.write {
            return Err("`--confirm` belongs to `--write`".to_owned());
        }
        Ok(self)
    }
}

impl Source {
    /// Returns the statement. Fails when it cannot be read, has another encoding than UTF-8 or UTF-16, or is empty.
    #[cfg(feature = "sqlite")]
    fn read(self) -> Result<String, String> {
        let bytes = match self {
            Self::Text(sql) => sql.into_bytes(),
            Self::File(path) => std::fs::read(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?,
            Self::Input => {
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes)
                    .map_err(|error| format!("cannot read the standard input: {error}"))?;
                bytes
            }
        };
        let sql = decode(&bytes)?;
        if sql.trim().is_empty() {
            return Err("the statement is empty".to_owned());
        }
        Ok(sql)
    }
}

/// Returns the text of UTF-8, with or without a byte order mark, or of UTF-16 with one, which PowerShell 5.1 writes.
#[cfg(feature = "sqlite")]
fn decode(bytes: &[u8]) -> Result<String, String> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, odd) = rest.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|&pair| unit(pair)).collect();
        String::from_utf16(&units).ok().filter(|_| odd.is_empty())
    };
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] | rest => std::str::from_utf8(rest).ok().map(str::to_owned),
    };
    text.ok_or_else(|| "the statement is not UTF-8, nor UTF-16 with a byte order mark".to_owned())
}

/// Runs the statement on the database `name`. Only SQLite: on the other kinds nothing is sent, also with `--write`,
/// until reading has been shown to change nothing there.
pub(super) async fn answer(
    request: Request,
    name: &str,
    options: &OrmOptions,
    kind: Kind,
    url: &Url,
) -> Result<Outcome, String> {
    if kind != Kind::Sqlite {
        return Err(format!(
            "`query` is for SQLite only so far: use the client of {} for this database",
            kind.name()
        ));
    }
    #[cfg(feature = "sqlite")]
    return sqlite::answer(request, name, options, url).await;
    // Unreachable in fact: the check of the URL refuses SQLite without its feature.
    #[cfg(not(feature = "sqlite"))]
    {
        let _ = (request, name, options, url);
        Err(crate::OrmError::MissingFeature("sqlite").to_string())
    }
}

/// Tells whether a character can act on a terminal or reorder what is shown.
fn is_unsafe(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Returns `text` with each character that [`is_unsafe`] written as `escape` says.
fn escaped(text: &str, escape: fn(char) -> String) -> String {
    text.chars()
        .map(|c| if is_unsafe(c) { escape(c) } else { c.into() })
        .collect()
}

/// Returns text of the database for a terminal, a value, a name or an error, with nothing in it that acts.
pub(super) fn shown(text: &str) -> String {
    escaped(text, |c| c.escape_default().to_string())
}

/// Returns a line of JSON for a terminal. `serde_json` leaves `DEL`, the controls from U+0080 and the marks of
/// direction as they are: they are escaped here. They only stand in strings.
pub(super) fn json_line(line: &str) -> String {
    // All of them are in the basic plane: one escape each.
    escaped(line, |c| format!("\\u{:04x}", u32::from(c)))
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use super::*;

    /// CO25: UTF-8 with and without a byte order mark and UTF-16 with one are read; other bytes are refused.
    #[test]
    fn the_encodings_of_a_statement() {
        let le = [
            0xff, 0xfe, b'S', 0, b'E', 0, b'L', 0, b'E', 0, b'C', 0, b'T', 0, b' ', 0, 0xe9, 0,
        ];
        let be = [0xfe, 0xff, 0, b'S', 0, b'E'];
        assert_eq!(decode(&le).unwrap(), "SELECT é");
        assert_eq!(decode(&be).unwrap(), "SE");
        assert_eq!(decode("\u{feff}SELECT é".as_bytes()).unwrap(), "SELECT é");
        assert_eq!(decode(b"SELECT 1").unwrap(), "SELECT 1");
        for bytes in [&[0xff_u8, 0xfe, b'S'][..], &[0x80], &[0xfe, 0xff, 0xd8, 0]] {
            assert!(decode(bytes).is_err(), "{bytes:?}");
        }
    }
}
