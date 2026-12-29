//! Hooks in Rust for the methods of running .NET programs.
//!
//! A hook library is a `cdylib` that declares its hooks with [`hooks!`].
//! The `clrhook` command makes a running program load it.

mod com;
mod install;
mod macros;
mod report;

/// What the macros expand to, which is not for direct use.
#[doc(hidden)]
pub mod private {
    pub use clr_profiler_sys::GUID;

    pub use crate::com::class_object;
}
