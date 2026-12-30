//! Hooks as `hooks!` declares them, and what runs when a method calls one.

use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::layout::Layouts;
use crate::metadata::CsType;
use crate::types::{Scope, Type, Value};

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
    /// What the function returns, if that decides whether the method runs.
    pub skip: Option<Skip>,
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

/// What a hook returns that can skip its method.
#[derive(Clone, Copy, Debug)]
pub struct Skip {
    /// The type as the library writes it.
    pub(crate) name: &'static str,
    pub(crate) matches: fn(CsType<'_>) -> bool,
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
            !(self.after && self.skip.is_some()),
            "an `after` hook can't skip the method, because that has already run"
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

impl Skip {
    /// Describes the return type `T`, which the library writes as `name`, unless it always runs the method.
    #[must_use]
    pub const fn new<T: Outcome>(name: &'static str) -> Option<Self> {
        if !T::CAN_SKIP {
            return None;
        }
        Some(Self {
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
    note = "for a method with a result, it returns a `ControlFlow` with a number, `bool` or type from `value!`"
)]
pub trait Outcome {
    /// Whether the method might not run.
    const CAN_SKIP: bool;

    /// Returns whether it can skip a method with this result.
    fn matches(result: CsType<'_>) -> bool {
        result.keyword() == Some("void")
    }

    /// Looks up the struct that it contains in the program.
    fn prepare(_layouts: &mut Layouts<'_>) {}

    /// Returns the decision, after writing the result of a skipped method to `place`.
    ///
    /// # Safety
    ///
    /// `place` must have room for the result of a method that `matches`, after `prepare` has found no problem.
    unsafe fn flow(self, place: *mut ()) -> Flow;
}

impl Outcome for () {
    const CAN_SKIP: bool = false;

    unsafe fn flow(self, _place: *mut ()) -> Flow {
        Flow::Run
    }
}

impl Outcome for Flow {
    const CAN_SKIP: bool = true;

    unsafe fn flow(self, _place: *mut ()) -> Flow {
        self
    }
}

impl<T: Value> Outcome for ControlFlow<T> {
    const CAN_SKIP: bool = true;

    fn matches(result: CsType<'_>) -> bool {
        T::matches(result)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        match self {
            Self::Continue(()) => Flow::Run,
            Self::Break(result) => {
                // SAFETY: The caller guarantees room for this type.
                unsafe { place.cast::<T>().write_unaligned(result) };
                Flow::Skip
            }
        }
    }
}

impl Outcome for ControlFlow<bool> {
    const CAN_SKIP: bool = true;

    fn matches(result: CsType<'_>) -> bool {
        bool::matches(result)
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        // SAFETY: The caller guarantees room for a `bool`, which is a byte in C# as well.
        unsafe { self.map_break(u8::from).flow(place) }
    }
}

/// Runs a hook, which returns the name of a parameter if that is null or of another class against its will.
///
/// No type can outlive the call, because the hook has to work with every scope.
///
/// # Safety
///
/// `place` must be what the outcome of the hook needs.
pub unsafe fn run<T: Outcome>(
    target: &str,
    place: *mut (),
    hook: impl for<'call> FnOnce(Scope<'call>) -> Result<T, &'static str>,
) -> Flow {
    // A panic that reaches .NET code ends the program, and its message is already out.
    let flow = catch_unwind(AssertUnwindSafe(|| match hook(Scope::new()) {
        // SAFETY: The caller guarantees the place.
        Ok(outcome) => unsafe { outcome.flow(place) },
        Err(parameter) => {
            eprintln!(
                "clrhook: skipped the hook of {target}, because `{parameter}` is null or of another class"
            );
            Flow::Run
        }
    }));
    flow.unwrap_or(Flow::Run)
}
