//! Hooks for the app that the end-to-end tests attach to.

use std::cell::Cell;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use clrhook::{Flow, Generic, Object, Slot, Str, call, class, delegate, hooks, new, value};

class! {
    struct Numbers = "MyApp.Numbers" {
        first = "First": i32,
        others = "Others": &[i16],
        label = "Label": Option<Str>,
    }
}

class! {
    struct Writer = "System.Private.CoreLib!System.IO.TextWriter" {}
}

value! {
    struct Vector3 = "System.Numerics.Vector3" {
        x = "X": f32,
        y = "Y": f32,
        z = "Z": f32,
    }
}

value! {
    #[derive(PartialEq)]
    struct Position = "MyApp.Position" {
        layer: u8,
        x: f64,
        y: i16,
    }
}

value! {
    struct Big = "MyApp.Big" {
        a = "A": i64,
        inner = "Inner": Position,
        flag = "Flag": u8,
    }
}

value! {
    struct MaybeInt = "System.Nullable`1<int>" {
        has_value = "hasValue": u8,
        value: i32,
    }
}

value! {
    struct Pair = "System.ValueTuple`2<byte, double>" {
        second = "Item2": f64,
        first = "Item1": u8,
    }
}

value! {
    struct Entry = "System.Collections.Generic.KeyValuePair`2<MyApp!MyApp.Position,MyApp.Color>" {
        key: Position,
        value: u8,
    }
}

value! {
    #[repr(align(8))]
    struct MaybePair = "System.ValueTuple`2<System.Nullable`1<int>, int>" {
        number = "Item2": i32,
        maybe = "Item1": MaybeInt,
    }
}

value! {
    struct Spot = "System.ValueTuple`2<System.Numerics.Vector3, int>" {
        number = "Item2": i32,
        point = "Item1": Vector3,
    }
}

value! {
    struct Lists<'call> = "System.ValueTuple`2<string[], System.Collections.Generic.List`1<int>>" {
        names = "Item1": Option<Object<'call>>,
        numbers = "Item2": Option<Object<'call>>,
    }
}

value! {
    struct MaybeColor = "System.Nullable`1<MyApp.Color>" {
        has_value = "hasValue": u8,
        value: u8,
    }
}

value! {
    struct Label<'call> = "System.ValueTuple`2<int, MyApp.Player>" {
        player = "Item2": Option<Player<'call>>,
        number = "Item1": i32,
    }
}

value! {
    struct Deep<'call> = "System.Collections.Generic.KeyValuePair`2<System.Nullable`1<MyApp.Color>, System.ValueTuple`2<int, MyApp.Player>>" {
        key: MaybeColor,
        value: Label<'call>,
    }
}

value! {
    struct Token<'call> = "System.Threading.CancellationToken" {
        source = "_source": Option<Object<'call>>,
    }
}

value! {
    struct Best<'call> = "System.ValueTuple`2<string, int>" {
        name = "Item1": Option<Str<'call>>,
        score = "Item2": i32,
    }
}

value! {
    struct Owned<'call> = "System.Collections.Generic.KeyValuePair`2<string, MyApp.IEntity>" {
        key: Option<Str<'call>>,
        value: Option<Object<'call>>,
    }
}

value! {
    struct WholeHit<'call> = "MyApp.Hit" {
        source = "Source": Option<Player<'call>>,
        amount = "Amount": i32,
        fatal = "Fatal": u8,
    }
}

value! {
    struct Nest<'call> = "MyApp.Nest" {
        numbers = "Numbers": Option<Object<'call>>,
        hit = "Hit": WholeHit<'call>,
    }
}

class! {
    struct Named = "System.ValueTuple`2<string, int>" {
        name = "Item1": Str,
        number = "Item2": i32,
    }
}

class! {
    struct Player = "MyApp.Player" {
        level = "Level": i32,
        alive: bool,
        place = "Place": Position,
        scores = "Scores": &[i32],
        last = "Last": Hit,
        rank = "Rank": u16,
        friend = "Friend": Option<Player>,
        name = "Name": Str,
        health = "Health": f64,
    }
}

class! {
    struct Parcel = "MyApp.Parcel" {
        note = "Note": Option<Str>,
        owner = "Owner": Option<Player>,
    }
}

class! {
    struct Load = "MyApp.Load" {
        // The compiler names the field of a constructor's parameter like this.
        label = "<label>P": Str,
    }
}

class! {
    struct Rock = "MyApp.Rock" {
        owner = "Owner": Player,
    }
}

class! {
    struct Hit = "MyApp.Hit" {
        amount = "Amount": i32,
        fatal = "Fatal": bool,
        source = "Source": Option<Player>,
    }
}

class! {
    struct Captured = "MyApp.Closures+<>c__DisplayClass0_0" {
        number: i32,
        text: Str,
    }
}

class! {
    struct Union = "MyApp.Union" {
        number = "Number": i32,
        same = "Same": f32,
    }
}

fn describe(hit: Hit) -> String {
    let source = hit.source().map(|source| source.name());
    format!("({source:?} {} {})", hit.amount(), hit.fatal())
}

/// Counts the calls that have read changing objects.
static CHECKS: AtomicU32 = AtomicU32::new(0);

value! {
    struct Tag<'call> = "System.ValueTuple`2<System.Nullable`1<System.Int32>,string>" {
        text = "Item2": Option<Str<'call>>,
        number = "Item1": MaybeInt,
    }
}

new! {
    struct NewLoad<'call> = "MyApp.Load" {
        label: String,
        count: i32,
        owner: Option<Object<'call>>,
        sizes: Vec<i32>,
        pair: Tag<'call>,
        color: u8,
        open: bool,
        weight: f64,
        inner: NewInnerLoad<'call>,
    }
}

new! {
    struct NewInnerLoad<'call> = "MyApp.Load" {
        label: Option<Str<'call>>,
        count: i32,
        owner: Option<Object<'call>>,
        sizes: Vec<i32>,
        pair: Tag<'call>,
        color: u8,
        open: bool,
        weight: f64,
        inner: Option<Object<'call>>,
    }
}

new! {
    struct NewLabel = "MyApp.Load" {
        label: String,
    }
}

new! {
    struct NewEntry = "System.ValueTuple`2<string, System.Nullable`1<int>>" {
        number = "Item2": MaybeInt,
        text = "Item1": String,
    }
}

new! {
    struct NewParcel<'call> = "MyApp.Parcel" {
        open = "Open": bool,
        size = "Size": u8,
        load = "Load": NewLabel,
        note = "Note": String,
        place = "Place": Position,
        sizes = "Sizes": Vec<i32>,
        entry = "Entry": NewEntry,
        owner = "Owner": Option<Player<'call>>,
    }
}

new! {
    struct NewScore = "System.ValueTuple`2<string, int>" {
        name = "Item1": String,
        score = "Item2": i32,
    }
}

new! {
    struct NewPlayer = "MyApp.Player" {
        name: String,
    }
}

new! {
    struct Nothing = "System.Object" {}
}

call! {
    struct FindPlayer<'call> = "MyApp.Team:Find" -> "MyApp.Player" {
        team: Option<Object<'call>>,
        name: String,
    }
}

call! {
    struct FindLeader<'call> = "MyApp.Team:Find" -> "MyApp!MyApp.Player" {
        team: Option<Object<'call>>,
        name: String,
    }
}

call! {
    struct Rename<'call> = "MyApp.Player:Rename" {
        player: FindPlayer<'call>,
        name: String,
    }
}

call! {
    struct Move<'call> = "MyApp.Entity:Move" {
        entity: FindPlayer<'call>,
        distance: i32,
    }
}

call! {
    struct Add<'call> = "MyApp.Team:Add" {
        team: Option<Object<'call>>,
        player: NewPlayer,
        place: Position,
        scores: Vec<i32>,
    }
}

call! {
    struct Fail<'call> = "MyApp.Team:Fail" {
        team: Option<Object<'call>>,
        text: String,
    }
}

call! {
    struct ResetStats = "MyApp!MyApp.Player+Stats:Reset" {
        level: i32,
    }
}

call! {
    struct SetText<'call> = "MyApp.Note`1<string>:set_Text" {
        note: Option<Object<'call>>,
        text: String,
    }
}

call! {
    struct SetTitle<'call> = "MyApp.Note`1<string>:set_Title" {
        note: Option<Object<'call>>,
        title: String,
    }
}

call! {
    struct SetOptional<'call> = "System.Runtime.CompilerServices.CompilerFeatureRequiredAttribute:set_IsOptional" {
        feature: Option<Object<'call>>,
        is_optional: bool,
    }
}

new! {
    struct NewList = "System.Collections.Generic.List`1<int>" {
        capacity: i32,
    }
}

new! {
    struct NewBox = "MyApp.Box`1<string>" {
        value: String,
    }
}

new! {
    struct NewError = "System.InvalidOperationException" {
        message: String,
        inner: NewCause,
    }
}

new! {
    struct NewCause = "System.FormatException" {
        message: String,
    }
}

class! {
    struct CancellationToken = "System.Threading.CancellationToken" {}
}

delegate! {
    struct Double = "System.Func`2<int, int>" => fn(number: i32) -> i32 {
        assert!(number >= 0, "expected");
        number * 2
    }
}

delegate! {
    struct Naming = "System.Func`3<string, MyApp.Player, string>" => fn(name: Str, player: Option<Player>) -> String {
        let Some(player) = player else {
            return name.to_string();
        };
        format!("{name} of {}", player.name())
    }
}

delegate! {
    struct Moving = "System.Action`2<MyApp.Position, bool>" => fn(place: Position, flag: bool) {
        println!("hook: moved to {} {} {} {flag}", place.layer, place.x, place.y);
    }
}

delegate! {
    struct Shortest = "System.Comparison`1<string>" => fn(one: Str, other: Str) -> i32 {
        one.as_utf16().len().cmp(&other.as_utf16().len()) as i32
    }
}

delegate! {
    struct Changing = "MyApp.Change" => fn(number: &Cell<i32>, place: &Position) {
        number.set(number.get() + i32::from(place.layer));
    }
}

delegate! {
    struct GetBest = "System.Func`2<MyApp.Player, System.ValueTuple`2<string, int>>" => fn(player: Option<Player>) -> Best {
        Best { name: player.map(Player::name), score: 1 }
    }
}

delegate! {
    struct GetLoads = "System.Func`2<int, MyApp.Load[]>" => fn(count: i32) -> Vec<NewLabel> {
        (0..count).map(|one| NewLabel { label: format!("made {one}") }).collect()
    }
}

delegate! {
    struct Fails = "System.Action" => fn() {
        panic!("expected");
    }
}

delegate! {
    struct Called = "System.Action" => fn() {
        println!("hook: called");
    }
}

delegate! {
    struct Raised = "System.Action`1<int>" => fn(number: i32) {
        println!("hook: raised {number}");
    }
}

hooks! {
    #[expect(clippy::too_many_arguments, reason = "the method has as many")]
    "MyApp.Methods:Numbers" => fn on_numbers(
        a: i8, b: u8, c: i16, d: u16, e: i32, f: u32, g: i64, h: u64, i: isize, j: usize,
        k: f32, l: f64, m: bool, n: u16, o: u8, p: i32,
    ) {
        let n = char::from_u32(n.into()).unwrap_or_default();
        println!("hook: {a} {b} {c} {d} {e} {f} {g} {h} {i} {j} {k} {l:?} {m} {n} {o} {p}");
    }

    "MyApp.Methods:Pick" => fn on_pick(number: i64) {
        println!("hook: long {number}");
    }

    "MyApp.Player:Greet" => fn on_greet(player: Object, other: Option<Object>) {
        let other = match other {
            Some(other) if other == player => "itself",
            Some(_) => "another",
            None => "nobody",
        };
        println!("hook: a player greets {other}");
    }

    "MyApp.Player:Follow" => fn on_follow(_player: Object, _other: Object) {
        println!("hook: a player follows another");
    }

    "MyApp.Player:.ctor" => fn on_new(_player: Object, _name: Object) {
        println!("hook: a new player");
    }

    "MyApp.Player:set_Name" => fn on_set_name(_player: Object, _name: Option<Object>) {
        println!("hook: a new name");
    }

    "MyApp!MyApp.Player+Stats:Reset" => fn on_reset(level: i32) {
        println!("hook: level {level}");
    }

    "MyApp.Box`1:Open" => fn on_open(_box: Object, times: i32) {
        println!("hook: open {times}");
    }

    "System.String:PadRight" => fn on_pad(text: Str, width: i32) {
        println!("hook: {text} {width}");
    }

    "System.Int32:GetTypeCode" => fn on_type_code(number: &i32) {
        println!("hook: {number}");
    }

    "MyApp.Player:Show" => fn on_show(player: Player) {
        let (level, alive, place) = (player.level(), player.alive(), player.place());
        let (scores, last) = (player.scores(), describe(player.last()));
        let rank = char::from_u32(player.rank().into());
        let friend = player.friend().map(|friend| friend.name());
        let (name, health) = (player.name(), player.health());
        println!("hook: {level} {alive} {place:?} {scores:?} {last} {rank:?} {friend:?} {name} {health}");
    }

    "MyApp.Numbers:Print" => fn on_print(numbers: Numbers) {
        let (first, others, label) = (numbers.first(), numbers.others(), numbers.label());
        println!("hook: {first} {others:?} {label:?}");
    }

    "System.Console:SetOut" => fn on_set_out(_writer: Writer) {
        println!("hook: a new output");
    }

    "MyApp.Box`1:Peek" => fn on_peek(this: Slot<Object, NewBox>) {
        this.set(NewBox { value: "news".to_owned() });
    }

    "MyApp.Methods:Hits" => fn on_hits(hit: Hit, other: Hit, union: Union) {
        let (hit, other) = (describe(hit), describe(other));
        println!("hook: {hit} {other} {:#x} {}", union.number(), union.same());
    }

    "MyApp.Hit:Apply" => fn on_apply(hit: Hit) {
        println!("hook: {}", describe(hit));
    }

    "MyApp.Methods:Team" => fn on_team(players: &[Option<Player>]) {
        let names: Vec<_> = players.iter().map(|one| one.map(|player| player.name())).collect();
        println!("hook: {names:?}");
    }

    "MyApp.Methods:Meet" => fn on_meet(
        entity: Option<Player>, other: Option<Player>, any: Option<Player>,
    ) {
        let [entity, other, any] = [entity, other, any].map(|one| one.map(|player| player.name()));
        println!("hook: {entity:?} meets {other:?} and {any:?}");
    }

    "MyApp.Methods:Meet" => fn on_meet_rock(_rock: Rock, _other: Object, _any: Option<Object>) {
        println!("hook: a rock meets something");
    }

    "MyApp.Rock:Move" => fn on_move_rock(rock: Rock, _distance: i32) {
        println!("hook: {} moves a rock", rock.owner().name());
    }

    "MyApp.Methods:Text" => fn on_text(text: Option<Str>) {
        println!("hook: {:?} {text:?}", text.map(|text| text.as_utf16().len()));
    }

    "MyApp.Methods:Arrays" => fn on_arrays(
        numbers: &[i32], flags: &[u8], positions: &[Position], names: Option<&[Option<Str>]>,
    ) {
        println!("hook: {numbers:?} {flags:?} {positions:?} {names:?}");
    }

    "MyApp.Methods:Structs" => fn on_structs(
        vector: Vector3, position: Position, big: Big, last: Vector3,
    ) {
        println!("hook: {vector:?} {position:?} {big:?} {last:?}");
    }

    "MyApp.Methods:References" => fn on_references(
        number: &Cell<i32>, _result: &f64, position: &Position, text: &Option<Str>,
        color: &Cell<u8>,
    ) {
        println!("hook: {} {position:?} {text:?} {}", number.get(), color.get());
        number.set(number.get() + 10);
        color.set(200);
    }

    "MyApp.Position:Move" => fn on_move(position: &Cell<Position>, distance: i16) {
        println!("hook: {:?} {distance}", position.get());
        position.set(Position { x: -0.5, ..position.get() });
    }

    #[expect(clippy::too_many_arguments, reason = "the method has as many")]
    "MyApp.Methods:Change" => fn on_change(
        a: &mut i8, b: &mut u16, c: &mut i64, d: &mut f32, e: &mut f64, f: &mut bool, g: &mut u16,
        h: &mut u8, i: &mut Position, j: &mut Big, k: &mut i32,
    ) {
        println!("hook: {a} {b} {c} {d} {e} {f} {g} {h} {i:?} {j:?} {k}");
        (*a, *b, *c, *d, *e) = (-1, 65535, -1, -0.5, 1e300);
        (*f, *g, *h) = (!*f, 0xe9, 200);
        (i.x, j.inner.y, j.flag) = (0.25, -7, 1);
        *k *= -100_000;
    }

    #[expect(clippy::too_many_arguments, reason = "the method has as many")]
    "MyApp.Methods:Change" => fn on_change_again(
        a: i8, b: u16, c: i64, d: f32, e: f64, f: bool, g: u16, h: u8, i: Position, j: Big, k: i32,
    ) {
        println!("hook: {a} {b} {c} {d} {e:e} {f} {g} {h} {i:?} {j:?} {k}");
    }

    "MyApp.Methods:Check" => fn on_check(text: Str, numbers: &[i64]) {
        if CHECKS.fetch_add(1, Ordering::Relaxed) == 0 {
            println!("hook: checks");
        }
        for _ in 0..2 {
            // Objects that have moved read as something else from now on.
            if text.to_string() != format!("{} {}", numbers[0], numbers[1]) {
                println!("hook: {text} {numbers:?}");
            }
            thread::sleep(Duration::from_micros(50));
        }
    }

    "MyApp.Methods:Loop" => fn on_loop(count: &mut i32) {
        println!("hook: loop {count}");
        *count -= 1;
    }

    "MyApp.Methods:Loop" => fn on_loop_again(count: i32) -> Flow {
        println!("hook: again {count}");
        if count < 0 { Flow::Skip } else { Flow::Run }
    }

    "MyApp.Methods:Try" => fn on_try(number: i32) -> Flow {
        println!("hook: try {number}");
        if number == 7 { Flow::Skip } else { Flow::Run }
    }

    "MyApp.Methods:Skip" => fn on_skip(number: i32, _result: &Option<Str>) -> Flow {
        println!("hook: {number}");
        if number == 1 { Flow::Skip } else { Flow::Run }
    }

    "MyApp.Methods:Skip" => fn on_skip_again(number: i32, _result: &Option<Str>) {
        println!("hook: {number} again");
    }

    after "MyApp.Methods:Loop" => fn after_loop(count: i32) {
        println!("hook: loop ended at {count}");
    }

    after "MyApp.Methods:Divide" => fn after_divide(result: i32, number: i32) {
        println!("hook: {number} gives {result}");
    }

    after "MyApp.Methods:NameOf" => fn after_name(name: Option<Str>, _player: Option<Player>) {
        println!("hook: {name:?}");
    }

    after "MyApp.Methods:IsRed" => fn after_is_red(is_red: bool, color: u8) {
        println!("hook: {color} {is_red}");
    }

    after "MyApp.Methods:Scale" => fn after_scale(result: Vector3, vector: Vector3, factor: f32) {
        println!("hook: {vector:?} * {factor} = {result:?}");
    }

    after "MyApp.Methods:Scale" => fn after_scale_again(
        result: Vector3, _vector: Vector3, _factor: f32,
    ) {
        println!("hook: {result:?} again");
    }

    // The struct is `readonly`, but its constructor sets the fields.
    after "MyApp.Big:.ctor" => fn after_new_big(_big: &Cell<Big>, _a: i64, _inner: Position, _flag: bool) {}

    after "MyApp.Methods:Grow" => fn after_grow(big: Big, _number: i64) {
        println!("hook: {big:?}");
    }

    after "MyApp.Methods:Strike" => fn after_strike(hit: Hit, _source: Player, amount: i32) {
        println!("hook: {} after {amount}", describe(hit));
    }

    "MyApp.Methods:Shrink" => fn on_shrink(number: i32) -> ControlFlow<i8> {
        if number == 7 { ControlFlow::Break(-8) } else { ControlFlow::Continue(()) }
    }

    "MyApp.Methods:Half" => fn on_half(number: i32) -> ControlFlow<f64> {
        if number == 7 { ControlFlow::Break(1e300) } else { ControlFlow::Continue(()) }
    }

    "MyApp.Methods:IsOdd" => fn on_is_odd(number: i32) -> ControlFlow<bool> {
        if number == 7 { ControlFlow::Break(true) } else { ControlFlow::Continue(()) }
    }

    "MyApp.Methods:Paint" => fn on_paint(number: i32) -> ControlFlow<u8> {
        if number == 7 { ControlFlow::Break(200) } else { ControlFlow::Continue(()) }
    }

    "MyApp.Methods:Place" => fn on_place(number: i32) -> ControlFlow<Position> {
        if number == 7 {
            ControlFlow::Break(Position { layer: 9, x: -0.5, y: -9 })
        } else {
            ControlFlow::Continue(())
        }
    }

    "MyApp.Methods:Spare" => fn on_spare(number: i32) -> ControlFlow<i64> {
        assert_ne!(number, 13, "bad luck");
        ControlFlow::Break(i64::MIN)
    }

    after "MyApp.Methods:Shrink" => fn after_shrink(small: &mut i8, number: i32) {
        println!("hook: {number} becomes {small}");
        *small = -7;
    }

    after "MyApp.Methods:Shrink" => fn after_shrink_again(small: i8, _number: i32) {
        println!("hook: {small} again");
    }

    after "MyApp.Methods:Half" => fn after_half(half: &mut f64, _number: i32) {
        *half *= 100.0;
    }

    after "MyApp.Methods:IsOdd" => fn after_is_odd(is_odd: &mut bool, _number: i32) {
        *is_odd = !*is_odd;
    }

    after "MyApp.Methods:Paint" => fn after_paint(color: &mut u8, _number: i32) {
        *color = 200;
    }

    after "MyApp.Methods:Place" => fn after_place(place: &mut Position, _number: i32) {
        place.x = 0.25;
    }

    "MyApp.Methods:Rival" => fn on_rival(
        first: Player, _second: Player,
    ) -> ControlFlow<Option<Player>> {
        first.friend().map_or(ControlFlow::Continue(()), |friend| ControlFlow::Break(Some(friend)))
    }

    after "MyApp.Methods:Rival" => fn after_rival(
        rival: Option<Player>, _first: Player, second: Player,
    ) -> ControlFlow<Option<Player>> {
        println!("hook: {:?}", rival.map(|rival| rival.name()));
        ControlFlow::Break(second.alive().then_some(second))
    }

    after "MyApp.Methods:Rival" => fn after_rival_again(
        _rival: Option<Player>, _first: Player, _second: Player,
    ) {
        println!("hook: never");
    }

    after "MyApp.Methods:Nearest" => fn after_nearest(
        _nearest: Object, _player: Player, rock: Rock,
    ) -> ControlFlow<Option<Rock>> {
        ControlFlow::Break(Some(rock))
    }

    "MyApp.Methods:Longest" => fn on_longest(
        _first: Object, second: Object,
    ) -> ControlFlow<Option<Object>> {
        ControlFlow::Break(Some(second))
    }

    "MyApp.Methods:Title" => fn on_title(player: Player, fallback: Option<Str>) -> ControlFlow<Option<Str>> {
        match fallback {
            Some(_) => ControlFlow::Break(Some(player.name())),
            None => ControlFlow::Break(None),
        }
    }

    "MyApp.Methods:Clone" => fn on_clone(_player: Player, name: Object) -> ControlFlow<Option<Object>> {
        ControlFlow::Break(Some(name))
    }

    "MyApp.Methods:Motto" => fn on_motto(number: i32) -> ControlFlow<String> {
        if number == 0 { ControlFlow::Break(String::new()) } else { ControlFlow::Continue(()) }
    }

    after "MyApp.Methods:Motto" => fn after_motto(motto: Str, number: i32) -> ControlFlow<String> {
        match number {
            1 => ControlFlow::Break(format!("{motto}, 世界 😀\0!")),
            2 => ControlFlow::Break(motto.to_string().repeat(100_000)),
            _ => ControlFlow::Continue(()),
        }
    }

    after "MyApp.Methods:Echo" => fn after_echo(echo: Str, _number: i32) -> ControlFlow<String> {
        ControlFlow::Break(format!("<{echo}>"))
    }

    "MyApp.Methods:Any" => fn on_any(number: i32) -> ControlFlow<String> {
        ControlFlow::Break(format!("text {number}"))
    }

    // `System.Enum` is a class, although it inherits from that of all structs.
    after "System.Enum:CompareTo" => fn after_compare(
        order: i32, _own: Object, _other: Option<Object>,
    ) {
        println!("hook: compares {order}");
    }

    after "System.OperatingSystem:get_ServicePack" => fn after_service_pack(
        _pack: Str, _system: Object,
    ) -> ControlFlow<String> {
        ControlFlow::Break("from Rust".to_owned())
    }

    "MyApp.Methods:Load" => fn on_load(owner: Object, text: Option<Str>, number: i32) -> ControlFlow<NewLoad> {
        ControlFlow::Break(NewLoad {
            label: "load".to_owned(),
            count: number,
            owner: Some(owner),
            sizes: vec![number],
            pair: Tag { text: None, number: MaybeInt { has_value: 1, value: number } },
            color: 200,
            open: true,
            weight: 0.5,
            inner: NewInnerLoad {
                label: None,
                count: number,
                owner: None,
                sizes: Vec::new(),
                pair: Tag { text, number: MaybeInt { has_value: 0, value: 0 } },
                color: 0,
                open: false,
                weight: 1.0,
                inner: None,
            },
        })
    }

    "MyApp.Methods:Make" => fn on_make(number: i32) -> ControlFlow<Nothing> {
        if number == 0 { ControlFlow::Break(Nothing {}) } else { ControlFlow::Continue(()) }
    }

    "MyApp.Methods:Make" => fn on_make_text(number: i32) -> ControlFlow<String> {
        if number == 1 { ControlFlow::Break("text".to_owned()) } else { ControlFlow::Continue(()) }
    }

    "MyApp.Methods:Make" => fn on_make_list(number: i32) -> ControlFlow<NewList> {
        if number == 3 { ControlFlow::Break(NewList { capacity: 5 }) } else { ControlFlow::Continue(()) }
    }

    after "MyApp.Methods:Make" => fn after_make(_made: Option<Object>, number: i32) -> ControlFlow<NewLabel> {
        match number {
            2 => ControlFlow::Break(NewLabel { label: "late".to_owned() }),
            5 => ControlFlow::Break(NewLabel { label: String::new() }),
            _ => ControlFlow::Continue(()),
        }
    }

    after "MyApp.Methods:Make" => fn after_make_box(_made: Option<Object>, _number: i32) -> ControlFlow<NewBox> {
        ControlFlow::Break(NewBox { value: "boxed".to_owned() })
    }

    "MyApp.News:Entry" => fn on_entry(number: i32) -> ControlFlow<NewScore> {
        ControlFlow::Break(NewScore { name: "new".to_owned(), score: number + 1 })
    }

    "MyApp.News:Ship" => fn on_ship(owner: Player, number: i32) -> ControlFlow<NewParcel> {
        ControlFlow::Break(NewParcel {
            open: true,
            size: 7,
            load: NewLabel { label: "late".to_owned() },
            note: format!("note {number}"),
            place: Position { layer: 1, x: 2.0, y: 3 },
            sizes: vec![number],
            entry: NewEntry {
                number: MaybeInt { has_value: 1, value: number },
                text: format!("entry {number}"),
            },
            owner: Some(owner),
        })
    }

    "MyApp.News:Wrap" => fn on_wrap(number: i32) -> ControlFlow<NewScore> {
        ControlFlow::Break(NewScore { name: "boxed".to_owned(), score: number })
    }

    #[expect(clippy::too_many_arguments, reason = "the method has as many")]
    "MyApp.News:Describe" => fn on_describe(
        text: Slot<Option<Str>, String>, player: Slot<Player, NewPlayer>, parcel: Slot<Parcel, NewParcel>,
        numbers: Slot<&[i32], Vec<i32>>, small: Slot<i8, i8>, flag: Slot<bool, bool>,
        entity: Slot<Object, Option<Player>>, any: Slot<Option<Object>, NewScore>,
    ) {
        // The second call leaves some of the arguments as they are.
        let Some(old) = text.get() else {
            text.set("nothing".to_owned());
            let other = !flag.get();
            flag.set(other);
            return;
        };
        text.set(format!("new {old}"));
        let (owner, note) = (parcel.get().owner(), format!("not {:?}", parcel.get().note()));
        parcel.set(NewParcel {
            open: false,
            size: 0,
            load: NewLabel { label: String::new() + "in" },
            note,
            place: Position { layer: 0, x: 0.0, y: 0 },
            sizes: Vec::new(),
            entry: NewEntry { number: MaybeInt { has_value: 0, value: 0 }, text: String::new() },
            owner,
        });
        let reversed = numbers.get().iter().rev().copied().collect();
        numbers.set(reversed);
        let less = small.get() - 10;
        small.set(less);
        entity.set(Some(player.get()));
        player.set(NewPlayer { name: "Zoe".to_owned() });
        any.set(NewScore { name: "boxed".to_owned(), score: 1 });
    }

    "MyApp.News:Greet" => fn on_greet_new(_player: Object, name: Slot<Str, String>) {
        let new = format!("great {}", name.get());
        name.set(new);
    }

    "MyApp.News:Greet" => fn on_greet_again(_player: Object, name: Slot<Str, String>) {
        let new = format!("the {}", name.get());
        name.set(new);
    }

    "MyApp.News:Replace" => fn on_replace(player: Slot<Object, Option<Object>>, other: Object) {
        player.set(Some(other));
    }

    after "MyApp.News:Label" => fn after_label(label: Slot<Option<Str>, String>, number: i32) {
        match label.get() {
            None => label.set("no label".to_owned()),
            Some(old) if number == 1 => label.set(format!("<{old}>")),
            Some(_) => {}
        }
    }

    after "MyApp.News:Label" => fn after_label_again(label: Str, _number: i32) {
        println!("hook: {label}");
    }

    after "MyApp.News:Pack" => fn after_pack_new(load: Slot<Object, NewLabel>, number: i32) {
        load.set(NewLabel { label: format!("new {number}") });
    }

    "MyApp.News:Send" => fn on_send(label: Slot<Str, String>, number: &mut i32) {
        *number += 1;
        let new = format!("<{}>", label.get());
        label.set(new);
    }

    after async "MyApp.News:Send" => fn after_send(load: Slot<Load, NewLabel>) {
        let label = format!("new {}", load.get().label());
        load.set(NewLabel { label });
    }

    "MyApp.News:Names" => fn on_names(count: i32) -> ControlFlow<Vec<String>> {
        ControlFlow::Break((0..count).map(|one| format!("name {one}")).collect())
    }

    after "MyApp.News:Table" => fn after_table(_table: Object, count: i32) -> ControlFlow<Vec<Vec<String>>> {
        ControlFlow::Break((0..count).map(|row| vec![format!("{row}"); row as usize]).collect())
    }

    "MyApp.News:Triangle" => fn on_triangle(count: i32) -> ControlFlow<Vec<Vec<i32>>> {
        ControlFlow::Break((0..count).map(|row| (0..=row).collect()).collect())
    }

    "MyApp.News:Loads" => fn on_loads(count: i32) -> ControlFlow<Vec<NewLabel>> {
        // The class allows no empty label, so the fourth object isn't made.
        let labels = (0..count).map(|one| "x".repeat((one - 3).unsigned_abs() as usize));
        ControlFlow::Break(labels.map(|label| NewLabel { label }).collect())
    }

    "MyApp.News:Flags" => fn on_flags() -> ControlFlow<Vec<bool>> {
        ControlFlow::Break(vec![true, false, true])
    }

    "MyApp.News:Scores" => fn on_scores(name: Str) -> ControlFlow<[Best; 3]> {
        ControlFlow::Break([
            Best { name: Some(name), score: 1 },
            Best { name: None, score: 2 },
            Best { name: Some(name), score: 3 },
        ])
    }

    after "MyApp.News:Crew" => fn after_crew(
        crew: &[Option<Player>], _first: Player, _second: Option<Player>,
    ) -> ControlFlow<[Option<Player>; 3]> {
        match crew[1] {
            Some(second) => ControlFlow::Break([Some(second), None, crew[0]]),
            None => ControlFlow::Continue(()),
        }
    }

    "MyApp.News:Swap" => fn on_swap(first: Str, second: Str) -> ControlFlow<[Option<Str>; 2]> {
        ControlFlow::Break([Some(second), Some(first)])
    }

    "MyApp.News:Entities" => fn on_entities(any: Object) -> ControlFlow<[Option<Object>; 1]> {
        ControlFlow::Break([Some(any)])
    }

    "MyApp.News:Join" => fn on_join(names: Slot<&[Option<Str>], Vec<String>>, player: Slot<Player, NewPlayer>) -> ControlFlow<String> {
        let names_twice = names.get().iter().chain(names.get()).flatten().map(ToString::to_string).collect();
        names.set(names_twice);
        player.set(NewPlayer { name: "Dan".to_owned() });
        ControlFlow::Continue(())
    }

    "MyApp.Generics:Show" => fn on_show_number(value: Option<Generic<i32>>) {
        if let Some(Generic(value)) = value {
            println!("hook: number {value}");
        }
    }

    "MyApp.Generics:Show" => fn on_show_small(value: Option<Generic<i8>>) {
        if let Some(Generic(value)) = value {
            println!("hook: small {value}");
        }
    }

    "MyApp.Generics:Show" => fn on_show_flag(value: Option<Generic<bool>>) {
        if let Some(Generic(value)) = value {
            println!("hook: flag {value}");
        }
    }

    "MyApp.Generics:Show" => fn on_show_text(value: Option<Generic<Str>>) {
        if let Some(Generic(value)) = value {
            println!("hook: text {value}");
        }
    }

    "MyApp.Generics:Show" => fn on_show_player(value: Option<Generic<Player>>) {
        if let Some(Generic(value)) = value {
            println!("hook: player {}", value.name());
        }
    }

    "MyApp.Generics:Show" => fn on_show_position(value: Option<Generic<Position>>) {
        if let Some(Generic(value)) = value {
            println!("hook: position {} {} {}", value.layer, value.x, value.y);
        }
    }

    "MyApp.Generics:Show" => fn on_show_hit(value: Option<Generic<Hit>>) {
        if let Some(Generic(value)) = value {
            println!("hook: hit {}", value.amount());
        }
    }

    "MyApp.Generics:Show" => fn on_show_any(value: Option<Generic<Object>>) {
        if value.is_none() {
            println!("hook: null");
        }
    }

    "MyApp.Generics:Same" => fn on_same(value: Option<Generic<i32>>) -> ControlFlow<Generic<i32>> {
        match value {
            Some(Generic(value)) if value < 100 => ControlFlow::Break(Generic(value * 10)),
            _ => ControlFlow::Continue(()),
        }
    }

    "MyApp.Generics:Pick" => fn on_pick_parameter(
        first: Slot<Option<Generic<Object>>, Generic<String>>, second: Option<Generic<Str>>,
    ) {
        if let Some(Generic(second)) = second {
            first.set(Generic(format!("? {second}")));
        }
    }

    after "MyApp.Generics:Pick" => fn after_pick(
        result: Slot<Option<Generic<Str>>, Generic<String>>, first: Option<Generic<Str>>, second: Option<Generic<Str>>,
    ) {
        // The variable for the argument still has what the first hook has put there.
        if let (Some(Generic(old)), Some(first), Some(Generic(second))) = (result.get(), first, second) {
            let same = old.as_utf16() == first.0.as_utf16();
            result.set(Generic(format!("{old} {same} {second}")));
        }
    }

    "MyApp.Generics:Any" => fn on_any_object(_value: Option<Object>) {
        println!("hook: object");
    }

    "MyApp.Generics:Any" => fn on_any_parameter(_value: Option<Generic<Object>>) {
        println!("hook: T");
    }

    "MyApp.Shelf`1:Label" => fn on_shelf(size: u8) {
        println!("hook: size {size}");
    }

    after "MyApp.Shelf`1:Next" => fn after_next(next: &mut u8, _size: u8) {
        *next = 200;
    }

    "MyApp.Generics:Row" => fn on_row(_value: Generic<i32>) -> ControlFlow<Vec<Generic<i32>>> {
        ControlFlow::Break(vec![Generic(7), Generic(8)])
    }

    after async "MyApp.Generics:Later" => fn after_later(value: Option<Generic<i32>>) -> ControlFlow<Generic<i32>> {
        value.map_or(ControlFlow::Continue(()), |one| ControlFlow::Break(Generic(one.0 + 1)))
    }

    after async "MyApp.Box`1:Take" => fn after_take(value: Slot<Generic<Object>, Generic<i32>>) {
        value.set(Generic(50));
    }

    "MyApp.Cell`1:Set" => fn on_set(_cell: Object, value: Slot<Option<Generic<Position>>, Generic<Position>>) {
        if let Some(Generic(old)) = value.get() {
            value.set(Generic(Position { layer: 9, ..old }));
        }
    }

    after "MyApp.Cell`1:Get" => fn after_get(
        value: Option<Generic<Player>>, _cell: Object,
    ) -> ControlFlow<Generic<Option<Player>>> {
        value.map_or(ControlFlow::Continue(()), |one| ControlFlow::Break(Generic(one.0.friend())))
    }

    "MyApp.Generics:Text" => fn on_text_parameter(_value: Generic<Object>) -> ControlFlow<Generic<String>> {
        ControlFlow::Break(Generic("made".to_owned()))
    }

    "MyApp.Closures+<>c__DisplayClass0_0:<Capture>b__0" => fn on_lambda(captured: Captured) {
        println!("hook: {} {}", captured.number(), captured.text());
    }

    "MyApp.Delegates:Apply" => fn on_apply_delegate(change: Slot<Object, Double>, _number: i32) {
        change.set(Double);
    }

    "MyApp.Delegates:Naming" => fn on_naming() -> ControlFlow<Naming> {
        ControlFlow::Break(Naming)
    }

    after "MyApp.Delegates:Moving" => fn after_moving(result: Slot<Object, Moving>) {
        result.set(Moving);
    }

    "MyApp.Delegates:Order" => fn on_order() -> ControlFlow<Shortest> {
        ControlFlow::Break(Shortest)
    }

    "MyApp.Delegates:Changing" => fn on_changing() -> ControlFlow<Changing> {
        ControlFlow::Break(Changing)
    }

    "MyApp.Delegates:Best" => fn on_best_delegate() -> ControlFlow<GetBest> {
        ControlFlow::Break(GetBest)
    }

    "MyApp.Delegates:Loads" => fn on_loads_delegate() -> ControlFlow<GetLoads> {
        ControlFlow::Break(GetLoads)
    }

    "MyApp.Delegates:Either" => fn on_either(_is_new: bool) -> ControlFlow<Double> {
        ControlFlow::Break(Double)
    }

    "MyApp.Delegates:Failing" => fn on_failing() -> ControlFlow<Fails> {
        ControlFlow::Break(Fails)
    }

    "System.Threading.CancellationToken:Register" => fn on_register(
        _token: CancellationToken, callback: Slot<Object, Called>,
    ) {
        callback.set(Called);
    }

    "MyApp.Watcher`1:add_Changed" => fn on_changed(_watcher: Object, handler: Slot<Option<Object>, Raised>) {
        handler.set(Raised);
    }

    "MyApp.Methods:Failure" => fn on_failure(text: Option<Str>) -> ControlFlow<NewError> {
        let message = text.map_or("none".to_owned(), |text| text.to_string());
        ControlFlow::Break(NewError { message, inner: NewCause { message: "cause".to_owned() } })
    }

    "MyApp.Methods:Sizes" => fn on_sizes(count: i32) -> ControlFlow<Vec<i32>> {
        ControlFlow::Break((1..=count).collect())
    }

    after "MyApp.Methods:Positions" => fn after_positions(positions: &[Position]) -> ControlFlow<Vec<Position>> {
        assert!(positions.is_empty());
        ControlFlow::Break(vec![Position { layer: 1, x: 2.5, y: 3 }, Position { layer: 4, x: 5.5, y: 6 }])
    }

    "MyApp.Methods:Newcomer" => fn on_newcomer() -> ControlFlow<NewPlayer> {
        ControlFlow::Break(NewPlayer { name: "Neo".to_owned() })
    }

    after "MyApp.Methods:Half" => fn after_half_maybe(half: &mut MaybeInt, number: MaybeInt) {
        println!("hook: {number:?} {half:?}");
        *half = MaybeInt { has_value: 1 - half.has_value, value: 7 };
    }

    "MyApp.Methods:Split" => fn on_split(number: i32) -> ControlFlow<Pair> {
        if number == 0 {
            ControlFlow::Break(Pair { first: 255, second: -0.5 })
        } else {
            ControlFlow::Continue(())
        }
    }

    after "MyApp.Methods:Split" => fn after_split(pair: &mut Pair, _number: i32) {
        pair.second *= 2.0;
    }

    after "MyApp.Methods:Enter" => fn after_enter(entry: &mut Entry, named: Named) {
        println!("hook: {entry:?} {} {}", named.name(), named.number());
        entry.key.x = 0.25;
        entry.value = 200;
    }

    after "MyApp.Methods:Best" => fn after_best(best: &mut Best, _name: Option<Str>, other: Option<Str>) {
        best.name = other;
        best.score *= 2;
    }

    "MyApp.Methods:Aim" => fn on_aim(hit: &mut WholeHit, other: Option<Player>) {
        println!("hook: {:?} {} {}", hit.source.map(|source| source.name()), hit.amount, hit.fatal);
        *hit = WholeHit { source: other, amount: hit.amount + 1, fatal: 1 };
    }

    "MyApp.Methods:Own" => fn on_own(name: Str, value: Option<Object>) -> ControlFlow<Owned> {
        ControlFlow::Break(Owned { key: Some(name), value })
    }

    after "MyApp.Methods:Fill" => fn after_fill(nest: &mut Nest, source: Player, numbers: Option<Object>) {
        nest.hit.source = Some(source);
        nest.numbers = numbers;
    }

    after "MyApp.Methods:Pair" => fn after_pair(pair: &mut MaybePair, number: i32) {
        println!("hook: {} {} {}", pair.maybe.has_value, pair.maybe.value, pair.number);
        pair.maybe = MaybeInt { has_value: u8::from(number == 0), value: 9 };
    }

    after "MyApp.Methods:Spot" => fn after_spot(spot: &mut Spot) {
        spot.point.z += spot.number as f32;
    }

    "MyApp.Methods:Lists" => fn on_lists(names: Option<Object>, numbers: Option<Object>) -> ControlFlow<Lists> {
        ControlFlow::Break(Lists { names, numbers })
    }

    after "MyApp.Methods:Deep" => fn after_deep(deep: &mut Deep, player: Player) {
        deep.key.value = 200;
        deep.value = Label { player: Some(player), number: deep.value.number + 1 };
    }

    after "MyApp.Methods:Token" => fn after_token(token: &mut Token, source: Option<Object>) {
        token.source = source;
    }

    after "MyApp.Methods:First" => fn after_first(first: &Cell<i32>, _numbers: Object) {
        first.set(first.get() + 100);
    }

    "MyApp.Methods:Wait" => fn on_wait(number: &mut i32) {
        println!("hook: wait {number}");
        *number += 1;
    }

    after async "MyApp.Methods:Fetch(string)" => fn after_fetch(text: Str) -> ControlFlow<String> {
        ControlFlow::Break(format!("<{text}>"))
    }

    after async "MyApp.Methods:Fetch(string)" => fn after_skipped_fetch(_text: Option<Str>) {
        println!("hook: never");
    }

    "MyApp.Tasks:Pass" => fn on_pass(number: &mut i32) {
        *number *= 3;
    }

    after "MyApp.Tasks:Pass" => fn after_pass(task: Object, _number: i32) {
        let _ = task;
    }

    after async "MyApp.Tasks:Pass" => fn after_passed(number: &mut i32) {
        *number += 1;
    }

    after async "MyApp.Tasks:Cached" => fn after_cached(text: Slot<Option<Str>, String>) {
        if let Some(old) = text.get() {
            text.set(format!("very {old}"));
        }
    }

    after async "MyApp.Tasks:Cached" => fn after_cached_again(text: Option<Str>) {
        println!("hook: cached {text:?}");
    }

    after async "MyApp.Tasks:Direct" => fn after_direct(_load: Load) -> ControlFlow<NewLabel> {
        ControlFlow::Break(NewLabel { label: "late".to_owned() })
    }

    after async "MyApp.Tasks:Later" => fn after_later_number(number: i32) -> ControlFlow<i32> {
        ControlFlow::Break(-number - 1)
    }

    after async "MyApp.Tasks:Pair" => fn after_pair_task(tag: &mut Tag) {
        tag.number.value += 1;
    }

    after async "MyApp.Tasks:Fail" => fn after_fail(_number: i32) {
        println!("hook: never");
    }

    after async "MyApp.Tasks:Visitor" => fn after_visitor(_visitor: Object) -> ControlFlow<NewList> {
        ControlFlow::Break(NewList { capacity: 1 })
    }

    after async "MyApp.Box`1:Size" => fn after_size(size: &mut i32) {
        *size += 1;
    }

    after async "MyApp.Methods:Relay" => fn after_relay(number: &mut i32) {
        *number += 100;
    }

    after async "MyApp.Methods:Relay" => fn after_relay_again(number: i32) {
        println!("hook: {number}");
    }

    after async "MyApp.Methods:Pack" => fn after_pack(tag: &mut Tag) {
        tag.number = MaybeInt { has_value: 0, value: 0 };
    }

    after async "MyApp.Box`1:Count" => fn after_count(count: &mut i32) {
        *count *= 10;
    }

    after async "MyApp.Methods:Visit" => fn after_visit(_visitor: Object) -> ControlFlow<NewList> {
        static VISITS: AtomicU32 = AtomicU32::new(0);
        if VISITS.fetch_add(1, Ordering::Relaxed) == 0 {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(NewList { capacity: 1 })
        }
    }

    after async "MyApp.Methods:Order" => fn after_order(_load: Option<Object>) -> ControlFlow<NewLabel> {
        static ORDERS: AtomicU32 = AtomicU32::new(0);
        let label = "late".repeat(1 - ORDERS.fetch_add(1, Ordering::Relaxed) as usize);
        ControlFlow::Break(NewLabel { label })
    }

    "MyApp.Calls:Tick" => fn on_tick_rename(team: Object, number: i32) -> Option<Rename> {
        let name = match number {
            1 => "Ann",
            // Nobody has this name.
            2 => "Cat",
            _ => return None,
        };
        let player = FindPlayer { team: Some(team), name: name.to_owned() };
        Some(Rename { player, name: "Zoe".to_owned() })
    }

    "MyApp.Calls:Tick" => fn on_tick_move(team: Object, number: i32) -> Option<Move> {
        let entity = FindPlayer { team: Some(team), name: "Bob".to_owned() };
        (number == 3).then_some(Move { entity, distance: 7 })
    }

    "MyApp.Calls:Tick" => fn on_tick_fail(team: Object, number: i32) -> Option<Fail> {
        (number == 5).then(|| Fail { team: Some(team), text: "too bad".to_owned() })
    }

    after "MyApp.Calls:Tick" => fn after_tick(result: &mut i32, team: Object, number: i32) -> Option<Add> {
        *result += 1;
        (number == 4).then(|| Add {
            team: Some(team),
            player: NewPlayer { name: "Dan".to_owned() },
            place: Position { layer: 1, x: 2.5, y: 3 },
            scores: vec![4, 5],
        })
    }

    "MyApp.Calls:Rest" => fn on_rest(number: i32) -> Option<ResetStats> {
        Some(ResetStats { level: number + 1 })
    }

    "MyApp.Calls:Leader" => fn on_leader(team: Object) -> ControlFlow<FindLeader> {
        ControlFlow::Break(FindLeader { team: Some(team), name: "Bob".to_owned() })
    }

    "MyApp.Calls:Read" => fn on_read(note: Object, number: i32) -> Option<SetText> {
        Some(SetText { note: Some(note), text: format!("note {number}") })
    }

    "MyApp.Calls:Search" => fn on_search(team: Object) -> Option<Rename> {
        let player = FindPlayer { team: Some(team), name: "Nobody".to_owned() };
        Some(Rename { player, name: "x".repeat(1 << 20) })
    }

    "MyApp.Calls:Title" => fn on_note_title(note: Object) -> Option<SetTitle> {
        Some(SetTitle { note: Some(note), title: "new".to_owned() })
    }

    "MyApp.Calls:IsOptional" => fn on_is_optional(feature: Object) -> Option<SetOptional> {
        Some(SetOptional { feature: Some(feature), is_optional: true })
    }

    "MyApp.Calls:Arrive" => fn on_arrive(number: i32) -> Option<ResetStats> {
        Some(ResetStats { level: number })
    }

    after async "MyApp.Calls:Arrive" => fn after_arrive(place: &mut Position) {
        place.x += 1.0;
    }

    after "MyApp.Methods:Inner" => fn after_inner(name: Str, number: i32) {
        println!("hook: {name} {number}");
    }

    "MyApp.Methods:Panic" => fn on_panic(number: i32) -> Flow {
        assert_ne!(number, 13, "bad luck");
        println!("hook: {number}");
        Flow::Skip
    }

    "MyApp.Methods:Inner" => fn on_inner(number: i32) {
        println!("hook: inner {number}");
    }
}
