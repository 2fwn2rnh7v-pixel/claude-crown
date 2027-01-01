//! Every ```rust block in the references is a doctest here, so an example that stops compiling
//! or whose assertion fails turns this crate red.
//!
//! Run it with a target directory outside the skill folder:
//! `CARGO_TARGET_DIR=<temp> cargo test --doc -j 4`, plus `--features newest` on Rust 1.101 or later.

macro_rules! check {
    ($($name:ident => $file:literal),* $(,)?) => {
        $(#[doc = include_str!(concat!("../../../references/", $file))] pub mod $name {})*
    };
}

check! {
    modern_rust => "modern-rust.md",
    types_and_errors => "types-and-errors.md",
    traits_and_generics => "traits-and-generics.md",
    async_tokio => "async-tokio.md",
    performance => "performance.md",
    unsafe_and_ffi => "unsafe-and-ffi.md",
    web_services => "web-services.md",
    testing => "testing.md",
    ecosystem => "ecosystem.md",
}

#[cfg(feature = "newest")]
check! { newest_rust => "newest-rust.md" }
