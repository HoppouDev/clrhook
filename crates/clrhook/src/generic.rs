//! Values whose type in C# is a bare `T`.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::layout::Layouts;
use crate::make::{Boxing, Kind, Made};
use crate::metadata::{self, CsType, Program};
use crate::object::{OBJECT, Object};
use crate::types::{Scope, Type};

/// Where an object has the value of a struct or a number, counted in bytes from its start.
const VALUE: usize = 8;

/// A value whose type in C# is a type parameter such as the `T` of a `List<T>`.
///
/// The same method runs for every `T`, so each call checks whether its value is a `V`.
/// An `Option` is `None` if it isn't:
///
/// ```
/// use clrhook::{Generic, Object, hooks};
///
/// hooks! {
///     "System.Collections.Generic.List`1:Add" => fn on_add(_list: Object, item: Option<Generic<i32>>) {
///         if let Some(Generic(number)) = item {
///             println!("added the number {number}");
///         }
///     }
/// }
/// ```
///
/// `V` can be a number, `bool`, [`Object`], [`Str`](crate::Str) or a type from `class!` or `value!`.
/// For an `int?`, the value is an `int` or null.
///
/// Where a hook replaces such a value, `V` can be anything new that isn't an array:
///
/// ```
/// use std::ops::ControlFlow;
///
/// use clrhook::{Generic, Object, hooks};
///
/// hooks! {
///     "MyApp.Cache`1:Get" => fn on_get(_cache: Object) -> ControlFlow<Generic<String>> {
///         ControlFlow::Break(Generic("cached".to_owned()))
///     }
/// }
/// ```
///
/// If it isn't a `T`, the method throws an `InvalidCastException`.
/// An array has no `T` of its own but elements, as in `Vec<Generic<i32>>`:
///
/// ```compile_fail
/// use std::ops::ControlFlow;
///
/// use clrhook::{Generic, Object, hooks};
///
/// hooks! {
///     "MyApp.Cache`1:Get" => fn on_get(_cache: Object) -> ControlFlow<Generic<Vec<i32>>> {
///         ControlFlow::Break(Generic(vec![1]))
///     }
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Generic<V>(pub V);

/// A Rust type whose class a value can be checked for.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because .NET code relies on every item.
#[diagnostic::on_unimplemented(
    message = "a value of type `T` can't be checked for `{Self}`",
    note = "it can be a number, `bool`, `Object`, `Str` or a type from `class!` or `value!`",
    note = "null needs an `Option` around all of it, as in `Option<Generic<Str>>`"
)]
pub unsafe trait Concrete: Type {
    /// The full name in C#, or its keyword.
    #[doc(hidden)]
    const CLASS: &'static str;

    /// Returns what an attach has found out about the class.
    #[doc(hidden)]
    fn boxed() -> &'static Boxed;
}

/// What a class looks like as an object.
#[derive(Debug)]
pub struct Boxed {
    /// The ID that such objects start with.
    id: AtomicUsize,
    /// Whether the value is in the object instead of being the object.
    is_inside: AtomicBool,
}

impl Boxed {
    /// Returns room for what an attach finds out.
    #[must_use]
    #[expect(
        clippy::new_without_default,
        reason = "the macros need it in a constant"
    )]
    pub const fn new() -> Self {
        Self {
            id: AtomicUsize::new(0),
            is_inside: AtomicBool::new(false),
        }
    }

    /// Looks up the class with this name.
    pub(crate) fn find(&self, class: &str, program: &Program) -> Result<(), metadata::Error> {
        let argument = program.find_argument(class)?;
        let cs_type = argument.cs_type(program);
        self.id.store(cs_type.load()?, Ordering::Relaxed);
        self.is_inside
            .store(!cs_type.is_object(), Ordering::Relaxed);
        Ok(())
    }
}

// SAFETY: The method hands over an object that it makes of the value, and `load` checks its class.
unsafe impl<V: Concrete> Type for Generic<V> {
    type Raw = Option<NonNull<()>>;
    type During<'call> = Generic<V::During<'call>>;
    const RAW: &'static [u8] = OBJECT;

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.is_parameter()
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        V::prepare(layouts);
        layouts.find_boxed(V::CLASS, V::boxed());
    }

    unsafe fn load<'call>(raw: Self::Raw, scope: Scope<'call>) -> Option<Self::During<'call>> {
        let object = raw?;
        let boxed = V::boxed();
        if !Object::new(object, scope).is_a(boxed.id.load(Ordering::Relaxed)) {
            return None;
        }
        let place = if boxed.is_inside.load(Ordering::Relaxed) {
            // SAFETY: Such an object has its value behind the pointer to its class.
            unsafe { object.byte_add(VALUE) }
        } else {
            NonNull::from(&raw).cast()
        };
        // SAFETY: The value is of this type, and a reference to an object is in memory like a field.
        unsafe { V::read(place, scope) }.map(Generic)
    }
}

// SAFETY: The method makes the value of the type inside, and then checks whether it is a `T`.
unsafe impl<V: Made> Made for Generic<V> {
    const KIND: Kind = {
        assert!(
            !matches!(
                V::KIND,
                Kind::Array(_) | Kind::List(_) | Kind::Row(_) | Kind::Generic(_)
            ),
            "an array can't be `Generic`, but its elements can"
        );
        Kind::Generic(&Boxing {
            kind: V::KIND,
            class: V::CLASS,
        })
    };

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.is_parameter()
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        V::prepare(layouts);
    }

    unsafe fn write(self, place: *mut ()) {
        // SAFETY: The caller guarantees a variable for the value inside.
        unsafe { self.0.write(place) };
    }

    unsafe fn discard(place: *mut ()) {
        // SAFETY: The caller guarantees the value inside.
        unsafe { V::discard(place) };
    }
}
