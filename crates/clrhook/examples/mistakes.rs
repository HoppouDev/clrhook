//! Hooks that don't fit the app of the end-to-end tests, each for another reason.

use std::cell::Cell;
use std::ops::ControlFlow;

use clrhook::{Flow, Generic as Any, Object, Slot, Str, call, class, delegate, hooks, new, value};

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

value! {
    struct WrongArgument = "System.ValueTuple`2<byte, double>" {
        first = "Item1": u8,
        second = "Item2": f32,
    }
}

value! {
    struct NamedLikeParameter = "T" {
        number = "Number": i32,
    }
}

value! {
    struct Wrapped = "System.ValueTuple`1<T>" {
        content = "Item1": NamedLikeParameter,
    }
}

value! {
    struct Locked<'call> = "MyApp.Locked" {
        key: Option<Object<'call>>,
    }
}

value! {
    struct Sorted<'call> = "System.Collections.Generic.KeyValuePair`2<int, MyApp.Locked>" {
        key: i32,
        value: Locked<'call>,
    }
}

value! {
    struct WrongSize = "System.ValueTuple`2<System.Nullable`1<int>, int>" {
        number = "Item2": i32,
        maybe = "Item1": MaybeInt,
    }
}

value! {
    struct MaybeInt = "System.Nullable`1<int>" {
        has_value = "hasValue": u8,
        value: i32,
    }
}

value! {
    struct NoArguments = "System.Nullable`1" {}
}

value! {
    struct NestedArguments = "System.ValueTuple`2<int, System.Nullable`1>" {}
}

class! {
    struct WrongPlayer = "MyApp.Player" {
        name: Str,
        count = "Count": i32,
        tag = "Tag": Option<Any<i32>>,
        health = "Health": f32,
        level = "Level": &mut i32,
        friend = "Friend": Option<Unbound>,
        last = "Last": WrongHit,
    }
}

class! {
    struct WrongHit = "MyApp.Hit" {
        source = "Source": Option<Hidden>,
    }
}

class! {
    struct Hidden = "MyApp.Playr" {}
}

class! {
    struct Unrelated = "MyApp.Rock" {}
}

class! {
    struct Unbound = "MyApp.Box`1" {}
}

class! {
    struct Interface = "MyApp.IEntity" {}
}

class! {
    struct Generic = "MyApp.Thing`1" {}
}

new! {
    struct NoConstructor = "MyApp.Player" {
        name: i32,
    }
}

new! {
    struct ManyConstructors<'call> = "System.Text.StringBuilder" {
        text: Option<Object<'call>>,
    }
}

new! {
    struct Abstract = "MyApp.Entity" {}
}

new! {
    struct Delegate<'call> = "System.Action" {
        object: Option<Object<'call>>,
        method: usize,
    }
}

new! {
    struct Single = "MyApp.Single" {}
}

new! {
    struct NoTypes = "System.Collections.Generic.List`1" {}
}

new! {
    struct Nowhere = "MyApp.Nowhere" {}
}

new! {
    struct NoSuchField = "MyApp.Position" {
        layer: u8,
        z: i16,
    }
}

new! {
    struct TooFewFields = "MyApp.Position" {
        x: f64,
        layer: u8,
    }
}

new! {
    struct WrongField = "MyApp.Position" {
        layer: u8,
        x: String,
        y: i16,
    }
}

new! {
    struct NewRock = "MyApp.Rock" {}
}

call! {
    struct NoColon = "MyApp.Rock" {}
}

call! {
    struct NoSuchMethod = "MyApp.Player:Jump" {}
}

call! {
    struct WrongCall<'call> = "MyApp.Player:Rename" {
        player: Option<Object<'call>>,
        name: i32,
    }
}

call! {
    struct WrongResult<'call> = "MyApp.Team:Find" -> "MyApp.Load" {
        team: Option<Object<'call>>,
        name: String,
    }
}

call! {
    struct NoCallTypes<'call> = "MyApp.Team:First" {
        team: Option<Object<'call>>,
    }
}

call! {
    struct HiddenCall<'call> = "MyApp.Team:Hide" {
        team: Option<Object<'call>>,
    }
}

delegate! {
    struct WrongDelegate = "System.Func`2<int, int>" => fn(number: f32) -> i32 {
        number as i32
    }
}

delegate! {
    struct NoResult = "System.Func`2<int, int>" => fn(_number: i32) {}
}

delegate! {
    struct NoDelegate = "MyApp.Player" => fn() {}
}

delegate! {
    struct WrongChange = "MyApp.Change" => fn(_number: &Cell<i32>, _place: &Cell<WrongFields>) {}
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
    "MyApp.Methods:Wrap" => fn no_open_type(_wrapped: Wrapped) {}
    "MyApp.Methods:Spans" => fn no_generics(_span: usize, _number: i32) {}
    after "MyApp.Methods:Split" => fn wrong_argument(_pair: WrongArgument, _number: i32) {}
    after "MyApp.Methods:Locked" => fn hidden_class(_locked: &mut Locked) {}
    after "MyApp.Methods:Locks" => fn hidden_class_inside(_locks: &mut Sorted) {}
    after "MyApp.Methods:Pair" => fn wrong_size(_pair: WrongSize, _number: i32) {}
    after "MyApp.Methods:Split" => fn no_arguments(_pair: NoArguments, _number: i32) {}
    after "MyApp.Methods:Split" => fn nested_arguments(_pair: NestedArguments, _number: i32) {}
    "MyApp.Methods:Text" => fn wrong_name(_text: Option<WrongName>) {}
    "MyApp.Methods:Arrays" => fn wrong_elements(
        _numbers: &[u32], _flags: &[u8], _positions: &[WrongFields], _names: Object,
    ) {}
    "MyApp.Methods:Structs" => fn wrong_order(
        _vector: Vector3, _position: WrongFields, _big: WrongOrder, _last: Vector3,
    ) {}
    "MyApp.Position:Move" => fn wrong_fields_again(_position: &Cell<WrongFields>, _distance: i16) {}
    "MyApp.Methods:Unions" => fn wrong_places(_union: WrongPlaces) {}
    "MyApp.Methods:References" => fn wrong_references(
        _number: &mut i32, _result: &f64, _position: &WrongFields, _text: &Option<Str>, _color: &u8,
    ) {}
    "MyApp.Player:Follow" => fn wrong_player(_player: WrongPlayer, _other: Unrelated) {}
    "MyApp.Methods:Team" => fn wrong_players(_players: &[Option<Unrelated>]) {}
    "MyApp.Methods:Meet" => fn no_classes(
        _entity: Interface, _other: Generic, _any: Option<Object>,
    ) {}
    "MyApp.Player:Greet" => fn no_struct(_player: NoStruct, _other: Object) {}
    "MyApp.Methods:Inner" => fn no_result(_number: i32) -> Flow {
        Flow::Skip
    }
    "MyApp.Methods:Divide" => fn other_result(_number: i32) -> ControlFlow<i64> {
        ControlFlow::Break(1)
    }
    "MyApp.Methods:Loop" => fn needless_result(_count: i32) -> ControlFlow<i32> {
        ControlFlow::Break(1)
    }
    "MyApp.Methods:Wait" => fn no_early_task(_number: i32) -> ControlFlow<Option<Object>> {
        ControlFlow::Break(None)
    }
    "MyApp.Methods:Strike" => fn no_object_result(
        _source: Object, _amount: i32,
    ) -> ControlFlow<Option<WrongHit>> {
        ControlFlow::Break(None)
    }
    after "MyApp.Methods:NameOf" => fn unrelated_result(
        _name: Option<Str>, _player: Option<Object>,
    ) -> ControlFlow<Option<Unrelated>> {
        ControlFlow::Break(None)
    }
    "MyApp.Methods:IsRed" => fn no_text(_color: u8) -> ControlFlow<String> {
        ControlFlow::Break(String::new())
    }
    after "MyApp.Methods:Divide" => fn wrong_result(_result: i64, _number: i32) {}
    after "MyApp.Methods:Loop" => fn too_late(_count: &mut i32) {}
    after "MyApp.Methods:NameOf" => fn no_value(_name: &mut i32, _player: Object) {}
    after "MyApp.Methods:Wait" => fn no_task(_task: Object, _number: i32) {}
    "MyApp.Methods:Make" => fn no_constructor(_number: i32) -> ControlFlow<NoConstructor> {
        ControlFlow::Break(NoConstructor { name: 1 })
    }
    "MyApp.Methods:Make" => fn many_constructors(_number: i32) -> ControlFlow<ManyConstructors> {
        ControlFlow::Break(ManyConstructors { text: None })
    }
    "MyApp.Methods:Make" => fn no_objects(_number: i32) -> ControlFlow<Abstract> {
        ControlFlow::Break(Abstract {})
    }
    "MyApp.Methods:Make" => fn no_delegate(_number: i32) -> ControlFlow<Delegate> {
        ControlFlow::Break(Delegate { object: None, method: 0 })
    }
    "MyApp.Methods:Make" => fn hidden_constructor(_number: i32) -> ControlFlow<Single> {
        ControlFlow::Break(Single {})
    }
    "MyApp.Methods:Make" => fn no_types(_number: i32) -> ControlFlow<NoTypes> {
        ControlFlow::Break(NoTypes {})
    }
    "MyApp.Methods:Make" => fn no_class_to_make(_number: i32) -> ControlFlow<Nowhere> {
        ControlFlow::Break(Nowhere {})
    }
    "MyApp.Methods:Place" => fn no_such_field(_number: i32) -> ControlFlow<NoSuchField> {
        ControlFlow::Break(NoSuchField { layer: 1, z: 1 })
    }
    "MyApp.Methods:Place" => fn too_few_fields(_number: i32) -> ControlFlow<TooFewFields> {
        ControlFlow::Break(TooFewFields { x: 1.0, layer: 1 })
    }
    "MyApp.Methods:Place" => fn wrong_field(_number: i32) -> ControlFlow<WrongField> {
        ControlFlow::Break(WrongField { layer: 1, x: String::new(), y: 1 })
    }
    "MyApp.Methods:Load" => fn other_class(_owner: Object, _text: Str, _number: i32) -> ControlFlow<NewRock> {
        ControlFlow::Break(NewRock {})
    }
    "MyApp.Methods:Sizes" => fn other_elements(_number: i32) -> ControlFlow<Vec<u32>> {
        ControlFlow::Break(Vec::new())
    }
    after async "MyApp.Tasks:Pass" => fn wrong_value(_value: i64) {}
    after async "MyApp.Box`1:Keep" => fn open_task(_value: Any<Object>) {}
    after async "MyApp.Methods:Rest" => fn no_task_value(_value: i32) {}
    after async "MyApp.Methods:Fetch" => fn many_tasks(_text: Str) {}
    after async "MyApp.Methods:Fetch(long)" => fn no_such_task(_text: Str) {}
    after async "MyApp.Methods:Relay" => fn wrong_task_value(_number: i64) {}
    after async "MyApp.Box`1:Take" => fn open_task_value(_value: Object) {}
    after async "MyApp.Methods:Visit" => fn wrong_new_value(_value: Object) -> ControlFlow<i32> {
        ControlFlow::Break(1)
    }
    "MyApp.News:Greet" => fn wrong_old(_player: Object, _name: Slot<Object, i32>) {}
    "MyApp.News:Greet" => fn wrong_new(_player: Slot<Object, NewRock>, _name: Str) {}
    "MyApp.News:Greet" => fn no_new(_player: Slot<Object, NoConstructor>, _name: Str) {}
    after "MyApp.News:Greet" => fn late_slot(_greeting: Str, _player: Object, _name: Slot<Str, String>) {}
    "MyApp.News:Names" => fn other_lists(_count: i32) -> ControlFlow<Vec<Vec<i32>>> {
        ControlFlow::Break(Vec::new())
    }
    "MyApp.News:Entities" => fn other_objects(_any: Object) -> ControlFlow<[Option<Str>; 1]> {
        ControlFlow::Break([None])
    }
    "MyApp.Methods:Loop" => fn no_parameter(_count: Any<i32>) {}
    "MyApp.Generics:Narrow" => fn ref_struct(_value: Any<Object>) {}
    "MyApp.Generics:Show" => fn missing_class(_value: Any<Hidden>) {}
    "MyApp.Generics:Same" => fn no_generic(_value: Any<i32>) -> ControlFlow<i32> {
        ControlFlow::Break(1)
    }
    "MyApp.Delegates:Apply" => fn wrong_delegate(_change: Slot<Object, WrongDelegate>, _number: i32) {}
    "MyApp.Delegates:Apply" => fn no_delegate_result(_change: Slot<Object, NoResult>, _number: i32) {}
    "MyApp.Delegates:Either" => fn no_delegate_type(_is_new: bool) -> ControlFlow<NoDelegate> {
        ControlFlow::Break(NoDelegate)
    }
    "MyApp.Methods:References" => fn changed_in(
        _number: &Cell<i32>, _result: &f64, _position: &Cell<WrongFields>, _text: &Option<Str>, _color: &u8,
    ) {}
    "MyApp.Methods:Last" => fn changed_ref_readonly(_other: &Cell<i32>, _numbers: Object) {}
    after "MyApp.Methods:Last" => fn changed_result(_last: &Cell<i32>, _other: &i32, _numbers: Object) {}
    "MyApp.Position:ToString" => fn changed_this(_position: &Cell<WrongFields>) {}
    "MyApp.Big:ToString" => fn changed_readonly_struct(_big: &Cell<WrongOrder>) {}
    "MyApp.Delegates:Changing" => fn changed_in_delegate() -> ControlFlow<WrongChange> {
        ControlFlow::Break(WrongChange)
    }
    "MyApp.Calls:Rest" => fn no_colon_in_call(_number: i32) -> Option<NoColon> {
        None
    }
    "MyApp.Calls:Rest" => fn no_method_to_call(_number: i32) -> Option<NoSuchMethod> {
        None
    }
    "MyApp.Calls:Tick" => fn wrong_call(_team: Object, _number: i32) -> Option<WrongCall> {
        None
    }
    "MyApp.Calls:Leader" => fn wrong_call_result(_team: Object) -> Option<WrongResult> {
        None
    }
    "MyApp.Calls:Tick" => fn no_call_types(_team: Object, _number: i32) -> Option<NoCallTypes> {
        None
    }
    "MyApp.Calls:Tick" => fn hidden_call(_team: Object, _number: i32) -> Option<HiddenCall> {
        None
    }
    "MyApp.Methods:Loop" => fn no_mistake(_count: i32) {}
}
