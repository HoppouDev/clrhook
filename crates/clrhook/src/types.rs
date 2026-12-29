//! The Rust types that hooks can use for the types of C#.

use std::marker::PhantomData;
use std::ptr::NonNull;

use clr_profiler_sys::CorElementType;

use crate::metadata::CsType;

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
    type During<'call>;
    /// The type of `Raw` in the signature of the call.
    #[doc(hidden)]
    const RAW: &'static [u8];

    /// Returns whether it can stand for a C# type.
    #[doc(hidden)]
    fn matches(cs_type: CsType<'_>) -> bool;

    /// Makes the argument out of what the method has handed over, unless that is null.
    ///
    /// # Safety
    ///
    /// `raw` must be from a method whose parameter `matches`.
    #[doc(hidden)]
    unsafe fn load<'call>(raw: &'call Self::Raw) -> Option<Self::During<'call>>;
}

/// Implements [`Type`] for numbers, with the C# types that they stand for.
macro_rules! numbers {
    ($($number:ty, $raw:ident, $($keyword:literal)|+;)+) => {$(
        // SAFETY: The method hands over the number itself, widened to 32 bits if it is smaller.
        unsafe impl Type for $number {
            type Raw = Self;
            type During<'call> = Self;
            const RAW: &'static [u8] = &[CorElementType::$raw.0 as u8];

            fn matches(cs_type: CsType<'_>) -> bool {
                matches!(cs_type.keyword(), Some($($keyword)|+))
            }

            unsafe fn load(raw: &Self) -> Option<Self> {
                Some(*raw)
            }
        }
    )+};
}

numbers! {
    i8, ELEMENT_TYPE_I4, "sbyte";
    u8, ELEMENT_TYPE_I4, "byte";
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

    unsafe fn load(raw: &u8) -> Option<Self> {
        Some(*raw != 0)
    }
}

/// An object of any class.
///
/// It stays alive and in place until the hook returns, and can't be kept any longer:
///
/// ```compile_fail,E0597
/// clrhook::hooks! {
///     "MyApp.Player:Greet" => fn on_greet(_player: clrhook::Object<'static>) {}
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Object<'call> {
    address: NonNull<()>,
    call: PhantomData<&'call ()>,
}

impl Object<'_> {
    /// Returns the address of the object, which starts with a pointer to its class.
    #[must_use]
    pub fn as_ptr(self) -> *const () {
        self.address.as_ptr()
    }
}

// SAFETY: The method hands over a reference to an object, which can't move before the call returns.
unsafe impl Type for Object<'_> {
    type Raw = Option<NonNull<()>>;
    type During<'call> = Object<'call>;
    const RAW: &'static [u8] = &[CorElementType::ELEMENT_TYPE_OBJECT.0 as u8];

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.is_object()
    }

    unsafe fn load<'call>(raw: &'call Self::Raw) -> Option<Object<'call>> {
        raw.map(|address| Object {
            address,
            call: PhantomData,
        })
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

    unsafe fn load<'call>(raw: &'call T::Raw) -> Option<Option<T::During<'call>>> {
        // SAFETY: The caller guarantees the same for `T`.
        Some(unsafe { T::load(raw) })
    }
}
