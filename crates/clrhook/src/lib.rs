//! Hooks in Rust for the methods of running .NET programs.
//!
//! A hook library is a `cdylib` that declares its hooks with [`hooks!`].
//! The `clrhook` command makes a running program load it.

#[cfg(panic = "abort")]
compile_error!("clrhook needs `panic = \"unwind\"`, or else a hook that panics ends the program");

mod body;
mod com;
mod hook;
mod install;
mod macros;
mod metadata;
mod report;
mod runtime;
mod types;

pub use types::{Object, Type};

/// What the macros expand to, which is not for direct use.
#[doc(hidden)]
pub mod private {
    pub use clr_profiler_sys::GUID;

    pub use crate::com::class_object;
    pub use crate::hook::{Hook, Parameter, run};
}

#[doc = include_str!("../../../README.md")]
#[cfg(doctest)]
#[derive(Debug)]
pub struct ReadmeDoctests;
