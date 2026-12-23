# Changelog

`pravel-orm` follows [Semantic Versioning](https://semver.org). Before 1.0, a new minor version may break code, and its entry says what to write instead.

## Unreleased

- An application no longer needs `sea-orm` in its manifest: `use pravel_orm::prelude::*;` is enough for the file of an entity.
- New cargo features of `pravel-orm`: `with-chrono`, `with-time`, `with-uuid`, `with-json`, `with-rust_decimal`, `with-bigdecimal` and `mock`. None is on by default. The `macros` of SeaORM are now always on.
- An application that declares `sea-orm` 2.x needs no change. If you remove `sea-orm = "2"` from your manifest, you also lose its default features, among them `with-chrono`, `with-uuid` and `with-json`: name the ones you need on `pravel-orm`. Types of columns implement serde only with `with-json` too. `stream` is not forwarded: to call `.stream(..)`, keep `sea-orm` in your manifest.

## 0.1.0

- The first version, for [pravel](https://github.com/praveldev/pravel) 0.1.0.
