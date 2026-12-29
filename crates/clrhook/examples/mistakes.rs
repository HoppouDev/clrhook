//! Hooks that don't fit the app of the end-to-end tests, each for another reason.

use clrhook::{Object, hooks};

hooks! {
    "MyApp.Methods.Pick" => fn no_colon(_number: i32) {}
    "MyApp.Nobody:Pick" => fn no_class(_number: i32) {}
    "System.SR:Format" => fn many_classes(_format: Object) {}
    "MyApp.Methods:Drop" => fn no_method(_number: i32) {}
    "MyApp.Methods:Pick" => fn no_overload(_number: f32) {}
    "MyApp.Player:Greet" => fn no_object(_other: Option<Object>) {}
    "MyApp.Methods:Generic" => fn no_type(_value: Object) {}
    "MyApp.Methods:Say" => fn no_choice(_text: Object) {}
    "MyApp.Entity:Move" => fn no_code(_entity: Object, _distance: i32) {}
    "MyApp.Methods:Loop" => fn no_mistake(_count: i32) {}
}
