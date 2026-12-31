//! The macros that hook libraries are written with.

/// Declares the hooks of a library, which can use it only once.
///
/// Each hook is a function that runs whenever its method starts or returns.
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
/// A hook that returns a [`Flow`](crate::Flow) decides whether the method runs, if that returns nothing.
/// For a method with a result, it returns a [`ControlFlow`](std::ops::ControlFlow), whose `Break` has the result for the caller.
/// An `after` hook can do the same:
///
/// ```
/// use std::ops::ControlFlow;
///
/// clrhook::hooks! {
///     "MyApp.Player:GetArmor" => fn on_armor(_player: clrhook::Object) -> ControlFlow<i32> {
///         ControlFlow::Break(100)
///     }
/// }
/// ```
///
/// With `after` in front of the method, the function runs when the method returns.
/// It takes the result first, unless there is none, and can change that but not the arguments:
///
/// ```
/// clrhook::hooks! {
///     after "MyApp.Player:GetArmor" => fn on_armor(armor: &mut i32, _player: clrhook::Object) {
///         *armor *= 2;
///     }
/// }
/// ```
///
/// With `after async`, the function runs when the task that a method returns gets its value, and takes only that:
///
/// ```
/// clrhook::hooks! {
///     after async "MyApp.Shop:GetPrice" => fn on_price(price: &mut i32) {
///         *price /= 2;
///     }
/// }
/// ```
///
/// If the class has several methods with tasks and this name, the types of one's parameters follow it, as in `MyApp.Shop:GetPrice(string, int)`.
///
/// A nested class is written as `MyApp.Player+Stats` and a constructor as `MyApp.Player:.ctor`.
/// Where several assemblies have the class, one of them goes in front, such as `MyApp!MyApp.Player:TakeDamage`.
///
/// When a hook panics, or a parameter without `Option` is null, a message goes to the program's stderr.
/// The method then runs as if it had no hook.
#[macro_export]
macro_rules! hooks {
    (@after) => { false };
    (@after after $(async)?) => { true };
    (@awaited $(after)?) => { false };
    (@awaited after async) => { true };
    (
        @hook $target:literal, $after:expr, $awaited:expr,
        $hook:ident($($parameter:ident: $type:ty),*) $(-> $outcome:ty)?
    ) => {
        $crate::private::Hook {
            target: $target,
            function: || {
                extern "C" fn enter(
                    $($parameter: <$type as $crate::Type>::Raw,)*
                    place: *mut (),
                ) -> $crate::Flow {
                    $crate::private::run($target, |_scope| {
                        // SAFETY: The method has a parameter that matches the type.
                        let outcome = $hook($(unsafe { <$type as $crate::Type>::load($parameter, _scope) }
                            .ok_or(stringify!($parameter))?.into()),*);
                        // SAFETY: The method hands over the place that the outcome needs.
                        Ok(unsafe { $crate::private::Outcome::flow(outcome, place) })
                    })
                }
                enter as *const ()
            },
            parameters: &[$($crate::private::Parameter::new::<$type>(stringify!($type))),*],
            after: $after,
            awaited: $awaited,
            skip: [$($crate::private::Skip::new::<$outcome>(stringify!($outcome)),)? None][0],
        }.checked()
    };
    ($(
        $(#[$attribute:meta])*
        $($when:ident)* $target:literal => fn $hook:ident($($parameter:ident: $type:ty),* $(,)?)
        $(-> $outcome:ty)? $body:block
    )+) => {
        $(
            $(#[$attribute])*
            fn $hook<'call>(
                $($parameter: $crate::private::Returned<'call, fn(&()) -> $type>),*
            ) $(-> $crate::private::Returned<'call, fn(&()) -> $outcome>)? $body
        )+

        /// The function by which the runtime enters the library.
        #[unsafe(no_mangle)]
        unsafe extern "system" fn DllGetClassObject(
            _class: *const $crate::private::GUID,
            interface: *const $crate::private::GUID,
            object: *mut *mut ::core::ffi::c_void,
        ) -> i32 {
            const HOOKS: &[$crate::private::Hook] = &[$($crate::hooks!(
                @hook $target, $crate::hooks!(@after $($when)*), $crate::hooks!(@awaited $($when)*),
                $hook($($parameter: $type),*) $(-> $outcome)?
            )),+];
            // SAFETY: The runtime passes an interface to read and room for the object.
            unsafe { $crate::private::class_object(HOOKS, interface, object) }
        }
    };
}

/// Declares a Rust type for the objects of a C# class, which reads the fields that it names.
///
/// Each field becomes a method that reads it anew every time.
/// It has the same name as in C#, unless that follows it as text.
/// Properties count as fields if the compiler makes a field for them, and so do the fields of base classes.
///
/// ```
/// use clrhook::{Str, class, hooks};
///
/// class! {
///     struct Player = "MyApp.Player" {
///         health: i32,
///         name = "Name": Option<Str>,
///         target: Option<Player>,
///     }
/// }
///
/// hooks! {
///     "MyApp.Player:TakeDamage" => fn on_damage(player: Player, amount: i32) {
///         if let Some(name) = player.name() {
///             println!("{name} has {} HP, hit for {amount}", player.health());
///         }
///     }
/// }
/// ```
///
/// It stands for objects of the class and of all that inherit from it.
/// Where C# has a base class, an interface or `object`, `Option` is `None` for any other object.
///
/// A struct works as well, which is then the same with and without `ref`.
///
/// # Panics
///
/// The methods panic if a field without `Option` is null.
#[macro_export]
macro_rules! class {
    (
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident = $class:literal {
            $($(#[$field_attribute:meta])* $field:ident $(= $cs_name:literal)?: $type:ty),* $(,)?
        }
    ) => {
        $(#[$attribute])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(transparent)]
        $visibility struct $name<'call>($crate::Object<'call>);

        const _: () = {
            use ::core::option::Option as __Option;
            use ::core::ptr::NonNull as __NonNull;
            use ::core::sync::atomic::AtomicUsize as __Place;

            struct __Places {
                $($field: __Place,)*
            }

            static __PLACES: __Places = __Places {
                $($field: __Place::new(0),)*
            };

            static __VIEW: $crate::private::View = $crate::private::View {
                class: $class,
                id: __Place::new(0),
                fields: &[$((
                    $crate::private::Field::read::<$type>(
                        [$($cs_name,)? ::core::stringify!($field)][0],
                        ::core::stringify!($type),
                    ),
                    &__PLACES.$field,
                )),*],
            };

            impl<'call> $name<'call> {
                $(
                    $(#[$field_attribute])*
                    #[track_caller]
                    pub fn $field(self) -> $crate::private::Returned<'call, fn(&()) -> $type> {
                        let name = ::core::stringify!($field);
                        // SAFETY: `prepare` has found the field, whose type matches.
                        unsafe { self.0.field::<$type>(&__PLACES.$field, name) }
                    }
                )*
            }

            // SAFETY: `load` checks the class of every object.
            unsafe impl $crate::Type for $name<'_> {
                type Raw = __Option<__NonNull<()>>;
                type During<'call> = $name<'call>;
                const RAW: &'static [u8] = $crate::private::OBJECT;

                fn matches(cs_type: $crate::private::CsType<'_>) -> bool {
                    cs_type.leads_to($class)
                }

                fn prepare(layouts: &mut $crate::private::Layouts<'_>) {
                    layouts.locate(&__VIEW);
                }

                unsafe fn load<'call>(
                    raw: Self::Raw,
                    scope: $crate::private::Scope<'call>,
                ) -> __Option<$name<'call>> {
                    // SAFETY: The caller guarantees an object, or a struct if this is one.
                    unsafe { __VIEW.load(raw, scope) }.map($name)
                }

                unsafe fn read<'call>(
                    place: __NonNull<()>,
                    scope: $crate::private::Scope<'call>,
                ) -> __Option<$name<'call>> {
                    // SAFETY: The caller guarantees a field with an object, or a struct if this is one.
                    unsafe { __VIEW.read(place, scope) }.map($name)
                }
            }

            // SAFETY: `load` and `read` expect the class with this name.
            unsafe impl $crate::Concrete for $name<'_> {
                const CLASS: &'static str = $class;

                fn boxed() -> &'static $crate::private::Boxed {
                    static BOXED: $crate::private::Boxed = $crate::private::Boxed::new();
                    &BOXED
                }
            }

            // SAFETY: It is nothing but an object.
            unsafe impl $crate::Reference for $name<'_> {
                fn covers(cs_type: $crate::private::CsType<'_>) -> bool {
                    cs_type.is_always($class)
                }
            }
        };
    };
}

/// Declares a Rust struct for a C# struct.
///
/// It needs all fields of the C# struct in their order in memory, and attaching fails with that order if it is wrong.
/// A field has the same name as in C#, unless that follows it as text.
///
/// ```
/// clrhook::value! {
///     #[derive(PartialEq)]
///     struct Position = "MyApp.Position" {
///         x: f32,
///         y: f32,
///         layer = "Layer": u8,
///     }
/// }
/// ```
///
/// The name of a generic struct ends with the number of its types and then has them, as in ``System.ValueTuple`2<int, string[]>``:
///
/// ```
/// clrhook::value! {
///     struct MaybeInt = "System.Nullable`1<int>" {
///         has_value = "hasValue": u8,
///         value: i32,
///     }
/// }
/// ```
///
/// A struct with objects in it needs a lifetime, because they can't be kept any longer than the hook runs.
/// They can be null, so they are always an `Option`:
///
/// ```
/// use clrhook::{Object, Str, hooks, value};
///
/// value! {
///     struct Entry<'call> = "System.ValueTuple`2<string, int>" {
///         name = "Item1": Option<Str<'call>>,
///         score = "Item2": i32,
///     }
/// }
///
/// hooks! {
///     after "MyApp.Game:GetBest" => fn on_best(best: &mut Entry, _game: Object) {
///         best.score += 1;
///     }
/// }
/// ```
///
/// Such a struct can only be changed in an argument or a result, and not through a `Cell`:
///
/// ```compile_fail,E0277
/// clrhook::value! {
///     struct Hit<'call> = "MyApp.Hit" {
///         source: Option<clrhook::Str<'call>>,
///     }
/// }
///
/// clrhook::hooks! {
///     "MyApp.Game:Apply" => fn on_apply(_hit: &std::cell::Cell<Hit>) {}
/// }
/// ```
///
/// Without a lifetime it would be plain data, which objects aren't:
///
/// ```compile_fail,E0277
/// clrhook::value! {
///     struct Hit = "MyApp.Hit" {
///         source: Option<clrhook::Str<'static>>,
///     }
/// }
/// ```
#[macro_export]
macro_rules! value {
    // Last come the lifetime of the struct in its own implementations and in those of one call.
    (
        @declare $kind:ident, $plain:literal, $field_kind:ident, $lifetime:lifetime, [$($own:tt)*], [$($during:tt)*],
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident = $class:literal {
            $($(#[$field_attribute:meta])* $field:ident $(= $cs_name:literal)?: $type:ty),* $(,)?
        }
    ) => {
        $(#[$attribute])*
        #[allow(dead_code, reason = "a library also has to declare the fields that it doesn't use")]
        #[derive(Clone, Copy, Debug)]
        #[repr(C)]
        $visibility struct $name $($own)* {
            $($(#[$field_attribute])* pub $field: $type,)*
        }

        // SAFETY: The method hands over the address of a struct, which looks the same after `prepare`.
        unsafe impl $($own)* $crate::Type for $name $($own)* {
            type Raw = ::core::option::Option<::core::ptr::NonNull<()>>;
            type During<'during> = $name $($during)*;
            const RAW: &'static [u8] = $crate::private::ADDRESS;

            fn matches(cs_type: $crate::private::CsType<'_>) -> bool {
                cs_type.is_struct_named($class)
            }

            fn prepare(layouts: &mut $crate::private::Layouts<'_>) {
                layouts.compare(const {
                    &$crate::private::Declaration {
                        class: $class,
                        size: ::core::mem::size_of::<Self>(),
                        fields: &[$((
                            $crate::private::Field::$field_kind::<$lifetime, $type>(
                                [$($cs_name,)? ::core::stringify!($field)][0],
                                ::core::stringify!($type),
                            ),
                            ::core::mem::offset_of!(Self, $field),
                        )),*],
                    }
                });
            }

            unsafe fn load<'during>(
                raw: Self::Raw,
                _scope: $crate::private::Scope<'during>,
            ) -> ::core::option::Option<$name $($during)*> {
                let place = raw?.cast::<$name $($during)*>();
                // SAFETY: The caller guarantees such a struct, which may be part of a packed one.
                ::core::option::Option::Some(unsafe { place.read_unaligned() })
            }

            unsafe fn read<'during>(
                place: ::core::ptr::NonNull<()>,
                scope: $crate::private::Scope<'during>,
            ) -> ::core::option::Option<$name $($during)*> {
                // SAFETY: The caller guarantees such a struct as the field.
                unsafe { Self::load(::core::option::Option::Some(place), scope) }
            }
        }

        // SAFETY: `prepare` compares its size and all fields with those of the C# struct.
        unsafe impl $($own)* $crate::Element for $name $($own)* {
            const PLAIN: bool = $plain;

            fn fits(cs_type: $crate::private::CsType<'_>) -> bool {
                cs_type.is_struct_named($class)
            }
        }

        // SAFETY: It looks the same as the struct with this name after `prepare`.
        unsafe impl $($own)* $crate::Concrete for $name $($own)* {
            const CLASS: &'static str = $class;

            fn boxed() -> &'static $crate::private::Boxed {
                static BOXED: $crate::private::Boxed = $crate::private::Boxed::new();
                &BOXED
            }
        }

        // SAFETY: `Field` allows only fields that make it so.
        unsafe impl $($own)* $crate::$kind for $name $($own)* {}
    };
    (
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident = $($rest:tt)*
    ) => {
        $crate::value! {
            @declare Value, true, stored, 'static, [], [],
            $(#[$attribute])* $visibility struct $name = $($rest)*
        }
    };
    (
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident<$lifetime:lifetime> = $($rest:tt)*
    ) => {
        $crate::value! {
            @declare Changeable, false, held, $lifetime, [<$lifetime>], [<'during>],
            $(#[$attribute])* $visibility struct $name = $($rest)*
        }
    };
}

/// Declares a Rust type for new objects of a C# class, or for a new struct with such objects.
///
/// It has what a constructor of the class takes, in the same order but with any names.
/// Their types pick the constructor, as those of a hook pick the overload.
///
/// ```
/// use std::ops::ControlFlow;
///
/// use clrhook::{Object, hooks, new};
///
/// new! {
///     struct NewPlayer = "MyApp.Player" {
///         name: String,
///         health: i32,
///     }
/// }
///
/// hooks! {
///     "MyApp.Game:Spawn" => fn on_spawn(_game: Object) -> ControlFlow<NewPlayer> {
///         ControlFlow::Break(NewPlayer { name: "Ann".to_owned(), health: 100 })
///     }
/// }
/// ```
///
/// The method calls the constructor after the hook, so whatever that throws goes to the caller of the method.
///
/// A constructor can also take objects that the hook has, for which the type needs a lifetime.
/// Another type from `new!` makes the object first that the constructor takes:
///
/// ```
/// use clrhook::{Object, new};
///
/// new! {
///     struct NewWeapon = "MyApp.Weapon" {
///         damages: Vec<i32>,
///     }
/// }
///
/// new! {
///     struct NewHit<'call> = "MyApp.Hit" {
///         source: Option<Object<'call>>,
///         weapon: NewWeapon,
///     }
/// }
/// ```
///
/// A `Vec` of such types makes an array:
///
/// ```
/// clrhook::new! {
///     struct NewTeam = "MyApp.Team" {
///         names: Vec<String>,
///         scores: Vec<Vec<i32>>,
///     }
/// }
/// ```
///
/// Objects that the hook has can't be in a `Vec`, where the garbage collector doesn't find them:
///
/// ```compile_fail
/// use std::ops::ControlFlow;
///
/// use clrhook::{Object, hooks};
///
/// hooks! {
///     "MyApp.Game:GetPlayers" => fn on_players(game: Object) -> ControlFlow<Vec<Option<Object>>> {
///         ControlFlow::Break(vec![Some(game)])
///     }
/// }
/// ```
///
/// They need an array of a fixed size instead:
///
/// ```
/// use std::ops::ControlFlow;
///
/// use clrhook::{Object, hooks};
///
/// hooks! {
///     "MyApp.Game:GetPlayers" => fn on_players(game: Object) -> ControlFlow<[Option<Object>; 1]> {
///         ControlFlow::Break([Some(game)])
///     }
/// }
/// ```
///
/// For a struct, it has all fields of that in any order, with the same names as in C# unless those follow as text:
///
/// ```
/// use std::ops::ControlFlow;
///
/// use clrhook::{Object, hooks, new};
///
/// new! {
///     struct NewEntry = "System.ValueTuple`2<string, int>" {
///         name = "Item1": String,
///         score = "Item2": i32,
///     }
/// }
///
/// hooks! {
///     "MyApp.Game:GetBest" => fn on_best(_game: Object) -> ControlFlow<NewEntry> {
///         ControlFlow::Break(NewEntry { name: "Ann".to_owned(), score: 100 })
///     }
/// }
/// ```
#[macro_export]
macro_rules! new {
    (
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident $(<$lifetime:lifetime>)? = $class:literal {
            $($(#[$input_attribute:meta])* $input:ident $(= $cs_name:literal)?: $type:ty),* $(,)?
        }
    ) => {
        $crate::__made! {
            $(#[$attribute])*
            $visibility struct $name $(<$lifetime>)? = $class, ::core::option::Option::None, takes $class {
                $($(#[$input_attribute])* $input $(= $cs_name)?: $type),*
            }
        }
    };
}

/// Declares a Rust type for calls of a C# method, which run after a hook.
///
/// It takes what the method takes, in the same order but with any names, and first the object itself if the method isn't static.
/// A hook that returns an `Option` of it makes the hooked method call the other one, and then go on as usual:
///
/// ```
/// use clrhook::{Object, call, hooks};
///
/// call! {
///     struct Heal<'call> = "MyApp.Player:Heal" {
///         player: Option<Object<'call>>,
///         amount: i32,
///     }
/// }
///
/// hooks! {
///     "MyApp.Player:Move" => fn on_move(player: Object, _distance: i32) -> Option<Heal> {
///         Some(Heal { player: Some(player), amount: 5 })
///     }
/// }
/// ```
///
/// Setters of properties are methods as well, such as `MyApp.Player:set_Name`.
/// Nothing happens if the object is null, but whatever the method throws goes to the caller of the hooked one.
/// The method runs with its own hooks, so a hook that calls the method it belongs to never ends.
///
/// With the full name of its result behind an arrow, a call can be anywhere that a new object can be.
/// That includes another call, so this finds a player first:
///
/// ```
/// use clrhook::{Object, call};
///
/// call! {
///     struct FindPlayer<'call> = "MyApp.World:Find" -> "MyApp.Player" {
///         world: Option<Object<'call>>,
///         name: String,
///     }
/// }
///
/// call! {
///     struct Heal<'call> = "MyApp.Player:Heal" {
///         player: FindPlayer<'call>,
///         amount: i32,
///     }
/// }
/// ```
///
/// Something from `new!` has no method that could run on its own:
///
/// ```compile_fail
/// use clrhook::{hooks, new};
///
/// new! {
///     struct NewPlayer = "MyApp.Player" {}
/// }
///
/// hooks! {
///     "MyApp.Game:Tick" => fn on_tick() -> Option<NewPlayer> {
///         None
///     }
/// }
/// ```
#[macro_export]
macro_rules! call {
    (
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident $(<$lifetime:lifetime>)? = $method:literal $(-> $result:literal)? {
            $($(#[$input_attribute:meta])* $input:ident: $type:ty),* $(,)?
        }
    ) => {
        $crate::__made! {
            $(#[$attribute])*
            $visibility struct $name $(<$lifetime>)? = $method,
            [$(::core::option::Option::Some($result),)? ::core::option::Option::None][0],
            gets $($result)? {
                $($(#[$input_attribute])* $input: $type),*
            }
        }

        // SAFETY: Its name is that of a method.
        unsafe impl $(<$lifetime>)? $crate::Called for $name $(<$lifetime>)? {}
    };
}

/// Declares what `new!` and `call!` have in common.
#[doc(hidden)]
#[macro_export]
macro_rules! __made {
    (
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident $(<$lifetime:lifetime>)? = $class:literal, $result:expr, $matches:ident $($made:literal)? {
            $($(#[$input_attribute:meta])* $input:ident $(= $cs_name:literal)?: $type:ty),*
        }
    ) => {
        $(#[$attribute])*
        #[derive(Clone, Debug)]
        $visibility struct $name $(<$lifetime>)? {
            $($(#[$input_attribute])* pub $input: $type,)*
        }

        const _: () = {
            use ::core::sync::atomic::{AtomicUsize as __Place, Ordering as __Ordering};

            const __NAMES: &[&str] = &[$(::core::stringify!($input)),*];
            static __PLACES: [__Place; __NAMES.len()] =
                [const { __Place::new(0) }; __NAMES.len()];

            // SAFETY: Each input goes where the attach has put it, and does the same for itself.
            unsafe impl $(<$lifetime>)? $crate::Made for $name $(<$lifetime>)? {
                const KIND: $crate::private::Kind =
                    $crate::private::Kind::New(&$crate::private::Constructor {
                        class: $class,
                        result: $result,
                        inputs: &[$(
                            $crate::private::Input::new::<$type>(
                                [$($cs_name,)? ::core::stringify!($input)][0],
                                ::core::stringify!($type),
                            )
                        ),*],
                        places: || &__PLACES,
                    });

                fn matches(_cs_type: $crate::private::CsType<'_>) -> bool {
                    // Without a name for its result, a call has none that anything could use.
                    [$(_cs_type.$matches($made),)? false][0]
                }

                fn prepare(_layouts: &mut $crate::private::Layouts<'_>) {
                    $(<$type as $crate::Made>::prepare(_layouts);)*
                }

                unsafe fn write(self, _place: *mut ()) {
                    let mut _places = __PLACES.iter().map(|one| one.load(__Ordering::Relaxed));
                    $(
                        let place = _place.wrapping_byte_add(_places.next().unwrap_or_default());
                        // SAFETY: The caller guarantees the variable, which has the input there.
                        unsafe { $crate::Made::write(self.$input, place) };
                    )*
                }
            }
        };
    };
}

/// Declares a Rust type for new delegates of a C# type, which call a function.
///
/// The function takes what the delegate gets and returns its result, with the same types as a hook.
///
/// ```
/// use clrhook::{Object, Slot, delegate, hooks};
///
/// delegate! {
///     struct Double = "System.Func`2<int, int>" => fn(number: i32) -> i32 {
///         number * 2
///     }
/// }
///
/// hooks! {
///     "MyApp.Player:Watch" => fn on_watch(_player: Object, change: Slot<Object, Double>) {
///         change.set(Double);
///     }
/// }
/// ```
///
/// All delegates of a type share the function, so what one needs to remember goes into a `static`.
/// When the function panics, or gets a null without `Option`, a message goes to the program's stderr.
/// The delegate then throws an `InvalidOperationException` if it has a result, and else returns.
#[macro_export]
macro_rules! delegate {
    (@outcome) => { $crate::Flow };
    (@outcome $outcome:ty) => { ::core::ops::ControlFlow<$outcome> };
    (@end $body:expr) => {{
        let () = $body;
        $crate::Flow::Skip
    }};
    (@end $body:expr, $outcome:ty) => { ::core::ops::ControlFlow::Break($body) };
    (
        $(#[$attribute:meta])*
        $visibility:vis struct $name:ident = $class:literal =>
        fn($($parameter:ident: $type:ty),* $(,)?) $(-> $outcome:ty)? $body:block
    ) => {
        $(#[$attribute])*
        #[derive(Clone, Copy, Debug)]
        $visibility struct $name;

        const _: () = {
            fn __function<'call>(
                $($parameter: $crate::private::Returned<'call, fn(&()) -> $type>),*
            ) $(-> $crate::private::Returned<'call, fn(&()) -> $outcome>)? $body

            fn __hook<'call>(
                $($parameter: $crate::private::Returned<'call, fn(&()) -> $type>),*
            ) -> $crate::private::Returned<'call, fn(&()) -> $crate::delegate!(@outcome $($outcome)?)> {
                $crate::delegate!(@end __function($($parameter),*) $(, $outcome)?)
            }

            // SAFETY: The method makes a delegate, for which it needs nothing.
            unsafe impl $crate::Made for $name {
                const KIND: $crate::private::Kind =
                    $crate::private::Kind::Delegate(&$crate::private::Delegate {
                        hook: $crate::hooks!(
                            @hook $class, false, false, __hook($($parameter: $type),*)
                            -> $crate::delegate!(@outcome $($outcome)?)
                        ),
                        result: ::core::concat!("" $(, ::core::stringify!($outcome))?),
                    });

                fn matches(cs_type: $crate::private::CsType<'_>) -> bool {
                    cs_type.takes($class)
                }

                fn prepare(layouts: &mut $crate::private::Layouts<'_>) {
                    let $crate::private::Kind::Delegate(delegate) = Self::KIND else {
                        return;
                    };
                    delegate.prepare(layouts);
                }

                unsafe fn write(self, _place: *mut ()) {}
            }
        };
    };
}
