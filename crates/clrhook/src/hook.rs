//! Hooks as `hooks!` declares them, and what runs when a method calls one.

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::layout::Layouts;
use crate::metadata::CsType;
use crate::types::{Scope, Type};

/// A function that a method calls.
#[derive(Debug)]
pub struct Hook {
    /// The method, such as `MyApp.Player:TakeDamage`.
    pub target: &'static str,
    /// Returns the address of the function, which a constant can't hold as a number.
    pub function: fn() -> *const (),
    /// What the function takes, in the order of the method's parameters.
    pub parameters: &'static [Parameter],
}

/// A parameter of a hook.
#[derive(Debug)]
pub struct Parameter {
    /// The type as the library writes it.
    pub(crate) name: &'static str,
    pub(crate) raw: &'static [u8],
    pub(crate) matches: fn(CsType<'_>) -> bool,
    pub(crate) prepare: fn(&mut Layouts<'_>),
}

impl Parameter {
    /// Describes a parameter of type `T`, which the library writes as `name`.
    #[must_use]
    pub const fn new<T: Type>(name: &'static str) -> Self {
        Self {
            name,
            raw: T::RAW,
            matches: T::matches_parameter,
            prepare: T::prepare,
        }
    }
}

/// Runs a hook, which returns the name of a parameter if that is null or of another class against its will.
///
/// No type can outlive the call, because the hook has to work with every scope.
pub fn run(target: &str, hook: impl for<'call> FnOnce(Scope<'call>) -> Result<(), &'static str>) {
    // A panic that reaches .NET code ends the program, and its message is already out.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Err(parameter) = hook(Scope::new()) {
            eprintln!(
                "clrhook: skipped the hook of {target}, because `{parameter}` is null or of another class"
            );
        }
    }));
}
