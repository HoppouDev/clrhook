//! The macros that hook libraries are written with.

/// Declares the hooks of a library, which can use it only once.
///
/// Each hook is a function that runs whenever its method starts.
/// It takes all of the method's parameters, after the object if the method isn't static.
/// Their types pick the overload.
///
/// ```
/// use clrhook::{Object, hooks};
///
/// hooks! {
///     "MyApp.Player:TakeDamage" => fn on_damage(_player: Object, amount: i32) {
///         println!("hit for {amount}");
///     }
/// }
/// ```
///
/// A nested class is written as `MyApp.Player+Stats` and a constructor as `MyApp.Player:.ctor`.
/// Where several assemblies have the class, one of them goes in front, such as `MyApp!MyApp.Player:TakeDamage`.
///
/// When a hook panics, or a parameter without `Option` is null, a message goes to the program's stderr.
/// The method then runs as if it had no hook.
#[macro_export]
macro_rules! hooks {
    ($(
        $(#[$attribute:meta])*
        $target:literal => fn $hook:ident($($parameter:ident: $type:ty),* $(,)?) $body:block
    )+) => {
        $($(#[$attribute])* fn $hook($($parameter: $type),*) $body)+

        /// The function by which the runtime enters the library.
        #[unsafe(no_mangle)]
        unsafe extern "system" fn DllGetClassObject(
            _class: *const $crate::private::GUID,
            interface: *const $crate::private::GUID,
            object: *mut *mut ::core::ffi::c_void,
        ) -> i32 {
            const HOOKS: &[$crate::private::Hook] = &[$($crate::private::Hook {
                target: $target,
                function: || {
                    extern "C" fn enter($($parameter: <$type as $crate::Type>::Raw),*) {
                        $crate::private::run($target, || {
                            // SAFETY: The method has a parameter that matches the type.
                            $hook($(unsafe { <$type as $crate::Type>::load(&$parameter) }
                                .ok_or(stringify!($parameter))?),*);
                            Ok(())
                        });
                    }
                    enter as *const ()
                },
                parameters: &[$($crate::private::Parameter::new::<$type>(stringify!($type))),*],
            }),+];
            // SAFETY: The runtime passes an interface to read and room for the object.
            unsafe { $crate::private::class_object(HOOKS, interface, object) }
        }
    };
}
