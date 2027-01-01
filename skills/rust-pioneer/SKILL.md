---
name: rust-pioneer
description: Use when writing, reviewing, refactoring, debugging, porting to, or designing Rust code. Covers Cargo.toml, edition 2024 and new language features, ownership and borrow checker errors (E0382, E0499, E0502, E0505, E0597), lifetimes, traits, generics, macros, thiserror/anyhow, async with Tokio ("future is not Send", hanging shutdown, lost tasks), axum and sqlx services, rayon, performance and allocations, unsafe, FFI, Miri, WebAssembly, command line tools, clippy, proptest, and choosing crates. Triggers on "Rust", "cargo", "rustc", "clippy", "crate", "borrow checker", "Tokio", "axum", "sqlx", ".rs", "in Rust schreiben", "nach Rust portieren", "auf Rust umstellen", "warum kompiliert das nicht", "Rust schneller machen". Also use when a task needs a fast native program, a WASM module, or a native extension for Node or Python and nobody has named Rust yet.
---

# Rust Pioneer

Code that compiles is the start, not the goal. Good Rust makes the compiler hold the rules of the task, so that whole classes of bugs
cannot be written. This file gives the workflow and the map. The references hold examples. `scripts/verify`
compiles every `rust` block there and runs it, except where it needs a database, so the patterns are safe to copy.

## Workflow

1. **Read the ground.** `Cargo.toml` (edition, `rust-version`, `[lints]`), `rust-toolchain.toml`, `rustc --version`, one or two modules of the
   project. Its style wins over this skill. Never raise edition, toolchain or major versions silently.
2. **Look up instead of remembering.** Rust ships every six weeks and crates change faster. Check signatures on docs.rs for the version in
   `Cargo.lock`. Training knowledge is usually older than both: start with `references/modern-rust.md`.
3. **Types first.** Write the structs, enums, error enum and function signatures. Ask of each rule: can a type hold it? Then fill in bodies.
4. **Implement** with the capability map below. Open the reference for the area *before* writing in it.
5. **Let the compiler teach.** Read the whole message and `rustc --explain E0502`. Fix the ownership design, not the line. If the third attempt
   at the same error adds another `clone`, `Arc<Mutex<..>>` or `'static`, stop and change the data structure.
6. **Prove it.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. Changed `unsafe`: Miri. Claimed speed: numbers
   before and after. Report what ran and what did not.

## Capability map

| The task says | Rust's answer | Example in |
|---|---|---|
| "must be valid / never negative / not empty" | newtype with private field, `TryFrom`, `#[serde(try_from)]` | `types-and-errors.md` |
| several ids in one function | `Id<Tenant>`, `Id<User>`: swapped arguments do not compile | `types-and-errors.md` |
| states, steps, workflow | enum with data per state; typestate if the order is fixed | `types-and-errors.md` |
| must always be closed, released, counted down | guard with `Drop` | `types-and-errors.md` |
| "which error was it" | `thiserror` enum inside, `anyhow` context at the top | `types-and-errors.md` |
| interchangeable parts | enum → generics → `dyn`, in this order of preference | `traits-and-generics.md` |
| transform, group, sum data | iterator chain, `chunk_by`, `collect::<Result<_, _>>` | `traits-and-generics.md` |
| sizes known in advance | const generics, arrays instead of `Vec` | `traits-and-generics.md` |
| the same item many times | `macro_rules!` | `traits-and-generics.md` |
| many requests at once | `try_join!`, `buffered(n)`, `JoinSet` | `async-tokio.md` |
| background work | `TaskTracker` + `CancellationToken`, never a bare `spawn` | `async-tokio.md` |
| one resource, many users | actor with channel, or a short `Mutex` | `async-tokio.md` |
| too slow, too much memory | measure → borrow → reuse buffers → layout → `rayon` → SIMD blocks | `performance.md` |
| call C, be called by C | safe wrapper around `unsafe extern` | `unsafe-and-ffi.md` |
| HTTP API, Postgres | axum extractor for identity, `QueryBuilder`, graceful shutdown | `web-services.md` |
| "works for every input" | `proptest` round trip | `testing.md` |
| command line, browser, Python, Node, desktop, chip | crate table, CLI example, dead crates | `ecosystem.md` |

## One example that shows the thinking

Task: "Approve a payment. Only a second person may approve, and only once."

```rust
// Common first version: three rules, all at run time, all easy to forget or to swap.
fn approve(payment: Uuid, requested_by: Uuid, approver: Uuid, approved: &mut bool) -> Result<(), String>
```

```rust
pub struct Pending { id: Id<Payment>, requested_by: Id<User> }
pub struct Approved { id: Id<Payment>, approved_by: Id<User> } // private fields: only `approve` builds one

#[derive(Debug, thiserror::Error)]
pub enum ApproveError {
    #[error("the requester cannot approve their own payment")]
    SamePerson,
}

impl Pending {
    /// Takes `self`: an approved payment is no longer pending, a second call does not compile.
    pub fn approve(self, approver: Id<User>) -> Result<Approved, ApproveError> {
        if approver == self.requested_by {
            return Err(ApproveError::SamePerson);
        }
        Ok(Approved { id: self.id, approved_by: approver })
    }
}

pub async fn pay_out(payment: Approved) { /* cannot be called with a Pending */ }
```

One check is left at run time, because it depends on data. "Only once" across processes still needs the database:
`update .. where id = $1 and status = 'pending'` and a look at `rows_affected()`. Types do not replace that.

## Defaults

- **Lints:** new project: copy `assets/lints.toml` and `assets/clippy.toml`. Existing project: propose them, do not add hundreds of warnings on the side.
- **`Cargo.toml`:** `edition = "2024"`, `rust-version` set, `Cargo.lock` committed, `cargo add` instead of versions from memory.
- **Panics:** allowed for bugs, with `expect("why this cannot happen")`. Never reachable by input from outside: no `unwrap`, `[i]`, `&s[a..b]` there.
- **Errors:** an enum as soon as a caller could react. `String` is not an error type.
- **Conversion:** `From` / `try_from`; `as` only for intended float rounding.
- **Exceptions to a lint:** `#[expect(.., reason = "..")]`.
- **Visibility:** private, then `pub(crate)`, then `pub`.
- **Simple first:** no trait with one implementation, no generic parameter with one type, no async without waiting, no `unsafe` without a measurement or FFI.

## When Rust is the wrong tool

Say so before starting: a form on top of a database that an existing TypeScript or Java stack already covers, a script used once, a prototype whose
data model changes daily. Good reasons for Rust: heavy computing, tight memory, many connections at low latency, one file to ship,
foreign input that must be parsed safely, a native module for another language.

## References

| File | Read before |
|---|---|
| `references/modern-rust.md` | any new code: old habit → current form, edition 2024 |
| `references/newest-rust.md` | `rustc` is 1.97 or later, or setting up CI and dependency protection |
| `references/types-and-errors.md` | data model, signatures, errors, a fight with the borrow checker |
| `references/traits-and-generics.md` | abstraction, iterators, macros |
| `references/async-tokio.md` | anything with `async` |
| `references/web-services.md` | axum, sqlx, HTTP |
| `references/performance.md` | "faster", "less memory", parallel work |
| `references/unsafe-and-ffi.md` | `unsafe`, C, Miri |
| `references/testing.md` | tests |
| `references/ecosystem.md` | choosing a crate, CLI, WASM, other languages |
| `references/review-checklist.md` | reviewing or rating code, and before handing over your own |

After a new Rust or crate release, run the examples again: `cd scripts/verify`, then `cargo test --doc -j 4` with `CARGO_TARGET_DIR` set to a
temporary folder (`cargo update` first to test against new crates). Add `--features newest` on Rust 1.101 or later. A red example means the reference is out of date: fix it there.

Related skills: `sql-king`, `sql-security`, `rls-security` for Postgres; `api-guard` for limits and paid APIs; `java-pioneer` when porting from Java.
