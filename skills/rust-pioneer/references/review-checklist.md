# Reviewing Rust code

## 1. Let the tools find what tools can find

Read-only, changes nothing in the project:

```bash
cargo clippy --all-targets -- \
  -W clippy::unwrap_used -W clippy::indexing_slicing -W clippy::string_slice \
  -W clippy::cast_possible_truncation -W clippy::cast_possible_wrap -W clippy::cast_sign_loss \
  -W clippy::let_underscore_must_use -W clippy::map_err_ignore -W clippy::large_futures \
  -W clippy::undocumented_unsafe_blocks -W clippy::allow_attributes_without_reason \
  -W clippy::await_holding_lock -W clippy::await_holding_refcell_ref
cargo fmt --check
cargo test --locked
cargo deny check advisories      # or cargo audit, if installed
```

`--all-targets` includes tests, where `unwrap` is fine: ignore those hits. Every hit is a lead. Open the line before it becomes a finding.

## 2. Search for what clippy does not know

```text
ripgrep pattern                                   question
tokio::spawn|task::spawn                          who sees the panic, who stops it, who waits at shutdown?
Result<[^>]*, String>                             can the caller react, or only print?
-U fn [^{;]*: Uuid[^{;]*: Uuid                    can two arguments be swapped unnoticed? (-U: signatures span lines)
unbounded_channel|join_all                        what limits it when input is large?
\.ok\(\)|unwrap_or_default\(\)                    does an error disappear here?
AssertSqlSafe|format!\(.*(select|insert|update|delete)   does foreign text reach SQL?
std::fs::|argon2|bcrypt                           called inside an async fn: does it block the thread?
reqwest::get|Client::new                          timeout? one shared client?
derive\(.*Debug                                   on config or credentials: does a log line print a secret?
axum::serve                                       with_graceful_shutdown?
unsafe                                            is the SAFETY reason true, for every safe input?
^\s*_ =>                                          on own enums: will a new variant be noticed?
```

## 3. Read for what only a reader sees

- Which rule of the domain is checked at run time although a type could hold it?
- Does each `.clone()` have a reason? Table "Borrow checker" in `types-and-errors.md`.
- Is every await point a safe place to be cancelled?
- Does each permission have a test that is refused?
- Is there a trait, generic parameter or macro with only one user?

## 4. Report

`[BLOCKER | MAJOR | MINOR | NIT] file:line: what happens, with which input. Fix: ...`

- **Blocker:** unsound `unsafe`, data of others readable, lost writes, secret in the log, panic by foreign input.
- **Major:** detached tasks, missing limits, blocked async thread, swallowed errors, swappable ids.
- **Minor:** stringly errors, needless clones, missing `reason`, old idioms.
- **Nit:** naming, order.

State what was run with its result, and what was not run (Miri, load test, real database).
