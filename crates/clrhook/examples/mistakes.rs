//! Hooks that don't fit the app of the end-to-end tests, each for another reason.

use std::cell::Cell;

use clrhook::{Object, hooks, value};

value! {
    struct Vector3 = "System.Numerics.Vector3" {
        x = "X": f32,
        y = "Y": f32,
        z = "Z": f32,
    }
}

value! {
    struct WrongFields = "MyApp.Position" {
        layer: u8,
        x: f32,
        z: i16,
    }
}

value! {
    struct WrongName = "MyApp.Positon" {
        layer: u8,
    }
}

value! {
    struct WrongOrder = "MyApp.Big" {
        flag = "Flag": u8,
        a = "A": i64,
        inner = "Inner": WrongFields,
    }
}

value! {
    struct WrongPlaces = "MyApp.Union" {
        number = "Number": i32,
        same = "Same": f32,
    }
}

value! {
    struct NoStruct = "MyApp.Player" {}
}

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
    "MyApp.Methods:Spans" => fn no_generics(_span: usize, _number: i32) {}
    "MyApp.Methods:Text" => fn wrong_name(_text: Option<WrongName>) {}
    "MyApp.Methods:Arrays" => fn wrong_elements(
        _numbers: &[u32], _flags: &[u8], _positions: &[WrongFields], _names: Object,
    ) {}
    "MyApp.Methods:Structs" => fn wrong_order(
        _vector: Vector3, _position: WrongFields, _big: WrongOrder, _last: Vector3,
    ) {}
    "MyApp.Position:Move" => fn wrong_fields_again(_position: &Cell<WrongFields>, _distance: i16) {}
    "MyApp.Methods:Unions" => fn wrong_places(_union: WrongPlaces) {}
    "MyApp.Player:Greet" => fn no_struct(_player: NoStruct, _other: Object) {}
    "MyApp.Methods:Loop" => fn no_mistake(_count: i32) {}
}
