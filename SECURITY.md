# Security policy

## Supported versions

`pravel-orm` is in development and has no stable release. Only the latest state of the `main` branch gets security fixes.

## Report a vulnerability

Please do not open a public issue. Use [private vulnerability reporting](https://github.com/praveldev/orm/security/advisories/new) on GitHub, which only the maintainers can read. Include:

- what an attacker can do, and what they need for it
- the smallest program or request that shows it
- the commit, the features you use and the version of Rust

We confirm the report, tell you whether we can reproduce it, and agree with you on when to publish it. You are named in the advisory unless you prefer not to be.

## What counts

Examples: the password of a database URL or private data of a row in an answer, an error or a log, a transaction that is committed although it failed, and TLS that is not used although it was asked for.
