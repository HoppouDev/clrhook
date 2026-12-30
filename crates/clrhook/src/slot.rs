//! Arguments and results that a hook can replace with something new.

use std::fmt;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

use crate::layout::Layouts;
use crate::make::{Kind, Made};
use crate::metadata::CsType;
use crate::types::{ADDRESS, Scope, Type};

/// An argument or a result that a hook can replace with a new value of another Rust type.
///
/// `Old` is what the hook would take otherwise, and `New` is what a `ControlFlow` could have for a result:
///
/// ```
/// use clrhook::{Object, Slot, Str, hooks};
///
/// hooks! {
///     "MyApp.Player:Rename" => fn on_rename(_player: Object, name: Slot<Str, String>) {
///         let new = format!("the great {}", name.get());
///         name.set(new);
///     }
/// }
/// ```
///
/// The method makes the new object after the hook, so whatever a constructor throws goes to the caller of the method.
/// A slot can't be kept any longer than the hook runs:
///
/// ```compile_fail,E0521
/// use std::cell::RefCell;
///
/// use clrhook::{Slot, Str, hooks};
///
/// thread_local! {
///     static KEPT: RefCell<Option<Slot<'static, Str<'static>, String>>> = const { RefCell::new(None) };
/// }
///
/// hooks! {
///     "MyApp.Player:Rename" => fn on_rename(name: Slot<Str, String>) {
///         KEPT.set(Some(name));
///     }
/// }
/// ```
pub struct Slot<'call, Old, New> {
    old: Old,
    place: NonNull<Place>,
    new: PhantomData<fn(New)>,
    call: PhantomData<&'call ()>,
}

/// The local variable that the method makes for a slot.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Place {
    /// The address of the argument or result.
    old: Option<NonNull<()>>,
    /// The address for what the method needs to make the new value, or null once that is there.
    new: *mut (),
}

/// A slot for a new value of a type that is still unknown.
#[derive(Debug)]
pub struct AnySlot<'call, Old> {
    old: Old,
    place: NonNull<Place>,
    call: PhantomData<&'call ()>,
}

impl<'call, Old, New> From<AnySlot<'call, Old>> for Slot<'call, Old, New> {
    fn from(slot: AnySlot<'call, Old>) -> Self {
        Self {
            old: slot.old,
            place: slot.place,
            new: PhantomData,
            call: PhantomData,
        }
    }
}

impl<Old: Copy, New: Made> Slot<'_, Old, New> {
    /// Returns the value that the method has at the moment.
    #[must_use]
    pub fn get(&self) -> Old {
        self.old
    }

    /// Replaces the value for the method and everything that runs after this hook.
    pub fn set(self, new: New) {
        let mut place = self.place;
        // SAFETY: The method has made the variable for this call, and only this slot leads to it.
        let place = unsafe { place.as_mut() };
        // SAFETY: The method has made the other variable for this type.
        unsafe { new.write(place.new) };
        place.new = ptr::null_mut();
    }
}

impl<Old: fmt::Debug, New> fmt::Debug for Slot<'_, Old, New> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Slot").field(&self.old).finish()
    }
}

// SAFETY: The method hands over the address of a variable that it has made for the slot.
unsafe impl<Old: Type, New: Made> Type for Slot<'_, Old, New> {
    type Raw = Option<NonNull<()>>;
    type During<'call> = AnySlot<'call, Old::During<'call>>;
    const RAW: &'static [u8] = ADDRESS;
    const SLOT: Option<Kind> = Some(New::KIND);

    fn matches(_cs_type: CsType<'_>) -> bool {
        false
    }

    fn matches_changeable(cs_type: CsType<'_>) -> bool {
        Old::matches(cs_type) && New::matches(cs_type)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        Old::prepare(layouts);
        New::prepare(layouts);
    }

    unsafe fn load<'call>(raw: Self::Raw, scope: Scope<'call>) -> Option<Self::During<'call>> {
        let place = raw?.cast::<Place>();
        // SAFETY: The caller guarantees the variable of a slot.
        let old = unsafe { place.as_ref() }.old?;
        Some(AnySlot {
            // SAFETY: An argument or a result is in memory like a field.
            old: unsafe { Old::read(old, scope) }?,
            place,
            call: PhantomData,
        })
    }
}
