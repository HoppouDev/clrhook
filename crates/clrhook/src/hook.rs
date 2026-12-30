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
    /// Whether the function runs when the method returns, and takes the result first.
    pub after: bool,
    /// Whether the function decides whether the method runs.
    pub can_skip: bool,
}

/// A parameter of a hook.
#[derive(Debug)]
pub struct Parameter {
    /// The type as the library writes it.
    pub(crate) name: &'static str,
    pub(crate) raw: &'static [u8],
    pub(crate) matches: fn(CsType<'_>) -> bool,
    /// The same for what the hook can change: arguments before the method runs, and its result after it.
    pub(crate) matches_changeable: fn(CsType<'_>) -> bool,
    pub(crate) prepare: fn(&mut Layouts<'_>),
}

impl Hook {
    /// Checks the hook while its library is compiled, where a panic ends the build.
    ///
    /// # Panics
    ///
    /// Panics if the hook runs after its method but wants to decide whether that runs.
    #[must_use]
    pub const fn checked(self) -> Self {
        assert!(
            !(self.after && self.can_skip),
            "an `after` hook can't return a `Flow`, because the method has already run"
        );
        self
    }
}

impl Parameter {
    /// Describes a parameter of type `T`, which the library writes as `name`.
    #[must_use]
    pub const fn new<T: Type>(name: &'static str) -> Self {
        Self {
            name,
            raw: T::RAW,
            matches: T::matches,
            matches_changeable: T::matches_changeable,
            prepare: T::prepare,
        }
    }
}

/// Whether a method runs after its hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Flow {
    /// The method runs as usual, after its other hooks.
    Run = 0,
    /// The method returns at once, and its later hooks don't run either.
    Skip = 1,
}

/// What a hook can return.
#[diagnostic::on_unimplemented(
    message = "a hook can't return `{Self}`",
    note = "it returns nothing, or a `Flow` to decide whether the method runs"
)]
pub trait Outcome {
    /// Whether the method might not run.
    const CAN_SKIP: bool;

    /// Returns the decision.
    fn flow(self) -> Flow;
}

impl Outcome for () {
    const CAN_SKIP: bool = false;

    fn flow(self) -> Flow {
        Flow::Run
    }
}

impl Outcome for Flow {
    const CAN_SKIP: bool = true;

    fn flow(self) -> Flow {
        self
    }
}

/// Runs a hook, which returns the name of a parameter if that is null or of another class against its will.
///
/// No type can outlive the call, because the hook has to work with every scope.
pub fn run<T: Outcome>(
    target: &str,
    hook: impl for<'call> FnOnce(Scope<'call>) -> Result<T, &'static str>,
) -> Flow {
    // A panic that reaches .NET code ends the program, and its message is already out.
    let flow = catch_unwind(AssertUnwindSafe(|| match hook(Scope::new()) {
        Ok(outcome) => outcome.flow(),
        Err(parameter) => {
            eprintln!(
                "clrhook: skipped the hook of {target}, because `{parameter}` is null or of another class"
            );
            Flow::Run
        }
    }));
    flow.unwrap_or(Flow::Run)
}
