# Traits, generics, iterators, macros

Contents: [Which kind of polymorphism](#which-kind-of-polymorphism) · [Traits](#traits) · [Iterators](#iterators) · [Generics](#generics) · [Macros](#macros)

## Which kind of polymorphism

| Situation | Choose | Reason |
|---|---|---|
| all variants known, you own them | `enum` | exhaustive `match`, no allocation, easy to store and compare |
| one type per call, speed matters | generics / `impl Trait` | inlined, costs compile time and binary size |
| mixed types in one list, plugins, swap in tests | `Box<dyn Trait>` / `Arc<dyn Trait>` | one copy of the code, one indirect call |
| one implementation today | a plain struct and functions | add the trait with the second implementation |

## Traits

### Static by default, `dyn` at the seam

`&dyn Trait` is usable if no method is generic or returns `Self`. Put such methods behind `where Self: Sized`.
An `async fn` in a trait is not usable through `dyn`. For that, return a boxed future by hand:

```rust
use std::pin::Pin;
use std::sync::Arc;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

trait Mailer: Send + Sync {
    fn send<'a>(&'a self, to: &'a str) -> BoxFuture<'a, Result<(), String>>;
}

struct FakeMailer;
impl Mailer for FakeMailer {
    fn send<'a>(&'a self, to: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { if to.contains('@') { Ok(()) } else { Err(to.to_owned()) } })
    }
}

// Static dispatch: no box. `+ Send` is needed if callers use tokio::spawn.
trait Store {
    fn load(&self, key: &str) -> impl Future<Output = Option<String>> + Send;
}
struct Memory;
impl Store for Memory {
    async fn load(&self, key: &str) -> Option<String> {
        (key == "a").then(|| "1".to_owned())
    }
}

# #[tokio::main]
# async fn main() {
let mailer: Arc<dyn Mailer> = Arc::new(FakeMailer);
assert!(mailer.send("a@b.c").await.is_ok());
assert_eq!(Memory.load("a").await.as_deref(), Some("1"));
# }
```

### Extension trait: new methods for foreign types

```rust
trait SliceStats {
    fn median(&self) -> Option<f64>;
}

impl SliceStats for [f64] {
    fn median(&self) -> Option<f64> {
        let mut sorted = self.to_vec();
        sorted.sort_unstable_by(f64::total_cmp);
        let upper = *sorted.get(sorted.len() / 2)?;
        if sorted.len() % 2 == 1 {
            return Some(upper);
        }
        Some(f64::midpoint(sorted[sorted.len() / 2 - 1], upper))
    }
}

assert_eq!([3.0, 1.0, 2.0, 10.0].median(), Some(2.5));
assert_eq!([].median(), None);
```

### Associated type or type parameter

One sensible answer per implementing type: associated type (`Iterator::Item`). Many: parameter (`From<T>`).

```rust
trait Event {
    const TOPIC: &'static str;
    type Payload: serde::Serialize;
    fn payload(&self) -> Self::Payload;
}

fn encode<E: Event>(event: &E) -> serde_json::Result<String> {
    Ok(format!("{} {}", E::TOPIC, serde_json::to_string(&event.payload())?))
}

struct InvoicePaid { cents: i64 }
impl Event for InvoicePaid {
    const TOPIC: &'static str = "invoice.paid";
    type Payload = i64;
    fn payload(&self) -> i64 { self.cents }
}

assert_eq!(encode(&InvoicePaid { cents: 500 }).unwrap(), "invoice.paid 500");
```

### Better errors and closed traits

`#[diagnostic::on_unimplemented]` explains a missing implementation. A private supertrait keeps others from
implementing the trait, so you can add methods later.

```rust
mod sealed { pub trait Sealed {} }

#[diagnostic::on_unimplemented(message = "`{Self}` is not a supported currency", label = "use Eur or Chf")]
pub trait Currency: sealed::Sealed {
    const CODE: &'static str;
}
pub struct Eur;
impl sealed::Sealed for Eur {}
impl Currency for Eur { const CODE: &'static str = "EUR"; }

assert_eq!(Eur::CODE, "EUR");
```

Derive `Debug` always; `Clone, PartialEq, Eq, Hash` for values; `Copy` only for small plain values; `Default` only if the
default is meaningful. Implement `From`, never `Into`. `Deref` is for smart pointers, not for inheritance.

## Iterators

An iterator chain is lazy, needs no bounds checks and is usually as fast as a hand-written loop. Use a `for` loop if the body has side effects,
several exits or `await`.

| Need | Call |
|---|---|
| stop at the first error | `.collect::<Result<Vec<_>, _>>()`, `.sum::<Result<i64, _>>()`, `try_fold` |
| split in two | `.partition(..)`, `.unzip()` |
| keep and convert | `.filter_map(..)`; stop at the first miss: `.map_while(..)` |
| look ahead | `.peekable()` with `next_if` |
| group neighbours | `slice.chunk_by(\|a, b\| a.day == b.day)` |
| running state | `.scan(state, ..)` |
| own source | `std::iter::from_fn`, `successors` |
| count per key | `*map.entry(key).or_default() += 1` in a `for` loop |
| flatten `Option` / `Result` | `.flatten()`. On `Result` this hides errors |

```rust
#[derive(Debug, PartialEq)]
struct Booking { day: u32, cents: i64 }

fn parse(line: &str) -> Result<Booking, String> {
    let (day, cents) = line.split_once(';').ok_or_else(|| format!("no ';' in {line:?}"))?;
    Ok(Booking {
        day: day.parse().map_err(|e| format!("day {day:?}: {e}"))?,
        cents: cents.parse().map_err(|e| format!("amount {cents:?}: {e}"))?,
    })
}

let rows: Vec<Booking> = "1;500\n1;-200\n3;40".lines().map(parse).collect::<Result<_, _>>().unwrap();

let per_day: Vec<(u32, i64)> = rows
    .chunk_by(|a, b| a.day == b.day)
    .filter_map(|day| Some((day.first()?.day, day.iter().map(|b| b.cents).sum())))
    .collect();
assert_eq!(per_day, [(1, 300), (3, 40)]);

assert!("1;x".lines().map(parse).collect::<Result<Vec<_>, _>>().is_err());
```

Own iterator, and an adapter that works on every iterator:

```rust
struct Pages { next: Option<u32>, last: u32 }

impl Iterator for Pages {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        let page = self.next?;
        self.next = (page < self.last).then_some(page + 1);
        Some(page)
    }
}

trait EveryOther: Iterator + Sized {
    fn every_other(self) -> impl Iterator<Item = Self::Item> {
        self.step_by(2)
    }
}
impl<I: Iterator> EveryOther for I {}

let pages = Pages { next: Some(1), last: 5 };
assert_eq!(pages.every_other().collect::<Vec<_>>(), [1, 3, 5]);
```

## Generics

### Const generics: sizes in the type

```rust
#[derive(Debug, PartialEq)]
struct Matrix<const R: usize, const C: usize>([[f32; C]; R]);

impl<const R: usize, const C: usize> Matrix<R, C> {
    /// A wrong shape does not compile.
    fn mul<const K: usize>(&self, other: &Matrix<C, K>) -> Matrix<R, K> {
        Matrix(std::array::from_fn(|r| {
            std::array::from_fn(|k| (0..C).map(|c| self.0[r][c] * other.0[c][k]).sum())
        }))
    }
}

let row = Matrix([[1.0, 2.0]]);
let column = Matrix([[3.0], [4.0]]);
assert_eq!(row.mul(&column), Matrix([[11.0]]));
```

### Small generic shell, plain core

Keeps the comfort of `impl AsRef<..>` and compiles the body once:

```rust
use std::path::Path;

pub fn extension_of(path: impl AsRef<Path>) -> Option<String> {
    fn inner(path: &Path) -> Option<String> {
        Some(path.extension()?.to_str()?.to_ascii_lowercase())
    }
    inner(path.as_ref())
}

assert_eq!(extension_of("scan.PDF").as_deref(), Some("pdf"));
```

Lifetimes: write them only if the compiler asks, name them after the source (`'input`, `'conn`). `T: 'static` means "holds no
short borrow", not "lives forever". `for<'a> Fn(&'a T)` means it works for every lifetime.

## Macros

Order of choice: function, generic function, `macro_rules!`, derive macro. A `macro_rules!` pays off for repeated items that differ only
in names. Procedural macros need their own crate (`syn`, `quote`, `proc-macro2`).

```rust
/// One enum plus its text form in both directions. A new variant cannot be forgotten in either.
macro_rules! text_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        $vis enum $name { $($variant),+ }

        impl $name {
            $vis const ALL: &[Self] = &[$(Self::$variant),+];
            $vis const fn as_str(&self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }
        }
        impl std::str::FromStr for $name {
            type Err = String;
            fn from_str(text: &str) -> Result<Self, String> {
                match text { $($text => Ok(Self::$variant),)+ other => Err(other.to_owned()) }
            }
        }
    };
}

text_enum! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Status { Open => "open", Paid => "paid" }
}

assert_eq!("paid".parse(), Ok(Status::Paid));
assert!(Status::ALL.iter().all(|s| s.as_str().parse() == Ok(*s)));
```
