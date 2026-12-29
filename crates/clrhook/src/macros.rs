//! The macros that hook libraries are written with.

/// Declares the hooks of a library, which can use it only once.
///
/// It also adds the function `DllGetClassObject`, by which the runtime enters the library.
#[macro_export]
macro_rules! hooks {
    () => {
        #[unsafe(no_mangle)]
        unsafe extern "system" fn DllGetClassObject(
            _class: *const $crate::private::GUID,
            interface: *const $crate::private::GUID,
            object: *mut *mut ::core::ffi::c_void,
        ) -> i32 {
            // SAFETY: The runtime passes an interface to read and room for the object.
            unsafe { $crate::private::class_object(interface, object) }
        }
    };
}
