# Performance

Contents: [Order of work](#order-of-work) · [Measure](#measure) · [Allocations](#allocations) · [Memory layout](#memory-layout) · [Parallel](#parallel) · [Build profile](#build-profile)

## Order of work

1. Build with `--release`. Debug numbers mean nothing.
2. Profile. Name the function that costs the time.
3. Fix in this order: algorithm and number of queries → I/O (buffering) → allocations → memory layout → threads → SIMD.
4. Measure again, same input. Keep the change only if the number is better. Report both numbers.

Until step 2 points at it, write the clear version. Clear iterator code is usually fast already.

## Measure

| Question | Tool |
|---|---|
| where does the time go | `samply record target/release/app` (all systems), `cargo flamegraph` |
| is A faster than B | `divan` or `criterion` in `benches/`, with `std::hint::black_box` |
| who allocates | `dhat`; on Linux `heaptrack` |
| whole program | `hyperfine 'old' 'new'` |
| what fills the binary | `cargo bloat --release --crates` |
| what slows the build | `cargo build --timings` |
| async: what blocks | `tokio-console` |

A profiler needs symbols: `[profile.profiling] inherits = "release"`, `debug = true`.

## Allocations

```rust
use std::fmt::Write as _;

/// Borrowed view: parsing a line copies nothing.
#[derive(Debug, PartialEq)]
struct LogLine<'a> {
    level: &'a str,
    message: &'a str,
}

fn parse(line: &str) -> Option<LogLine<'_>> {
    let (level, message) = line.split_once(": ")?;
    Some(LogLine { level, message })
}

/// One buffer for everything. `+= &format!(..)` would allocate per row.
fn report(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for LogLine { level, message } in text.lines().filter_map(parse) {
        if level == "ERROR" {
            writeln!(out, "- {message}").expect("writing to a String cannot fail");
        }
    }
    out
}

assert_eq!(report("INFO: up\nERROR: disk full\n"), "- disk full\n");
```

- Reading many lines: `read_line(&mut line)` with `line.clear()` per round, not `lines()`.
- Files and sockets: `BufReader` / `BufWriter`. Call `flush()` and check its error; `Drop` swallows it.
- Many `println!`: take `std::io::stdout().lock()` once and wrap it in `BufWriter`.
- Known size: `with_capacity`. `collect` already knows it from `ExactSizeIterator`.
- Shared read-only text: `Arc<str>`. Cloning then costs one atomic add.
- No `collect()` between two iterator steps.
- Only the best k: `select_nth_unstable`. Equal elements do not matter: `sort_unstable`. Expensive key: `sort_by_cached_key`.
- Hash maps with small trusted keys: `rustc-hash` or `foldhash`. Keep the default hasher for keys from outside (hash flooding).
- `Vec::remove(0)` in a loop is quadratic: `VecDeque`. `contains` on a `Vec` in a loop: `HashSet`.

## Memory layout

```rust
/// Fixed at compile time: nobody makes this type bigger by accident.
#[derive(Clone, Copy)]
struct Particle {
    position: [f32; 3],
    kind: u8,
}
const _: () = assert!(size_of::<Particle>() == 16);

// The niche: Option<Box<T>> and Option<NonZeroU32> need no extra byte.
const _: () = assert!(size_of::<Option<Box<u8>>>() == size_of::<Box<u8>>());

enum Message {
    Ping,
    // One big variant makes every value big, so box it.
    Upload(Box<[u8; 4096]>),
}
const _: () = assert!(size_of::<Message>() <= 16);
```

- A loop over one field of many structs: a `Vec` per field (struct of arrays) keeps the cache full and lets the compiler vectorize.
- Indexes as `u32` instead of `usize` make graphs and trees much smaller.
- Bounds checks: iterate, `zip`, or cut once with `let xs = &xs[..n];` before the loop. `get_unchecked` comes last, with a measurement.

Fixed blocks let the compiler use SIMD on stable Rust, without intrinsics:

```rust
fn sum_of_squares(values: &[f32]) -> f32 {
    let (blocks, rest) = values.as_chunks::<8>();
    let mut lanes = [0.0_f32; 8];
    for block in blocks {
        for (lane, v) in lanes.iter_mut().zip(block) {
            *lane += v * v;
        }
    }
    lanes.iter().sum::<f32>() + rest.iter().map(|v| v * v).sum::<f32>()
}

assert_eq!(sum_of_squares(&[1.0; 20]), 20.0);
```

The order of float additions changes here, so the last digits may differ. For money this is not allowed.

## Parallel

| Work | Tool |
|---|---|
| same computation on many elements | `rayon`: `iter()` → `par_iter()` |
| a few different jobs that borrow local data | `std::thread::scope` |
| many waits | Tokio |

```rust
use rayon::prelude::*;
use std::collections::HashMap;

/// Each thread fills its own map, the maps are merged. No lock in the loop.
fn count_words(texts: &[&str]) -> HashMap<String, usize> {
    texts
        .par_iter()
        .fold(HashMap::new, |mut map, text| {
            for word in text.split_whitespace() {
                *map.entry(word.to_owned()).or_default() += 1;
            }
            map
        })
        .reduce(HashMap::new, |mut all, part| {
            for (word, n) in part {
                *all.entry(word).or_default() += n;
            }
            all
        })
}
assert_eq!(count_words(&["a b", "b"])["b"], 2);

// Borrow local data, collect results and panics at the join.
let data = [3, 9, 4];
let (max, sum) = std::thread::scope(|s| {
    let max = s.spawn(|| data.iter().max().copied());
    let sum = data.iter().sum::<i32>();
    (max.join().expect("max cannot panic"), sum)
});
assert_eq!((max, sum), (Some(9), 16));
```

Tiny work per element gets slower in parallel: use `par_chunks` or `with_min_len`. Never run rayon directly on a Tokio thread.

## Build profile

```toml
[profile.release]
lto = "thin"           # "fat" + codegen-units = 1: slower build, often some percent faster
codegen-units = 1
strip = "symbols"
# panic = "abort"      # smaller, but no catch_unwind: a panic in one request then kills the whole server

[profile.dev.package."*"]
opt-level = 2          # dependencies fast, own code still quick to build
```

`-C target-cpu=native` only for machines you know. For shipped programs use `is_x86_feature_detected!` with `#[target_feature]`.
