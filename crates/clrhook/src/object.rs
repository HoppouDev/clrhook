//! Objects of the program, which stay where they are while a hook runs.

use std::fmt;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::atomic::{AtomicUsize, Ordering};

use clr_profiler_sys::CorElementType;

use crate::generic::{Boxed, Concrete};
use crate::layout::Layouts;
use crate::metadata::CsType;
use crate::types::{Element, Scope, Type};

/// Where a string has its length and its text, counted in bytes from its start.
pub(crate) const STRING_LEN: usize = 8;
pub(crate) const STRING_TEXT: usize = 12;
/// Where an array has its length and its first element, counted in bytes from its start.
const ARRAY_LEN: usize = 8;
pub(crate) const ARRAY_ELEMENTS: usize = 16;
/// Where a class has its base class, counted in bytes from its start.
const BASE_CLASS: usize = 16;
/// The type of an object in the signature of a call.
pub const OBJECT: &[u8] = &[CorElementType::ELEMENT_TYPE_OBJECT.0 as u8];

/// A Rust type for objects, which can't be null.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because it has to be nothing but an [`Object`].
pub unsafe trait Reference: Type {
    /// Returns whether all objects of a C# type are of this one, so that nothing has to check them.
    #[doc(hidden)]
    fn covers(cs_type: CsType<'_>) -> bool {
        Self::matches(cs_type)
    }
}

// SAFETY: C# has a pointer in memory that can be null, and so does Rust with `Option`.
unsafe impl<T: Reference> Element for Option<T> {
    fn fits(cs_type: CsType<'_>) -> bool {
        T::covers(cs_type)
    }
}

/// Returns the ID of the class that a class inherits from, or 0 if there is none.
///
/// # Safety
///
/// The ID must be that of a class which the program has loaded.
pub(crate) unsafe fn base_class(class: usize) -> usize {
    let base = ptr::with_exposed_provenance::<usize>(class + BASE_CLASS);
    // SAFETY: The ID is the address of the class, whose places `Program::layout` compares.
    unsafe { base.read() }
}

/// An object of any class.
///
/// It stays alive and in place until the hook returns, and can't be kept any longer:
///
/// ```compile_fail,E0521
/// clrhook::hooks! {
///     "MyApp.Player:Greet" => fn on_greet(_player: clrhook::Object<'static>) {}
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Object<'call> {
    address: NonNull<()>,
    call: PhantomData<&'call ()>,
}

impl<'call> Object<'call> {
    /// Takes an address that is that of an object as long as the scope lasts.
    pub(crate) fn new(address: NonNull<()>, _scope: Scope<'call>) -> Self {
        Self {
            address,
            call: PhantomData,
        }
    }

    /// Returns the address of the object, which starts with a pointer to its class.
    #[must_use]
    pub fn as_ptr(self) -> *const () {
        self.address.as_ptr()
    }

    /// Returns whether its class is the one with this ID or inherits from it.
    pub(crate) fn is_a(self, class: usize) -> bool {
        // SAFETY: Every object starts with the ID of its class.
        let mut own = unsafe { self.address.cast::<usize>().read() };
        while own != class && own != 0 {
            // SAFETY: The classes of objects are loaded, and so are those that they inherit from.
            own = unsafe { base_class(own) };
        }
        own == class
    }

    /// Reads a field that `View` has found at this place, where a struct counts as an object.
    ///
    /// # Panics
    ///
    /// Panics if the field is null or an object of another class, unless `T` is an `Option`.
    ///
    /// # Safety
    ///
    /// The object must have a field there whose type `T` matches.
    #[doc(hidden)]
    #[track_caller]
    pub unsafe fn field<T: Type>(self, offset: &AtomicUsize, name: &str) -> T::During<'call> {
        // SAFETY: The caller guarantees the field.
        let place = unsafe { self.address.byte_add(offset.load(Ordering::Relaxed)) };
        // SAFETY: The caller guarantees the type, and the object lives as long as the scope.
        let Some(field) = (unsafe { T::read(place, Scope::new()) }) else {
            panic!("the field {name} is null or of another class");
        };
        field
    }

    /// Returns the elements of a string or an array.
    ///
    /// # Safety
    ///
    /// The object must have a length and that many elements in these places.
    unsafe fn elements<T>(self, len: usize, first: usize) -> &'call [T] {
        // SAFETY: The caller guarantees that the object goes beyond its length.
        let len = unsafe { self.address.byte_add(len) }.cast::<u32>();
        // SAFETY: The caller guarantees that the object goes at least up to its first element.
        let first = unsafe { self.address.byte_add(first) }.cast::<T>();
        // SAFETY: The caller guarantees that the length is there.
        let len = unsafe { len.read() };
        // SAFETY: The caller guarantees the elements, which stay during the call.
        unsafe { slice::from_raw_parts(first.as_ptr(), len as usize) }
    }
}

// SAFETY: The method hands over a reference to an object, which can't move before the call returns.
unsafe impl Type for Object<'_> {
    type Raw = Option<NonNull<()>>;
    type During<'call> = Object<'call>;
    const RAW: &'static [u8] = OBJECT;

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.is_object()
    }

    unsafe fn load<'call>(raw: Self::Raw, scope: Scope<'call>) -> Option<Object<'call>> {
        Some(Object::new(raw?, scope))
    }
}

// SAFETY: It is an object.
unsafe impl Reference for Object<'_> {}

// SAFETY: The class has the same keyword.
unsafe impl Concrete for Object<'_> {
    const CLASS: &'static str = "object";

    fn boxed() -> &'static Boxed {
        static BOXED: Boxed = Boxed::new();
        &BOXED
    }
}

/// A string.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Str<'call>(Object<'call>);

impl<'call> Str<'call> {
    /// Returns the text in UTF-16, which is how .NET keeps it.
    #[must_use]
    pub fn as_utf16(self) -> &'call [u16] {
        // SAFETY: The object is a string, and `check_string_layout` has compared the places.
        unsafe { self.0.elements(STRING_LEN, STRING_TEXT) }
    }
}

impl fmt::Display for Str<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&String::from_utf16_lossy(self.as_utf16()))
    }
}

impl fmt::Debug for Str<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&String::from_utf16_lossy(self.as_utf16()), f)
    }
}

// SAFETY: The method hands over a reference to a string, which can't move before the call returns.
unsafe impl Type for Str<'_> {
    type Raw = Option<NonNull<()>>;
    type During<'call> = Str<'call>;
    const RAW: &'static [u8] = OBJECT;

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.keyword() == Some("string")
    }

    unsafe fn load<'call>(raw: Self::Raw, scope: Scope<'call>) -> Option<Str<'call>> {
        Some(Str(Object::new(raw?, scope)))
    }
}

// SAFETY: It is an object.
unsafe impl Reference for Str<'_> {}

// SAFETY: The class has the same keyword.
unsafe impl Concrete for Str<'_> {
    const CLASS: &'static str = "string";

    fn boxed() -> &'static Boxed {
        static BOXED: Boxed = Boxed::new();
        &BOXED
    }
}

// SAFETY: The method hands over a reference to an array, which can't move before the call returns.
unsafe impl<T: Element> Type for &[T] {
    type Raw = Option<NonNull<()>>;
    type During<'call> = &'call [T::During<'call>];
    const RAW: &'static [u8] = OBJECT;

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.element().is_some_and(T::fits)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn load<'call>(
        raw: Self::Raw,
        scope: Scope<'call>,
    ) -> Option<&'call [T::During<'call>]> {
        // SAFETY: The caller guarantees an array of such elements.
        Some(unsafe { Object::new(raw?, scope).elements(ARRAY_LEN, ARRAY_ELEMENTS) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A string or an array of numbers with 64 bits, as .NET has it in memory.
    #[repr(C, align(8))]
    struct Fake<T> {
        class: usize,
        len: u32,
        content: T,
    }

    #[test]
    fn reads_strings_in_utf_16() {
        let text = [0x48, 0xe9, 0xd83d, 0xde00, 0xd800, 0xffff];
        let string = Fake {
            class: 0,
            len: 5,
            content: text,
        };
        // SAFETY: The value looks like a string, and the scope ends before it.
        let string = unsafe { Str::load(Some(NonNull::from(&string).cast()), Scope::new()) };
        assert_eq!(string.unwrap().as_utf16(), &text[..5]);
        assert_eq!(string.unwrap().to_string(), "Hé😀\u{fffd}");
        assert_eq!(format!("{:?}", string.unwrap()), "\"Hé😀\u{fffd}\"");
    }

    #[test]
    fn reads_arrays_behind_their_padding() {
        let array = Fake {
            class: 0,
            len: 3,
            content: [1.5, -2.5, 4.0, 9.0],
        };
        // SAFETY: The value looks like an array, and the scope ends before it.
        let elements = unsafe { <&[f64]>::load(Some(NonNull::from(&array).cast()), Scope::new()) };
        assert_eq!(elements, Some(&[1.5, -2.5, 4.0][..]));
        // SAFETY: Null needs no object.
        assert_eq!(unsafe { <&[f64]>::load(None, Scope::new()) }, None);
    }
}
