# What Rust can do, and with which crate

Contents: [By task](#by-task) · [Do not use any more](#do-not-use-any-more) · [Choosing a crate](#choosing-a-crate) · [Command line tool](#command-line-tool)

Add crates with `cargo add name --features x`: it takes the current version. Do not write version numbers from memory.

## By task

| Task | Crates | Note |
|---|---|---|
| command line | `clap` (derive), `indicatif`, `anyhow` | one file to ship, starts in milliseconds |
| terminal interface | `ratatui`, `crossterm` | |
| HTTP server | `axum`, `tower-http` | see `web-services.md` |
| HTTP client | `reqwest` with `rustls`; small and blocking: `ureq` | |
| gRPC | `tonic`, `prost` | |
| SQL | `sqlx` (SQL by hand), `diesel` (typed DSL), `rusqlite` (SQLite) | |
| JSON, TOML, CSV | `serde` with `serde_json`, `toml`, `csv` | |
| compact binary format | `postcard`, `rkyv` (read without parsing) | |
| date and time | `jiff`; `chrono` or `time` if already there | |
| money | integer cents, `rust_decimal` | |
| text parsers | slice patterns and `split_once` first; `winnow`; `regex` (linear time, safe with foreign input) | |
| PDF | `krilla` (write, PDF/A), `typst` (layout), `hayro` (read) | |
| images | `image`, `fast_image_resize` | |
| computing in parallel | `rayon`, `std::thread::scope` | |
| tables, analysis | `polars`, `datafusion` | |
| browser | `wasm-bindgen`, `web-sys`; whole apps: `leptos`, `dioxus` | see below |
| module for Python / Node | `pyo3` with `maturin` / `napi-rs` | replace the slow function, keep the rest |
| desktop app | `tauri` (web UI), `egui`, `slint` | |
| games, 3D | `bevy`, `wgpu` | |
| microcontroller | `embassy`, `embedded-hal`, `#![no_std]` | |
| cryptography | `rustls`, `aws-lc-rs`, `argon2`, `subtle`, `getrandom` | never build your own |
| logs, metrics | `tracing`, `tracing-subscriber`, `opentelemetry` | |

WebAssembly: worth it for computing in the browser (parsing, images, compression), not for clicking DOM elements around. Each call
across the border costs: pass whole buffers. `crate-type = ["cdylib"]`, build with `wasm-pack` or `wasm-bindgen-cli`.

## Do not use any more

RustSec advisories, checked 2027-01-01:

| Crate | Advisory | Instead |
|---|---|---|
| `async-std` | RUSTSEC-2025-0052 | `smol`, `tokio` |
| `bincode` | RUSTSEC-2025-0141 | `postcard`, `rkyv` |
| `serde_yml` | RUSTSEC-2025-0068 (unsound) | TOML or JSON; if it must be YAML: `serde_norway` |
| `dotenv` | RUSTSEC-2021-0141 | `dotenvy` |
| `structopt` | RUSTSEC-2022-0104 | `clap` derive |
| `failure` | RUSTSEC-2020-0036 | `thiserror`, `anyhow` |
| `atty` | RUSTSEC-2024-0375 | `std::io::IsTerminal` |
| `paste` | RUSTSEC-2024-0436 | `pastey`, or pass the names in |
| `derivative` | RUSTSEC-2024-0388 | `derive_more`, `educe`, by hand |
| `proc-macro-error` | RUSTSEC-2024-0370 | `syn::Error` |
| `backoff` | RUSTSEC-2025-0012 | `backon` |
| `instant` | RUSTSEC-2024-0384 | `web-time` |
| `fxhash` | RUSTSEC-2025-0057 | `rustc-hash` |
| `tui` | RUSTSEC-2023-0049 | `ratatui` |
| `rustls-pemfile` | RUSTSEC-2025-0134 | `rustls-pki-types` |

Not wrong, only unnecessary in new code: `lazy_static`, `once_cell`, `num_cpus`, `async-trait` for static dispatch.

## Choosing a crate

1. Can the standard library do it, or twenty lines? Then no crate.
2. Look at the last release, number of dependencies (`cargo tree -p name`), advisories (`cargo deny check` or `cargo audit`), and `unsafe`.
3. Turn off `default-features` if you need one part.
4. Commit `Cargo.lock`, for libraries too. CI builds with `--locked`.
5. Check that the crate exists under exactly this name. Invented and mistyped names get registered by attackers.

## Command line tool

```rust
use clap::{Parser, Subcommand};
use std::{io::{self, BufRead, Write}, path::PathBuf};

/// Counts and filters lines.
#[derive(Debug, Parser)]
#[command(version)]
struct Cli {
    /// Read from this file instead of standard input
    #[arg(short, long, global = true)]
    file: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Count,
    Filter { text: String },
}

/// Gets reader and writer passed in, so a test needs no process.
fn run(command: &Command, input: impl BufRead, mut out: impl Write) -> io::Result<()> {
    match command {
        Command::Count => {
            let count = input.lines().try_fold(0_u64, |n, line| line.map(|_| n + 1))?;
            writeln!(out, "{count}")?;
        }
        Command::Filter { text } => {
            for line in input.lines() {
                let line = line?;
                if line.contains(text.as_str()) {
                    writeln!(out, "{line}")?;
                }
            }
        }
    }
    out.flush()
}

let cli = Cli::try_parse_from(["tool", "filter", "b"]).unwrap();
let mut out = Vec::new();
run(&cli.command, "abc\nxyz\nb".as_bytes(), &mut out).unwrap();
assert_eq!(out, b"abc\nb\n");
assert!(Cli::try_parse_from(["tool", "unknown"]).is_err());
```

`fn main() -> anyhow::Result<()>` prints the error and returns code 1. Results go to stdout, messages to stderr. Treat
`ErrorKind::BrokenPipe` as a normal end (`tool | head`).
