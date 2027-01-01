# unsafe and FFI

Contents: [Before writing unsafe](#before-writing-unsafe) · [Pattern](#pattern-small-unsafe-core-safe-shell) · [Undefined behaviour](#undefined-behaviour-that-looks-harmless) · [C interface](#c-interface) · [Check](#check)

## Before writing unsafe

Valid reasons: calling C or the operating system, a data structure the borrow checker cannot express, a measured hot spot. Not valid:
silencing the borrow checker, a guess about speed. Look for a safe way first:

| Wish | Safe way |
|---|---|
| bytes to numbers | `u32::from_le_bytes`, `as_chunks`, crates `zerocopy` / `bytemuck` |
| two `&mut` into one slice | `get_disjoint_mut`, `split_at_mut`, `chunks_mut` |
| skip bounds checks | iterators, `zip`, slice once before the loop |
| `static mut` | `AtomicU64`, `Mutex`, `OnceLock`, `LazyLock` |
| extend a lifetime with `transmute` | `Arc`, indexes, `thread::scope` |
| `unsafe impl Send` | let the compiler derive it; else prove why the inner pointer may move |

New project without FFI: `unsafe_code = "forbid"` in `[lints.rust]`.

## Pattern: small unsafe core, safe shell

- Private fields, in their own module. Everything in that module can break the invariant, so keep it short.
- `// SAFETY:` above each `unsafe` block: which condition of the called function holds, and why.
- `# Safety` in the docs of each `unsafe fn`: what the caller must guarantee.
- The safe interface must stay sound with every input, even a wrong `Ord` or a panicking closure.

```rust
mod stack {
    use std::mem::MaybeUninit;

    /// Fixed-size stack without heap. Invariant: `items[..len]` is initialized.
    pub struct Stack<T, const N: usize> {
        items: [MaybeUninit<T>; N],
        len: usize,
    }

    impl<T, const N: usize> Stack<T, N> {
        pub const fn new() -> Self {
            Self { items: [const { MaybeUninit::uninit() }; N], len: 0 }
        }

        /// Gives the value back if the stack is full.
        pub fn push(&mut self, value: T) -> Result<(), T> {
            let Some(slot) = self.items.get_mut(self.len) else { return Err(value) };
            slot.write(value);
            self.len += 1;
            Ok(())
        }

        pub fn pop(&mut self) -> Option<T> {
            self.len = self.len.checked_sub(1)?;
            // SAFETY: items[..old len] was initialized. len is already lower, so this slot
            // is never read or dropped again.
            Some(unsafe { self.items[self.len].assume_init_read() })
        }

        pub fn as_slice(&self) -> &[T] {
            // SAFETY: items[..len] is initialized (invariant of the type).
            unsafe { self.items[..self.len].assume_init_ref() }
        }
    }

    impl<T, const N: usize> Drop for Stack<T, N> {
        fn drop(&mut self) {
            while self.pop().is_some() {}
        }
    }
}

let mut stack = stack::Stack::<String, 2>::new();
stack.push("a".into()).unwrap();
stack.push("b".into()).unwrap();
assert_eq!(stack.push("c".into()), Err("c".to_owned()));
assert_eq!(stack.pop().as_deref(), Some("b"));
assert_eq!(stack.as_slice(), ["a"]);
```

## Undefined behaviour that looks harmless

| Code | Why it is wrong |
|---|---|
| `&mut` and another reference to the same place, even unused | breaks aliasing; go through `&raw mut` |
| `mem::zeroed()` / `assume_init()` for `bool`, `enum`, `&T`, `Box`, `NonZero` | invalid value, wrong at once, not only when used |
| `transmute` between structs without `repr(C)` | field order is not fixed |
| reference to a field of a `repr(packed)` struct | unaligned; `(&raw const s.field).read_unaligned()` |
| `Vec::from_raw_parts` with memory from C, or another capacity | wrong allocator |
| `slice::from_raw_parts(null, 0)` | null is never allowed; use `NonNull::dangling()` or check first |
| `set_len` before writing | exposes uninitialized memory. `spare_capacity_mut()`, write, then `set_len` |
| matching a C enum as a Rust `enum` | an unknown number is an invalid value. Take `c_int`, convert with `TryFrom` |

## C interface

```rust
use std::ffi::{CStr, c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};

// Calling C: declare, then wrap once.
unsafe extern "C" {
    // `safe`: valid for every argument, callers need no unsafe block.
    safe fn abs(value: c_int) -> c_int;
    fn strlen(text: *const c_char) -> usize;
}

fn c_length(text: &CStr) -> usize {
    // SAFETY: a CStr is not null, ends with a zero byte and lives until the call returns.
    unsafe { strlen(text.as_ptr()) }
}

/// Offered to C. Returns -1 for null, invalid UTF-8 or a panic.
///
/// # Safety
/// `text` must be null or point to a string that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rp_count_words(text: *const c_char) -> c_int {
    if text.is_null() {
        return -1;
    }
    // SAFETY: not null (checked), zero-terminated (promised by the caller).
    let text = unsafe { CStr::from_ptr(text) };
    catch_unwind(AssertUnwindSafe(|| {
        let words = text.to_str().ok()?.split_whitespace().count();
        c_int::try_from(words).ok()
    }))
    .ok()
    .flatten()
    .unwrap_or(-1)
}

assert_eq!(abs(-3), 3);
assert_eq!(c_length(c"four"), 4);
// SAFETY: C string literals end with a zero byte.
assert_eq!(unsafe { rp_count_words(c"to be or".as_ptr()) }, 3);
```

- A panic must not cross `extern "C"`: the process aborts. Catch it, as above.
- Whoever allocates, frees. Offer `thing_new` with `Box::into_raw` and `thing_free` with `Box::from_raw`.
- `CString::new(s)?.as_ptr()` on a temporary dangles: bind the `CString` first.
- Shared structs: `#[repr(C)]`. Newtype over a handle: `#[repr(transparent)]`.
- Generate instead of typing: `bindgen` (C to Rust), `cbindgen` (Rust to C), `cxx` (C++), `pyo3` (Python), `napi-rs` (Node), `wasm-bindgen` (browser).

## Check

```bash
rustup +nightly component add miri
cargo +nightly miri test                                        # undefined behaviour in everything the tests touch
MIRIFLAGS=-Zmiri-many-seeds=0..32 cargo +nightly miri test      # several thread orders
RUSTFLAGS=-Zsanitizer=address cargo +nightly test --target x86_64-unknown-linux-gnu   # with C code, Miri cannot run that
```

`cargo miri setup` needs nightly and `rust-src`. Ask before installing a toolchain. Own lock-free code: `loom` tries all orders.
If Miri did not run, say so in the report.
