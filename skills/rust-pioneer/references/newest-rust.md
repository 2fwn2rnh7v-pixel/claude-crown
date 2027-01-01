# Newest Rust (1.97 to 1.101)

Source: the official `RELEASES.md`, read 2027-01-01. Stable that day: **1.101.0** (2026-12-24). Use these only if
`rustc --version` and the project's `rust-version` allow it. Check later versions in
`https://github.com/rust-lang/rust/blob/main/RELEASES.md` instead of guessing.

## Language and library

| Since | New | Replaces |
|---|---|---|
| 1.98 | `bool::ok_or`, `bool::ok_or_else` | `if !cond { return Err(..) }`, `cond.then_some(()).ok_or(..)` |
| 1.98 | `Option::map_or_default`, `Result::map_or_default` | `.map(f).unwrap_or_default()` |
| 1.98 | `str::strip_circumfix` | `strip_prefix` followed by `strip_suffix` |
| 1.98 | integer `format_into(&mut NumBuffer)` | crate `itoa` |
| 1.98 | `f64::algebraic_add` and others | fast-math intrinsics; lets float sums vectorize, result may vary |
| 1.99 | `String::from_utf8_lossy_owned` | `String::from_utf8_lossy(&v).into_owned()` |
| 1.100 | never type `!` in any position; `Infallible` is an alias for it | `Infallible` in new code |
| 1.100 | `core::mem::DropGuard` | crate `scopeguard` |
| 1.100 | `str::trim_prefix`, `trim_suffix` | `s.strip_prefix(p).unwrap_or(s)` |
| 1.100 | `Box::map`, `Rc::map`, `Arc::map`; `Vec::from_fn` | unbox, change, box again |
| 1.100 | custom allocators (`Allocator`, `Vec::new_in`) | nightly `allocator_api`, `allocator-api2` |
| 1.101 | `<[T]>::split_once`, `Vec::try_remove`, `String::into_chars` | `position` plus slicing, a length check plus `remove` |
| 1.101 | `#[optimize(size)]`, `#[optimize(speed)]` per function | a separate crate with its own profile |

## Cargo

| Since | Setting | Effect |
|---|---|---|
| 1.97 | `build.warnings = "deny"` (env `CARGO_BUILD_WARNINGS`) | fails CI on warnings without `RUSTFLAGS=-Dwarnings`, which rebuilds all dependencies |
| 1.100 | `[lints.cargo] unused_dependencies = "warn"` | built-in check for unused dependencies |
| 1.100 | `registry.global-min-publish-age = "7 days"` in `.cargo/config.toml` | ignores versions younger than that, unless already in `Cargo.lock`. Cheap protection against hijacked releases |
| 1.101 | `profile.trim-paths` | removes local paths from panic messages and debug info |

Upgrade notes: 1.97.0 and 1.98.0 had miscompilations fixed in 1.97.1 and 1.98.1, 1.99.0 one for FFI `bool` in
1.99.1. Never pin to those `.0` versions. From 1.100 on, intermediate build files have a new layout: read
artifact paths from `cargo build --message-format=json`, not from fixed folders.

## Example

```rust
use std::mem::DropGuard;

#[derive(Debug, PartialEq)]
enum OrderError {
    Empty,
    BadLine,
}

/// `[3xBolt]` becomes (3, "Bolt").
fn order_line(text: &str) -> Result<(u32, &str), OrderError> {
    (!text.is_empty()).ok_or(OrderError::Empty)?;
    let inner = text.strip_circumfix("[", "]").ok_or(OrderError::BadLine)?;
    let (count, name) = inner.split_once('x').ok_or(OrderError::BadLine)?;
    Ok((count.parse().map_err(|_| OrderError::BadLine)?, name))
}

assert_eq!(order_line("[3xBolt]"), Ok((3, "Bolt")));
assert_eq!(order_line(""), Err(OrderError::Empty));

// Cleanup that also runs on `?` and on panic.
let mut log = Vec::new();
{
    let mut guard = DropGuard::new(&mut log, |log| log.push("closed"));
    guard.push("working");
}
assert_eq!(log, ["working", "closed"]);

// A function that never returns fits everywhere.
fn run_forever(stop_after: u32) -> Result<!, &'static str> {
    let mut rounds = 0;
    loop {
        rounds += 1;
        if rounds == stop_after {
            return Err("connection lost");
        }
    }
}
let Err(reason) = run_forever(3);
assert_eq!(reason, "connection lost");
```
