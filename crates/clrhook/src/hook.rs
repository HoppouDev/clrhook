//! Hooks as `hooks!` declares them, and what runs when a method calls one.

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::layout::Layouts;
use crate::make::Kind;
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
    /// Whether it instead runs when the value of the method's task is there, and takes nothing else.
    pub awaited: bool,
    /// What the function returns, if that can skip the method or replace its result.
    pub skip: Option<Skip>,
}

/// A parameter of a hook.
#[derive(Debug)]
pub struct Parameter {
    /// The type as the library writes it.
    pub(crate) name: &'static str,
    pub(crate) raw: &'static [u8],
    /// How the method makes the new value, if the hook takes a slot.
    pub(crate) slot: Option<Kind>,
    pub(crate) matches: fn(CsType<'_>) -> bool,
    /// The same for what the hook can change: arguments before the method runs, and its result after it.
    pub(crate) matches_changeable: fn(CsType<'_>) -> bool,
    pub(crate) prepare: fn(&mut Layouts<'_>),
}

/// What a hook returns that can make its method return at once.
#[derive(Clone, Copy, Debug)]
pub struct Skip {
    pub(crate) kind: Kind,
    /// The type as the library writes it.
    pub(crate) name: &'static str,
    pub(crate) matches: fn(CsType<'_>) -> bool,
    pub(crate) prepare: fn(&mut Layouts<'_>),
}

impl Hook {
    /// Looks up everything that the hook takes and returns.
    pub(crate) fn prepare(&self, layouts: &mut Layouts<'_>) {
        for parameter in self.parameters {
            (parameter.prepare)(layouts);
        }
        if let Some(skip) = self.skip {
            (skip.prepare)(layouts);
        }
    }

    /// Checks the hook while its library is compiled, where a panic ends the build.
    ///
    /// # Panics
    ///
    /// Panics if the hook runs after its method but wants to decide whether that runs.
    #[must_use]
    pub const fn checked(self) -> Self {
        assert!(
            !(self.after
                && matches!(
                    self.skip,
                    Some(Skip {
                        kind: Kind::Nothing,
                        ..
                    })
                )),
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
            slot: T::SLOT,
            matches: T::matches,
            matches_changeable: T::matches_changeable,
            prepare: T::prepare,
        }
    }
}

impl Skip {
    /// Returns whether the method goes on in any case, because the hook only wants a call.
    pub(crate) fn goes_on(&self) -> bool {
        matches!(self.kind, Kind::Then(_))
    }

    /// Describes the return type `T`, which the library writes as `name`, unless it always runs the method.
    #[must_use]
    pub const fn new<T: Outcome>(name: &'static str) -> Option<Self> {
        if matches!(T::KIND, Kind::Run) {
            return None;
        }
        Some(Self {
            kind: T::KIND,
            name,
            matches: T::matches,
            prepare: T::prepare,
        })
    }
}

/// Whether a method that returns nothing runs after its hook.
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
    note = "it returns nothing, or a `Flow` to decide whether the method runs",
    note = "for a method with a result, it returns a `ControlFlow` with that, as in `ControlFlow<i32>`",
    note = "to call another method, it returns an `Option` of a type from `call!`"
)]
pub trait Outcome {
    /// What it has for the caller of the method.
    const KIND: Kind;

    /// Returns whether it fits a method with this result.
    fn matches(result: CsType<'_>) -> bool {
        result.keyword() == Some("void")
    }

    /// Looks up the struct that it contains in the program.
    fn prepare(_layouts: &mut Layouts<'_>) {}

    /// Returns the decision, after writing the result for the caller to `place`.
    ///
    /// # Safety
    ///
    /// `place` must have room for the result of a method that `matches`, after `prepare` has found no problem.
    unsafe fn flow(self, place: *mut ()) -> Flow;
}

impl Outcome for () {
    const KIND: Kind = Kind::Run;

    unsafe fn flow(self, _place: *mut ()) -> Flow {
        Flow::Run
    }
}

impl Outcome for Flow {
    const KIND: Kind = Kind::Nothing;

    unsafe fn flow(self, _place: *mut ()) -> Flow {
        self
    }
}

/// Runs a hook, which returns the name of a parameter if that is null or of another class against its will.
///
/// No type can outlive the call, because the hook has to work with every scope.
pub fn run(
    target: &str,
    hook: impl for<'call> FnOnce(Scope<'call>) -> Result<Flow, &'static str>,
) -> Flow {
    // A panic that reaches .NET code ends the program, and its message is already out.
    let flow = catch_unwind(AssertUnwindSafe(|| match hook(Scope::new()) {
        Ok(flow) => flow,
        Err(parameter) => {
            eprintln!(
                "clrhook: skipped the hook of {target}, because `{parameter}` is null or of another class"
            );
            Flow::Run
        }
    }));
    flow.unwrap_or(Flow::Run)
}
