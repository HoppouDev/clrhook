//! The Rust types that hooks can use for the types of C#.

use std::cell::Cell;
use std::marker::PhantomData;
use std::ptr::NonNull;

use clr_profiler_sys::CorElementType;

use crate::generic::{Boxed, Concrete};
use crate::layout::Layouts;
use crate::make::Kind;
use crate::metadata::CsType;

/// The type of an address in the signature of a call, which .NET knows as `ref byte`.
pub const ADDRESS: &[u8] = &[
    CorElementType::ELEMENT_TYPE_BYREF.0 as u8,
    CorElementType::ELEMENT_TYPE_U1.0 as u8,
];

/// The time in which a hook runs, so that nothing in the program can move or go away.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'call>(PhantomData<&'call ()>);

impl Scope<'_> {
    /// Starts the time of one call, or a part of it, which has to end before the method goes on.
    pub(crate) fn new() -> Self {
        Self(PhantomData)
    }
}

/// What a function returns that gets something with the lifetime of a call.
///
/// `class!` can only name the type of a field like this, because a library writes `Str` and not `Str<'call>`.
/// In `fn(&()) -> Str`, Rust gives both the same lifetime.
pub type Returned<'call, F> = <F as Returns<'call>>::Output;

/// The trait behind [`Returned`].
pub trait Returns<'call> {
    /// The type that the function returns.
    type Output;
}

impl<'call, F: Fn(&'call ()) -> T, T> Returns<'call> for F {
    type Output = T;
}

/// A Rust type that a hook can use for a parameter of a C# method.
///
/// The README of clrhook lists the types for each type of C#.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because .NET code relies on every item.
#[diagnostic::on_unimplemented(
    message = "a hook can't have a parameter of type `{Self}`",
    note = "the README of clrhook lists the types for each type of C#"
)]
pub unsafe trait Type {
    /// What the method hands over.
    #[doc(hidden)]
    type Raw;
    /// The same type, limited to the call of the hook.
    #[doc(hidden)]
    type During<'call>: 'call;
    /// The type of `Raw` in the signature of the call, unless the method hands over a struct or a `ref`.
    #[doc(hidden)]
    const RAW: &'static [u8];
    /// How the method makes what a [`Slot`](crate::Slot) gets, unless it is something else.
    #[doc(hidden)]
    const SLOT: Option<Kind> = None;

    /// Returns whether it can stand for the type of a parameter or field.
    #[doc(hidden)]
    fn matches(cs_type: CsType<'_>) -> bool;

    /// Returns the same for an argument or result that the hook can change, which is all that `&mut T` can stand for.
    #[doc(hidden)]
    fn matches_changeable(cs_type: CsType<'_>) -> bool {
        Self::matches(cs_type)
    }

    /// Looks up the classes and structs that it consists of in the program.
    #[doc(hidden)]
    fn prepare(_layouts: &mut Layouts<'_>) {}

    /// Makes the argument out of what the method has handed over, unless that is null or of another class.
    ///
    /// # Safety
    ///
    /// `raw` must be from a method whose parameter `matches`, after `prepare` has found no problem.
    #[doc(hidden)]
    unsafe fn load<'call>(raw: Self::Raw, scope: Scope<'call>) -> Option<Self::During<'call>>;

    /// Makes the same out of a field.
    ///
    /// # Safety
    ///
    /// `place` must be the address of a field whose type `matches`, after `prepare` has found no problem.
    #[doc(hidden)]
    unsafe fn read<'call>(place: NonNull<()>, scope: Scope<'call>) -> Option<Self::During<'call>> {
        let place = place.cast::<Self::Raw>();
        let raw = if place.is_aligned() {
            // SAFETY: The caller guarantees the field, which other threads may change meanwhile.
            unsafe { place.read_volatile() }
        } else {
            // SAFETY: The caller guarantees the field, which is part of a packed struct.
            unsafe { place.read_unaligned() }
        };
        // SAFETY: A field that isn't a struct holds the same as an argument.
        unsafe { Self::load(raw, scope) }
    }
}

/// A Rust type that looks the same in memory as a C# type, so that arrays can consist of it.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because .NET code relies on every item.
#[diagnostic::on_unimplemented(
    message = "`{Self}` doesn't look like a C# type in memory",
    note = "numbers and types from `value!` do, and objects do as `Option<...>`, because they can be null",
    note = "a `bool` in memory is a `u8`, because C# doesn't promise that it is 0 or 1"
)]
pub unsafe trait Element: Type {
    /// Whether it has no objects in it, so that it can be copied without the garbage collector.
    #[doc(hidden)]
    const PLAIN: bool = false;

    /// Returns whether it looks the same as a C# type.
    #[doc(hidden)]
    fn fits(cs_type: CsType<'_>) -> bool;
}

/// Plain data, which hooks can also change where it is.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because .NET code relies on every item.
#[diagnostic::on_unimplemented(
    message = "`{Self}` isn't plain data",
    note = "numbers and types from `value!` are, unless they have a lifetime because of objects in them",
    note = "a `bool` in memory is a `u8`, because C# doesn't promise that it is 0 or 1"
)]
pub unsafe trait Value: Element + Concrete + Copy + 'static {}

/// A type that hooks can change in an argument or a result, which is plain data or a struct with objects in it.
///
/// The method checks the classes of the objects after the hook.
/// They can't be changed anywhere else, because the garbage collector has to know of every change in an object.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because .NET code relies on every item.
#[diagnostic::on_unimplemented(
    message = "a hook can't change a `{Self}`",
    note = "it can change numbers, `bool` and types from `value!`, and replace an object or a string with a `Slot`"
)]
pub unsafe trait Changeable: Element + Concrete + Copy {}

// SAFETY: Plain data has no objects that need a check.
unsafe impl<T: Value> Changeable for T {}

/// Implements the traits for numbers, with the C# types that they stand for.
///
/// A second list has the types that only look like the number in memory.
macro_rules! numbers {
    ($($number:ty, $raw:ident, $($keyword:literal)|+ $(, $stored:literal)?;)+) => {$(
        // SAFETY: The method hands over the number itself, widened to 32 bits if it is smaller.
        unsafe impl Type for $number {
            type Raw = Self;
            type During<'call> = Self;
            const RAW: &'static [u8] = &[CorElementType::$raw.0 as u8];

            fn matches(cs_type: CsType<'_>) -> bool {
                matches!(cs_type.keyword(), Some($($keyword)|+))
            }

            unsafe fn load(raw: Self, _scope: Scope<'_>) -> Option<Self> {
                Some(raw)
            }
        }

        // SAFETY: The C# types have the same size, and every value is valid.
        unsafe impl Element for $number {
            const PLAIN: bool = true;

            fn fits(cs_type: CsType<'_>) -> bool {
                matches!(cs_type.keyword(), Some($($keyword)|+ $(| $stored)?))
            }
        }

        // SAFETY: The class has the same keyword.
        unsafe impl Concrete for $number {
            const CLASS: &'static str = [$($keyword),+][0];

            fn boxed() -> &'static Boxed {
                static BOXED: Boxed = Boxed::new();
                &BOXED
            }
        }

        // SAFETY: It is a number.
        unsafe impl Value for $number {}
    )+};
}

numbers! {
    i8, ELEMENT_TYPE_I4, "sbyte";
    u8, ELEMENT_TYPE_I4, "byte", "bool";
    i16, ELEMENT_TYPE_I4, "short";
    u16, ELEMENT_TYPE_I4, "ushort" | "char";
    i32, ELEMENT_TYPE_I4, "int";
    u32, ELEMENT_TYPE_I4, "uint";
    i64, ELEMENT_TYPE_I8, "long";
    u64, ELEMENT_TYPE_I8, "ulong";
    isize, ELEMENT_TYPE_I, "nint";
    usize, ELEMENT_TYPE_I, "nuint";
    f32, ELEMENT_TYPE_R4, "float";
    f64, ELEMENT_TYPE_R8, "double";
}

// SAFETY: The method hands over a byte widened to 32 bits, which may have any value.
unsafe impl Type for bool {
    type Raw = u8;
    type During<'call> = Self;
    const RAW: &'static [u8] = u8::RAW;

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.keyword() == Some("bool")
    }

    unsafe fn load(raw: u8, _scope: Scope<'_>) -> Option<Self> {
        Some(raw != 0)
    }
}

// SAFETY: The class has the same keyword.
unsafe impl Concrete for bool {
    const CLASS: &'static str = "bool";

    fn boxed() -> &'static Boxed {
        static BOXED: Boxed = Boxed::new();
        &BOXED
    }
}

// SAFETY: The method hands over the same as for `T`.
unsafe impl<T: Type> Type for Option<T> {
    type Raw = T::Raw;
    type During<'call> = Option<T::During<'call>>;
    const RAW: &'static [u8] = T::RAW;

    fn matches(cs_type: CsType<'_>) -> bool {
        T::matches(cs_type)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn load<'call>(raw: T::Raw, scope: Scope<'call>) -> Option<Option<T::During<'call>>> {
        // SAFETY: The caller guarantees the same for `T`.
        Some(unsafe { T::load(raw, scope) })
    }

    unsafe fn read<'call>(
        place: NonNull<()>,
        scope: Scope<'call>,
    ) -> Option<Option<T::During<'call>>> {
        // SAFETY: The caller guarantees the same for `T`.
        Some(unsafe { T::read(place, scope) })
    }
}

// SAFETY: The method hands over the address that its own argument holds.
unsafe impl<T: Element> Type for &T {
    type Raw = Option<NonNull<()>>;
    type During<'call> = &'call T::During<'call>;
    const RAW: &'static [u8] = ADDRESS;

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.referenced().is_some_and(T::fits)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn load<'call>(raw: Self::Raw, _scope: Scope<'call>) -> Option<&'call T::During<'call>> {
        // SAFETY: The caller guarantees such a type, which stays there during the call.
        Some(unsafe { aligned(raw?).as_ref() })
    }
}

// SAFETY: The method hands over the address that its own argument holds.
unsafe impl<T: Value> Type for &Cell<T> {
    type Raw = Option<NonNull<()>>;
    type During<'call> = &'call Cell<T>;
    const RAW: &'static [u8] = ADDRESS;

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.referenced_to_change().is_some_and(T::fits)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn load<'call>(raw: Self::Raw, _scope: Scope<'call>) -> Option<&'call Cell<T>> {
        // SAFETY: The caller guarantees such a type, and a `Cell` looks the same.
        Some(unsafe { aligned(raw?).as_ref() })
    }
}

// SAFETY: The method hands over the address of its own argument or result, which nothing else uses during the call.
unsafe impl<T: Changeable> Type for &mut T {
    type Raw = Option<NonNull<()>>;
    type During<'call> = &'call mut T::During<'call>;
    const RAW: &'static [u8] = ADDRESS;

    fn matches(_cs_type: CsType<'_>) -> bool {
        false
    }

    fn matches_changeable(cs_type: CsType<'_>) -> bool {
        T::matches(cs_type)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn load<'call>(
        raw: Self::Raw,
        _scope: Scope<'call>,
    ) -> Option<&'call mut T::During<'call>> {
        // SAFETY: The caller guarantees such an argument.
        Some(unsafe { aligned(raw?).as_mut() })
    }
}

// SAFETY: The method hands over the address of its own argument or result, which nothing else uses during the call.
unsafe impl Type for &mut bool {
    type Raw = Option<NonNull<()>>;
    type During<'call> = &'call mut bool;
    const RAW: &'static [u8] = ADDRESS;

    fn matches(_cs_type: CsType<'_>) -> bool {
        false
    }

    fn matches_changeable(cs_type: CsType<'_>) -> bool {
        bool::matches(cs_type)
    }

    unsafe fn load<'call>(raw: Self::Raw, _scope: Scope<'call>) -> Option<&'call mut bool> {
        let byte = raw?.cast::<u8>();
        // SAFETY: The caller guarantees such an argument, which is a byte with any value.
        let value = unsafe { byte.read() } != 0;
        // SAFETY: The same argument then has one of the two values that Rust knows.
        unsafe { byte.cast().write(value) };
        // SAFETY: It is a `bool` for Rust from now on.
        Some(unsafe { byte.cast().as_mut() })
    }
}

/// Checks that Rust can use an address of the program as a reference.
fn aligned<T>(address: NonNull<()>) -> NonNull<T> {
    let target = address.cast::<T>();
    assert!(
        target.is_aligned(),
        "a field of a packed struct can't be a reference in Rust"
    );
    target
}
