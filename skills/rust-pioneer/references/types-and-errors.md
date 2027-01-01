# Types, ownership and errors

Contents: [Types that rule out bugs](#types-that-rule-out-bugs) · [Ownership in signatures](#ownership-in-signatures) · [Borrow checker: symptom → move](#borrow-checker-symptom--move) · [Errors](#errors) · [Numbers](#numbers)

## Types that rule out bugs

Ask of every rule in the task: can the compiler hold it? Move it into a type before writing a check.

### Parse once at the edge, carry the proof in the type

The field is private, so an `Email` that exists is valid. No function behind the edge checks again.

```rust
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Email(String);

#[derive(Debug, PartialEq, thiserror::Error)]
#[error("not an e-mail address")]
pub struct InvalidEmail;

impl TryFrom<String> for Email {
    type Error = InvalidEmail;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        let well_formed = raw
            .split_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'));
        if well_formed { Ok(Self(raw)) } else { Err(InvalidEmail) }
    }
}

impl Email {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Deserialize)]
struct Signup {
    email: Email,
}

let good: Signup = serde_json::from_str(r#"{"email":"a@example.com"}"#).unwrap();
assert_eq!(good.email.as_str(), "a@example.com");
assert!(serde_json::from_str::<Signup>(r#"{"email":"nope"}"#).is_err());
```

### One type per kind of id

Two `Uuid` parameters side by side can be swapped without an error. This is the most common hole in services
with tenants. One generic type covers all ids:

```rust
use std::marker::PhantomData;
use uuid::Uuid;

#[derive(Debug)]
pub struct Id<T>(Uuid, PhantomData<fn() -> T>); // fn() -> T: Send and Sync whatever T is

// By hand: derive would demand T: Clone, T: PartialEq and so on. Hash, Serialize and sqlx::Type the same way.
impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Id<T> {}
impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T> Eq for Id<T> {}

impl<T> Id<T> {
    pub fn new(raw: Uuid) -> Self {
        Self(raw, PhantomData)
    }
}

pub enum Tenant {}
pub enum User {}

fn may_read(tenant: Id<Tenant>, user: Id<User>) -> bool {
    tenant.0 != user.0
}

let (tenant, user) = (Id::<Tenant>::new(Uuid::new_v4()), Id::<User>::new(Uuid::new_v4()));
assert!(may_read(tenant, user));
// may_read(user, tenant) does not compile.
```

### An enum instead of flags and options

`paid: bool, paid_at: Option<Date>, cancelled: bool` allows eight states, three make sense. Store data in the variant it
belongs to. Leave out the `_` arm in your own enums: a new variant then shows every place that must decide.

```rust
#[derive(Debug, Clone, PartialEq)]
enum Invoice {
    Draft,
    Open { due_day: u32 },
    Paid { day: u32 },
}

impl Invoice {
    fn is_overdue(&self, today: u32) -> bool {
        match self {
            Self::Open { due_day } => today > *due_day,
            Self::Draft | Self::Paid { .. } => false,
        }
    }
}

assert!(Invoice::Open { due_day: 10 }.is_overdue(11));
assert!(!Invoice::Paid { day: 20 }.is_overdue(30));
```

### Typestate: wrong order does not compile

Use it when the steps are known at compile time and a wrong order is expensive. Use an enum when the state
comes from a database or from input.

```rust,compile_fail
struct Draft;
struct Signed;
struct Contract<S> {
    text: String,
    _state: S,
}

impl Contract<Draft> {
    fn new(text: &str) -> Self {
        Self { text: text.to_owned(), _state: Draft }
    }
    fn sign(self) -> Contract<Signed> {
        Contract { text: self.text, _state: Signed }
    }
}
impl Contract<Signed> {
    fn send(&self) -> usize {
        self.text.len()
    }
}

Contract::new("x").sign().send(); // fine
Contract::new("x").send();        // error: no method `send` on `Contract<Draft>`
```

### A guard for cleanup

`Drop` runs on `?`, on early return and on panic. Name the guard: `let _ = guard` drops it at once.

```rust
use std::cell::Cell;

struct Busy<'a>(&'a Cell<u32>);

impl<'a> Busy<'a> {
    fn enter(counter: &'a Cell<u32>) -> Self {
        counter.update(|n| n + 1);
        Self(counter)
    }
}
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.update(|n| n - 1);
    }
}

fn work(counter: &Cell<u32>, input: &str) -> Result<u32, std::num::ParseIntError> {
    let _busy = Busy::enter(counter);
    input.parse() // the counter goes down on both paths
}

let counter = Cell::new(0);
assert!(work(&counter, "x").is_err());
assert_eq!(counter.get(), 0);
```

`Drop` cannot be `async`. Offer `async fn close(self)` and let `Drop` only log or abort.

## Ownership in signatures

| The function | Parameter | Return |
|---|---|---|
| only reads | `&str`, `&[T]`, `&Path`, `&T` | borrowed from the input if possible |
| stores the value | `T`, or `impl Into<String>` in constructors | |
| changes it in place | `&mut T` | `()` |
| sometimes changes a copy | `&str` | `Cow<'_, str>` |
| produces a sequence | | `impl Iterator<Item = T>`, the caller decides on `collect` |
| reads a small `Copy` type | `T` by value | |

Never `&String`, `&Vec<T>`, `&Box<T>`, `&Option<T>` (use `Option<&T>`).

```rust
use std::borrow::Cow;

/// Allocates only if something has to change.
fn escape(text: &str) -> Cow<'_, str> {
    if text.contains(['<', '&']) {
        Cow::Owned(text.replace('&', "&amp;").replace('<', "&lt;"))
    } else {
        Cow::Borrowed(text)
    }
}

assert!(matches!(escape("plain"), Cow::Borrowed(_)));
assert_eq!(escape("a<b"), "a&lt;b");
```

## Borrow checker: symptom → move

Before writing `.clone()`, find the row. A clone is right for `Arc`, for small data, or when two owners truly exist.

| Symptom | Move |
|---|---|
| E0499/E0502, `&mut self` method called while a field is borrowed | borrow the fields apart: `let Self { a, b, .. } = self;`, or make the helper take the field, not `self` |
| cannot move out of `&mut` | `std::mem::take(&mut x)`, `mem::replace`, `Option::take` |
| look up, then insert | `map.entry(key).or_insert_with(..)` |
| borrowed value does not live long enough, in a thread | `std::thread::scope`, rayon |
| the same, in `tokio::spawn` | move owned data in; share with `Arc`; or stay in the task with `join!` |
| temporary dropped while borrowed | bind it with `let` first |
| graph or tree with parent links | indexes into a `Vec`, not `Rc<RefCell<..>>` |
| a struct wants to borrow from itself | store ranges or indexes, or split owner and view into two structs |
| lifetime parameters spread through the code | own the data in long-lived structs; borrow only in short-lived views |

```rust
use std::collections::HashMap;

enum Job {
    Waiting { input: String },
    Done { output: String },
}

impl Job {
    /// Moves the String from one state to the next without a clone.
    fn finish(&mut self) {
        if let Self::Waiting { input } = self {
            let output = std::mem::take(input) + "!";
            *self = Self::Done { output };
        }
    }
}

struct Index {
    words: HashMap<String, Vec<usize>>,
    longest: usize,
}

impl Index {
    fn add(&mut self, line: usize, text: &str) {
        let Self { words, longest } = self; // two separate borrows
        for word in text.split_whitespace() {
            words.entry(word.to_owned()).or_default().push(line);
            *longest = (*longest).max(word.len());
        }
    }
}

let mut job = Job::Waiting { input: "ok".into() };
job.finish();
assert!(matches!(job, Job::Done { output } if output == "ok!"));

let mut index = Index { words: HashMap::new(), longest: 0 };
index.add(1, "to be or not to be");
assert_eq!((index.words["be"].len(), index.longest), (2, 3));
```

## Errors

| Where | Use |
|---|---|
| library, domain module, service layer | own enum with `thiserror`; one variant per thing the caller can react to |
| `main`, command line tool, script, test helper | `anyhow::Result` with `.context("reading config")` |
| a bug, a broken invariant | `panic!` / `expect("why this cannot happen")` |
| no value, and that is normal | `Option` |

Rules:

- Not `Result<T, String>`: the caller can only print it. Even a validator gets an enum or a struct with the field name.
- `#[from]` only if the source alone says what failed. Two file reads need two variants with their path.
- Put the cause in `#[source]` **or** in the message, not both, otherwise reports print it twice.
- Add context where the knowledge is: "which file", "which invoice".
- Log an error once, where it is handled. Never log and return it.
- Do not turn an error into `None` with `.ok()` or into a default with `unwrap_or_default()` unless the task says so.

```rust
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {}", path.display())]
    Read { path: PathBuf, #[source] source: std::io::Error },
    #[error("line {line}: expected key=value")]
    Syntax { line: usize },
}

pub fn load(path: &Path) -> Result<Vec<(String, String)>, ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|source| ConfigError::Read { path: path.to_owned(), source })?;
    parse(&text)
}

fn parse(text: &str) -> Result<Vec<(String, String)>, ConfigError> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| {
            let (key, value) = line.split_once('=').ok_or(ConfigError::Syntax { line: i + 1 })?;
            Ok((key.trim().to_owned(), value.trim().to_owned()))
        })
        .collect() // stops at the first error
}

assert_eq!(parse("a=1\n\nb = 2").unwrap().len(), 2);
assert!(matches!(parse("a=1\noops"), Err(ConfigError::Syntax { line: 2 })));
assert!(matches!(load(Path::new("/does/not/exist")), Err(ConfigError::Read { .. })));
```

The application on top adds context and prints the whole chain with `{:#}`:

```rust
use anyhow::{Context, ensure};

fn port(text: &str) -> anyhow::Result<u16> {
    let port: u16 = text.parse().with_context(|| format!("PORT is {text:?}"))?;
    ensure!(port >= 1024, "port {port} needs admin rights");
    Ok(port)
}

assert_eq!(format!("{:#}", port("x").unwrap_err()), r#"PORT is "x": invalid digit found in string"#);
```

## Numbers

- `as` cuts off silently (`300_i32 as u8` is 44). Use `From` for widening, `try_from` for narrowing. `as` stays for
  float to int with intended rounding, and there saturates.
- Integer overflow panics in debug and wraps in release. For money, sizes and input use `checked_*` or set
  `overflow-checks = true` in the release profile.
- Money is an integer in cents or `rust_decimal::Decimal`, never `f64`.
- Sort floats with `f64::total_cmp`.

```rust
fn total(cents: &[i64], quantity: u32) -> Option<i64> {
    let sum = cents.iter().try_fold(0_i64, |acc, c| acc.checked_add(*c))?;
    sum.checked_mul(i64::from(quantity))
}

assert_eq!(total(&[250, 199], 2), Some(898));
assert_eq!(total(&[i64::MAX, 1], 1), None);
assert!(u8::try_from(300_i32).is_err());
```
