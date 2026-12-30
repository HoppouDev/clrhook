//! Hooks as `hooks!` declares them, and what runs when a method calls one.

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::layout::Layouts;
use crate::metadata::CsType;
use crate::object::Reference;
use crate::types::{Changeable, Scope, Type};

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
    /// What the function returns, if that can skip the method or replace its result.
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

/// What a hook hands over for the result of its method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Nothing, because the method always goes on.
    Run,
    /// Nothing, because the method has no result.
    Nothing,
    /// Plain data, or a struct with objects whose classes the method has to check.
    Value,
    /// An object, whose class the method has to check.
    Object,
    /// The address of a text, of which the method has to make a string.
    Text,
}

/// How many units of UTF-16 the length in front of a text takes.
pub(crate) const TEXT_LEN: usize = 2;

thread_local! {
    /// The text that a hook of this thread has returned last, with its length in front.
    ///
    /// The method makes a string of it before the thread can run another hook.
    static TEXT: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

/// What a hook can return.
#[diagnostic::on_unimplemented(
    message = "a hook can't return `{Self}`",
    note = "it returns nothing, or a `Flow` to decide whether the method runs",
    note = "for a method with a result, it returns a `ControlFlow` with a number, `bool` or type from `value!`",
    note = "for a method that returns an object, it returns a `ControlFlow` with an `Option`, as in `ControlFlow<Option<Str>>`",
    note = "for a method that returns a string, `ControlFlow<String>` makes a new one"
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

/// Writes the result that a `ControlFlow` may have, and returns what that means for the method.
///
/// # Safety
///
/// `place` must have room for a `T`.
unsafe fn write<T>(outcome: ControlFlow<T>, place: *mut ()) -> Flow {
    match outcome {
        ControlFlow::Continue(()) => Flow::Run,
        ControlFlow::Break(result) => {
            // SAFETY: The caller guarantees the room.
            unsafe { place.cast::<T>().write_unaligned(result) };
            Flow::Skip
        }
    }
}

impl<T: Changeable> Outcome for ControlFlow<T> {
    const KIND: Kind = Kind::Value;

    fn matches(result: CsType<'_>) -> bool {
        T::matches(result)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        // SAFETY: The caller guarantees room for this type.
        unsafe { write(self, place) }
    }
}

impl<T: Reference> Outcome for ControlFlow<Option<T>> {
    const KIND: Kind = Kind::Object;

    fn matches(result: CsType<'_>) -> bool {
        // A `class!` type can also stand for a struct, which isn't an object.
        result.is_object() && T::matches(result)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        // SAFETY: The caller guarantees room for a pointer, which is all that such an `Option` is.
        unsafe { write(self, place) }
    }
}

impl Outcome for ControlFlow<String> {
    const KIND: Kind = Kind::Text;

    fn matches(result: CsType<'_>) -> bool {
        matches!(result.keyword(), Some("string" | "object"))
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        let text = self.map_break(|text| TEXT.with_borrow_mut(|buffer| keep(&text, buffer)));
        // SAFETY: The caller guarantees room for the address.
        unsafe { write(text, place) }
    }
}

/// Puts a text into a buffer, in the way that the method expects it, and returns its address.
///
/// # Panics
///
/// Panics if the text is longer than a string can be.
fn keep(text: &str, buffer: &mut Vec<u16>) -> *const u16 {
    buffer.clear();
    buffer.extend([0; TEXT_LEN]);
    buffer.extend(text.encode_utf16());
    let len = i32::try_from(buffer.len() - TEXT_LEN).expect("the text should fit into a string");
    // SAFETY: The buffer starts with room for the length.
    unsafe { buffer.as_mut_ptr().cast::<i32>().write_unaligned(len) };
    buffer.as_ptr()
}

impl Outcome for ControlFlow<bool> {
    const KIND: Kind = Kind::Value;

    fn matches(result: CsType<'_>) -> bool {
        bool::matches(result)
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        // SAFETY: The caller guarantees room for a `bool`, which is a byte in C# as well.
        unsafe { write(self.map_break(u8::from), place) }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_text_behind_its_length() {
        let mut buffer = vec![7; 9];
        let address = keep("a\0😀", &mut buffer);
        assert_eq!(buffer, [4, 0, 0x61, 0, 0xd83d, 0xde00]);
        assert_eq!(address, buffer.as_ptr());
        keep("", &mut buffer);
        assert_eq!(buffer, [0, 0]);
    }
}
