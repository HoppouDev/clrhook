//! Hooks in Rust for the methods of running .NET programs.
//!
//! A hook library is a `cdylib` that declares its hooks with [`hooks!`].
//! The `clrhook` command makes a running program load it.

#[cfg(panic = "abort")]
compile_error!("clrhook needs `panic = \"unwind\"`, or else a hook that panics ends the program");

mod body;
mod com;
mod delegate;
mod generic;
mod hook;
mod install;
mod layout;
mod macros;
mod make;
mod metadata;
mod object;
mod passed;
mod report;
mod runtime;
mod slot;
mod task;
mod types;

pub use generic::{Concrete, Generic};
pub use hook::Flow;
pub use make::{Called, Made};
pub use object::{Object, Reference, Str};
pub use slot::Slot;
pub use types::{Changeable, Element, Type, Value};

/// What the macros expand to, which is not for direct use.
#[doc(hidden)]
pub mod private {
    pub use clr_profiler_sys::GUID;

    pub use crate::com::class_object;
    pub use crate::delegate::Delegate;
    pub use crate::generic::Boxed;
    pub use crate::hook::{Hook, Outcome, Parameter, Skip, run};
    pub use crate::layout::{Declaration, Field, Layouts, View};
    pub use crate::make::{Boxing, Constructor, Input, Kind, List, Row};
    pub use crate::metadata::CsType;
    pub use crate::object::OBJECT;
    pub use crate::types::{ADDRESS, Returned, Returns, Scope};
}

#[doc = include_str!("../../../README.md")]
#[cfg(doctest)]
#[derive(Debug)]
pub struct ReadmeDoctests;
