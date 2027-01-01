# Modern Rust (edition 2024, up to 1.96)

Contents: [Old habit → current form](#old-habit--current-form) · [Edition 2024 changes that bite](#edition-2024-changes-that-bite) · [Examples](#examples)

Read `rust-version` in `Cargo.toml` and run `rustc --version` first. A row applies only if the project's
minimum version reaches it. Anything newer than 1.96 is in `newest-rust.md`.

## Old habit → current form

| Old habit | Current form | Since |
|---|---|---|
| `lazy_static!`, `once_cell::sync::Lazy` | `std::sync::LazyLock`; set once at run time: `OnceLock` | 1.80 / 1.70 |
| `#[async_trait]` on every trait | `async fn` in the trait. Keep the crate only where `dyn Trait` is needed | 1.75 |
| `F: Fn(T) -> Fut, Fut: Future` | `F: AsyncFn(T)` with `async \|x\| { .. }` | 1.85 |
| `#[allow(lint)]` | `#[expect(lint, reason = "..")]`, which warns once it is no longer needed | 1.81 |
| `match x { Some(v) => v, None => return .. }` | `let Some(v) = x else { return .. };` | 1.65 |
| nested `if let` | `if let Some(a) = x && a.ok() && let Some(b) = a.b()` (edition 2024 only) | 1.88 |
| inner `if let` in a match arm | guard: `Some(s) if let Ok(n) = s.parse::<u32>() =>` | 1.95 |
| `assert!(matches!(..))` | `assert_matches!(value, pattern)`, prints the value | 1.96 |
| crate `cfg-if` | `cfg_select!` | 1.95 |
| `windows(2)` with `w[0]`, `w[1]` | `array_windows()` with `\|[a, b]\|` | 1.94 |
| `chunks_exact(4)` with indexes | `as_chunks::<4>()` gives `&[[T; 4]]` and the rest | 1.88 |
| `split_at_mut` to borrow two elements | `get_disjoint_mut([i, j])` on slices and `HashMap` | 1.86 |
| filter, collect, then remove | `extract_if` on `Vec` / `HashMap` / `BTreeMap` | 1.87 / 1.88 / 1.91 |
| `as_any()` helper on a trait | trait upcasting: `&dyn Sub` coerces to `&dyn Super` | 1.86 |
| wrapper struct only to implement `Display` | `std::fmt::from_fn(\|f\| ..)` | 1.93 |
| `opt.map_or(true, f)` | `opt.is_none_or(f)` | 1.82 |
| `Duration::from_secs(5 * 60)` | `Duration::from_mins(5)` | 1.91 |
| crate `fs2` / `fd-lock`, `os_pipe`, `num_cpus` | `File::lock`, `std::io::pipe`, `thread::available_parallelism` | 1.89 / 1.87 / 1.59 |
| `crossbeam::scope` | `std::thread::scope` | 1.63 |
| `std::i32::MAX` | `i32::MAX` | 1.43 |
| `addr_of!(x)` | `&raw const x`, `&raw mut x` | 1.82 |

## Edition 2024 changes that bite

- `-> impl Trait` captures every lifetime in scope. To promise less, write `-> impl Iterator<Item = u32> + use<>`.
- Temporaries in the tail expression and in an `if let` condition drop earlier. A `MutexGuard` in
  `if let Some(x) = m.lock().unwrap().get()` is released before `else` runs. In `match` it still lives to the end.
- `extern` blocks are `unsafe extern "C" { .. }`; `#[no_mangle]` is `#[unsafe(no_mangle)]`.
- `std::env::set_var` and `remove_var` are `unsafe`. In tests pass the configuration as a value instead.
- An `unsafe fn` body needs its own `unsafe {}` blocks (lint `unsafe_op_in_unsafe_fn`).
- `gen` is a reserved word; `rand` renamed its methods for that reason.
- Resolver 3 picks dependency versions that fit `rust-version`, so set that field.

Migrate with `cargo fix --edition`, then set `edition = "2024"`, then run tests: the drop order changes can
alter behaviour without a compile error.

## Examples

### Flat control flow: `let else`, let chains, `if let` guard

```rust
use std::collections::HashMap;

/// Reads `limit` from a query. Missing means 50, out of range or not a number is an error.
fn limit(query: &HashMap<String, String>) -> Result<u32, String> {
    let Some(raw) = query.get("limit") else {
        return Ok(50);
    };
    match raw.trim() {
        "" => Ok(50),
        text if let Ok(n) = text.parse::<u32>() && (1..=200).contains(&n) => Ok(n),
        other => Err(format!("limit must be 1 to 200, got {other:?}")),
    }
}

let query = |v: &str| HashMap::from([("limit".to_owned(), v.to_owned())]);
assert_eq!(limit(&HashMap::new()), Ok(50));
assert_eq!(limit(&query(" 20 ")), Ok(20));
assert!(limit(&query("900")).is_err());
```

### Shared state that is computed once

```rust
use std::collections::HashMap;
use std::sync::LazyLock;

static VAT_RATES: LazyLock<HashMap<&'static str, u32>> =
    LazyLock::new(|| HashMap::from([("DE", 19), ("AT", 20), ("CH", 8)]));

assert_eq!(VAT_RATES.get("DE"), Some(&19));
```

### Slices without index arithmetic

```rust
// Pairs of neighbours as arrays: no w[0], no bounds check.
let prices = [10, 12, 11, 15];
let rises = prices.array_windows().filter(|[a, b]| b > a).count();
assert_eq!(rises, 2);

// Fixed-size blocks: each block is a real [u8; 4].
let (words, rest) = [1u8, 0, 0, 0, 2, 0, 0, 0, 9].as_chunks::<4>();
let values: Vec<u32> = words.iter().map(|w| u32::from_le_bytes(*w)).collect();
assert_eq!((values, rest), (vec![1, 2], &[9u8][..]));

// Two mutable borrows of one slice, checked at run time.
let mut stock = [5, 0, 7];
if let Ok([from, to]) = stock.get_disjoint_mut([0, 1]) {
    *from -= 2;
    *to += 2;
}
assert_eq!(stock, [3, 2, 7]);

// Slice patterns describe the shape of the data.
fn command<'a>(words: &[&'a str]) -> Option<(&'a str, usize)> {
    match words {
        ["get", key] => Some((*key, 0)),
        ["set", key, values @ ..] => Some((*key, values.len())),
        _ => None,
    }
}
assert_eq!(command(&["set", "k", "a", "b"]), Some(("k", 2)));
```

### Take elements out while keeping the rest

```rust
let mut jobs = vec![("a", 3), ("b", 0), ("c", 1)];
let done: Vec<_> = jobs.extract_if(.., |(_, left)| *left == 0).collect();
assert_eq!(done, [("b", 0)]);
assert_eq!(jobs, [("a", 3), ("c", 1)]);
```

### Async closures borrow from their surroundings

```rust
async fn retry<T, E>(times: u32, op: impl AsyncFn(u32) -> Result<T, E>) -> Result<T, E> {
    let mut attempt = 1;
    loop {
        match op(attempt).await {
            Err(_) if attempt < times => attempt += 1,
            result => return result,
        }
    }
}

# #[tokio::main]
# async fn main() {
let name = String::from("report");
let result = retry(3, async |n| if n < 3 { Err("busy") } else { Ok(format!("{name} after {n}")) }).await;
assert_eq!(result.as_deref(), Ok("report after 3"));
# }
```

### Format without a wrapper type or a temporary `String`

```rust
use std::fmt;

fn euros(cents: i64) -> impl fmt::Display {
    fmt::from_fn(move |f| {
        let sign = if cents < 0 { "-" } else { "" };
        let abs = cents.unsigned_abs();
        write!(f, "{sign}{},{:02} €", abs / 100, abs % 100)
    })
}

assert_eq!(format!("{}", euros(-1999)), "-19,99 €");
```

### `expect` instead of `allow`

```rust
#[expect(clippy::too_many_arguments, reason = "mirrors the SQL function one to one")]
fn record_payment(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8) -> u32 {
    [a, b, c, d, e, f, g, h].into_iter().map(u32::from).sum()
}
assert_eq!(record_payment(1, 1, 1, 1, 1, 1, 1, 1), 8);
```
