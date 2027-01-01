# Testing

Contents: [What to use](#what-to-use) · [Examples](#examples) · [Commands](#commands)

## What to use

| Want to prove | Use |
|---|---|
| one rule, private function | `#[cfg(test)] mod tests` in the same file |
| public interface | `tests/*.rs`. For a fast build one file `tests/it/main.rs` with modules |
| example in the docs still runs | doctest |
| something must **not** compile | doctest `compile_fail`; exact error text: `trybuild` |
| a rule for all inputs (round trip, never panics, order does not matter) | `proptest` |
| parser for foreign data | `cargo fuzz` (nightly), start from `proptest` cases |
| large output (JSON, HTML, report) | `insta` snapshots, reviewed, not blindly accepted |
| HTTP server | `tower::ServiceExt::oneshot` on the router, no port |
| HTTP client | `wiremock` |
| SQL | real Postgres: `#[sqlx::test]`, `testcontainers` |
| timeouts, retries, intervals | `#[tokio::test(start_paused = true)]` |
| own atomics or locks | `loom` |
| `unsafe` | `cargo +nightly miri test` |
| do the tests notice a bug | `cargo mutants` |

Rules: `unwrap` is fine in tests. Test behaviour, not private structure. For each bug first a red test. For each permission one test that it is
refused and one that it is allowed. Give a helper that asserts `#[track_caller]`. No `sleep` to wait for something.

## Examples

### Table with a name per case, and property test

```rust
use proptest::prelude::*;

fn format_cents(cents: u64) -> String {
    format!("{},{:02}", cents / 100, cents % 100)
}

fn parse_cents(text: &str) -> Option<u64> {
    let (euros, cents) = text.split_once(',')?;
    if cents.len() != 2 || !text.bytes().all(|b| b.is_ascii_digit() || b == b',') {
        return None;
    }
    euros.parse::<u64>().ok()?.checked_mul(100)?.checked_add(cents.parse().ok()?)
}

// In a test module: #[test] fn parses_amounts()
for (name, input, expected) in [
    ("normal", "12,34", Some(1234)),
    ("one decimal", "12,3", None),
    ("sign in the cents", "1,+5", None),
    ("too large", "99999999999999999999,00", None),
] {
    assert_eq!(parse_cents(input), expected, "{name}");
}

// In a test module put #[test] above each function.
proptest! {
    fn what_we_print_we_can_read(cents: u64) {
        prop_assert_eq!(parse_cents(&format_cents(cents)), Some(cents));
    }
    fn foreign_text_never_panics(text in ".*") {
        let _ = parse_cents(&text);
    }
}
what_we_print_we_can_read();
foreign_text_never_panics();
```

Commit the files in `proptest-regressions/`: they hold the cases found.

### Time without waiting

```rust
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout};

async fn with_backoff<T>(op: impl AsyncFn() -> Option<T>) -> Option<T> {
    for seconds in [1, 2, 4] {
        if let Some(value) = op().await {
            return Some(value);
        }
        sleep(Duration::from_secs(seconds)).await;
    }
    None
}

// In a test module: #[tokio::test(start_paused = true)]
# #[tokio::main(flavor = "current_thread", start_paused = true)]
# async fn main() {
let start = Instant::now(); // tokio's Instant, not the one from std
assert_eq!(with_backoff(async || None::<()>).await, None);
assert_eq!(start.elapsed(), Duration::from_secs(7)); // takes microseconds in real time

assert!(timeout(Duration::from_secs(1), std::future::pending::<()>()).await.is_err());
# }
```

### Swap a dependency without a mock library

Ask for the ability as a closure or a small trait; the test passes its own.

```rust
fn is_expired(valid_until: u64, now: impl Fn() -> u64) -> bool {
    now() > valid_until
}

assert!(is_expired(100, || 101));
assert!(!is_expired(100, || 100));
```

## Commands

```bash
cargo test                       # unit, integration, doctests
cargo test name -- --nocapture   # one test with its output
cargo nextest run                # faster, one process per test. Does NOT run doctests: add cargo test --doc
cargo llvm-cov                   # coverage
```

Parallel tests share the process, its environment variables and the current folder. Pass config in and use `tempfile::tempdir()`.
