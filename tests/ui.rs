//! Misuse of `pravel-orm` without its attributes: every file in `tests/ui` must fail to compile with exactly the errors
//! in its `.stderr` file. It is the harness of the misuse suite of the attributes, run in this folder, so that both are
//! recorded in the same way.

#[path = "../macros/tests/ui.rs"]
mod harness;
