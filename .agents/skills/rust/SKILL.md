---
name: rust
description: Write or review Rust in this repository with current idioms and the checks CI runs. Pass "update OLD NEW" after bun rust-update to review a toolchain update.
---

# rust

The compiler version is the one in `rust-toolchain.toml`. It is newer than what you were trained
on, so trust the compiler and the table below over memory.

## Write this

Each row compiles on the pinned version, and none of the lints enabled here enforces it, so nothing
else will tell you. "Used in" is a place to copy from. "Due in" still has the old form. Change it
only when your task already touches it.

| Write | Instead of | Since | Example |
|---|---|---|---|
| `text.trim_prefix("www.")` | `text.strip_prefix("www.").unwrap_or(text)` | 1.100 | Due in `diesel_signals.rs` |
| `std::mem::DropGuard::new(dir, remove)` | A closure run on the spot, with the cleanup after it | 1.100 | Due in `extract_rar_entry` |
| `assert_matches!(value, Pattern)`, imported from `std` | `assert!(matches!(value, Pattern))`, which does not print the value. The value needs `Debug` | 1.96 | Due in most tests, such as `api_tests.rs` |
| `cfg_select! { windows => { a } _ => { b } }` | The same statement twice under opposite `cfg` attributes | 1.95 | Due in `launchers/mod.rs` |
| `Duration::from_mins(30)` | `Duration::from_secs(30 * 60)` | 1.91 | Due in `mod_index.rs` |
| `list.extract_if(.., due)` | An index loop around `remove(i)` | 1.87 | Used in `install.rs`, due in `staging_tokens.rs` |
| `async \|x\| ...` with an `AsyncFn` bound | `\|x\| async move { ... }` with a second type parameter | 1.85 | Closure used in `api.rs`, no `AsyncFn` bound here yet |
| `#[expect(lint, reason = "...")]` | `#[allow(lint)]`, which stays after it stops applying | 1.81 | Due in `install.rs` |
| `static X: LazyLock<T>` | A function around `OnceLock::get_or_init` with a fixed value | 1.80 | Used in `games.rs`, due in `download.rs` |

Both crates are on edition 2021, so let chains (`if let Some(x) = a && b`) do not compile.

## Check

From `apps/desktop/src-tauri`, `cargo check --locked` and one filtered `cargo test` are enough
while working. Before finishing, run what CI runs:

```sh
export CARGO_BUILD_WARNINGS=deny
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo check --locked --release --workspace --lib --bins
cargo test --locked --workspace
```

- A Stop hook, `apps/desktop/scripts/rust-check.mts`, runs rustfmt and
  Clippy on uncommitted changes, including ones that are not yours.
- The tests rewrite generated files such as `src/shared/bindings.ts`. CI fails if that leaves a diff.
- The archive picker tests refuse a RAM-backed temp folder. If `/tmp` is tmpfs, point `TMPDIR` at
  a folder on disk.
- Code behind `cfg(windows)` is not compiled on Linux. Say so instead of calling it checked.

## Review a toolchain update

`bun rust-update` moves the pin and installs the toolchain. Then, for every version after OLD up
to NEW:

1. Read the [Rust](https://doc.rust-lang.org/releases.html),
   [Cargo](https://doc.rust-lang.org/cargo/CHANGELOG.html) and
   [Clippy](https://github.com/rust-lang/rust-clippy/blob/master/CHANGELOG.md) release notes.
2. Compare the lint lists of `rustup run OLD clippy-driver -W help` and the same for NEW. Run the
   new lints that are off by default once with `-W`, and propose those that find real problems.
3. Run the checks above and fix what the new version reports.
4. Search the code for the old form of each feature that fits. A feature with no call site here
   gets no row.
5. Update the table. Delete rows Clippy now enforces, correct the examples, and keep at most 15.
6. Report what was adopted, what was declined and why. Leave larger conversions to their own pull
   request.
