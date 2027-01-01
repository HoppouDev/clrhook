# clrhook

clrhook calls Rust functions when methods of a running .NET program run, and hands them the arguments directly.
It enters the program through the runtime's own [`AttachProfiler` command](https://github.com/dotnet/diagnostics/blob/main/documentation/design-docs/ipc-protocol.md), so the program needs no changes and no restart.

It works with .NET on Linux x64 and is tested with .NET 9, 10 and 11.
Unity, native AOT and .NET Framework have no such command, so it can't enter them.

> [!CAUTION]
> Hooks run inside the program, so a crash in their unsafe code ends it.
> Anti-cheat software may detect clrhook and the libraries built with it.
> Use it at your own discretion, because it comes with no warranty and its authors are not liable for what you do with it.

## Write a hook library

A hook library is a Rust crate of the type `cdylib`:

```toml
[package]
name = "hooks"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
clrhook = { git = "https://github.com/HoppouDev/clrhook" }
```

In it, `hooks!` names C# methods and the Rust functions that run when they start:

```rust
use clrhook::{Object, hooks};

hooks! {
    "MyApp.Player:TakeDamage" => fn on_damage(_player: Object, amount: i32) {
        println!("hit for {amount}");
    }
}
```

The method calls the function directly and hands over its arguments, so there is no C# code in between and no copy of strings, arrays or objects.
The function takes all of the method's parameters, after the object itself if the method isn't static, and their types pick the overload:

| C# | Rust |
| --- | --- |
| `sbyte`, `short`, `int`, `long`, `nint` | `i8`, `i16`, `i32`, `i64`, `isize` |
| `byte`, `ushort`, `uint`, `ulong`, `nuint` | `u8`, `u16`, `u32`, `u64`, `usize` |
| `float`, `double`, `bool` | `f32`, `f64`, `bool` |
| `char` | `u16` |
| enum | the type of its numbers, which is `i32` unless the enum names another |
| pointer | `usize` |
| `string` | `Str` |
| struct | a type declared with `value!`, or with `class!` to read only some fields |
| array | `&[T]`, such as `&[i32]` |
| class or interface | a type declared with `class!`, or `Object` for any object |
| any object that can be null | `Option`, such as `Option<Str>` |
| `ref` or `out` | `&T` to read it, or `&Cell<T>` to change a number or struct |
| `in`, `ref readonly` or the struct of a `readonly` method | `&T`, because it can lead to memory that nothing may change |
| number, `bool` or struct to change | `&mut T`, such as `&mut i32` |
| type parameter, such as the `T` of `List<T>` | `Generic`, such as `Generic<i32>` |

In an array or behind a reference, a `bool` is a `u8`, and objects are always an `Option`, as in `&[Option<Str>]`.

A `&mut T` is the method's own argument, so the method and all later hooks get what the hook writes there.
An argument that is an object can be replaced through a `Slot`, as shown further down.

`class!` declares a class with the fields that you want to read, and `value!` a struct with all of its fields:

```rust
use clrhook::{Str, class, value};

class! {
    struct Player = "MyApp.Player" {
        health: i32,
        position: Position,
        name = "Name": Option<Str>, // a property, or a field with another name in C#
        target: Option<Player>,
    }
}

value! {
    struct Position = "MyApp.Position" {
        x: f32,
        y: f32,
    }
}
```

A hook with a `player: Player` then reads its fields with `player.health()` and `player.position().x`.
The name of a generic struct ends with the number of its types and then has them, as errors also show it.
So `int?` is ``System.Nullable`1<int>`` and `(int?, string[])` is ``System.ValueTuple`2<System.Nullable`1<int>, string[]>``.
.NET can store the fields of a tuple in another order, and attaching fails with the right one if `value!` has them in a different order.
For a few structs such as `(int?, int)`, it asks for a `#[repr(align(8))]` in front of the declaration, because .NET makes them larger than Rust.
A hook can then change such a struct like any other:

```rust
use clrhook::{Object, hooks, value};

value! {
    struct MaybeInt = "System.Nullable`1<int>" {
        has_value = "hasValue": u8,
        value: i32,
    }
}

hooks! {
    after "MyApp.Player:GetRank" => fn on_rank(rank: &mut MaybeInt, _player: Object) {
        if rank.has_value == 0 {
            *rank = MaybeInt { has_value: 1, value: 10 };
        }
    }
}
```

A struct with objects in it needs a lifetime, because the hook can't keep them, and its objects are always an `Option`:

```rust
use clrhook::{Object, Str, hooks, value};

value! {
    struct Entry<'call> = "System.ValueTuple`2<string, int>" {
        name = "Item1": Option<Str<'call>>,
        score = "Item2": i32,
    }
}

hooks! {
    after "MyApp.Game:GetBest" => fn on_best(best: &mut Entry, _game: Object, player: Option<Str>) {
        best.name = player;
        best.score += 1;
    }
}
```

After such a hook, .NET checks the class of every object in the struct, so the method throws an `InvalidCastException` if one doesn't fit.

Properties work if the compiler makes a field for them, as for `Name { get; set; }`, and so do the fields of base classes.

Where C# has a base class, an interface or `object`, the hook can still take a `Player`, because the class of every object is checked.
An `Option<Player>` is `None` for any other object.

When a hook panics, or gets a null or an object of another class without `Option`, a message goes to the program's stderr and the method runs as usual.
What the hook has changed before a panic stays changed.

A hook can also decide whether the method runs, if that is one that returns nothing:

```rust
use clrhook::{Flow, class, hooks};

class! {
    struct Player = "MyApp.Player" {
        health: i32,
    }
}

hooks! {
    "MyApp.Player:Die" => fn on_die(player: Player) -> Flow {
        if player.health() > 0 { Flow::Skip } else { Flow::Run }
    }
}
```

For a method that returns a number, `bool` or struct, the hook returns a `ControlFlow` from Rust's standard library.
`Break` skips the method and has the result that the caller gets instead:

```rust
use std::ops::ControlFlow;

use clrhook::{Object, hooks};

hooks! {
    "MyApp.Player:GetArmor" => fn on_armor(_player: Object) -> ControlFlow<i32> {
        ControlFlow::Break(100) // `Continue(())` runs the method
    }
}
```

After a `Skip` or `Break`, the later hooks of the method don't run either, and an `out` parameter keeps its old value.

With `after` in front of the method, the function runs when the method returns, and takes the result before the parameters:

```rust
use clrhook::{Object, hooks};

hooks! {
    after "MyApp.Player:GetArmor" => fn on_armor(armor: &mut i32, _player: Object) {
        println!("{armor} armor");
        *armor *= 2;
    }
}
```

It can change a result that is a number, `bool` or struct by taking it as `&mut T`, and later hooks and the caller get what it writes.
It can also return a `ControlFlow` like the hooks above, whose `Break` replaces the result.

A result that is an object can be replaced by `null` or by any object that the hook has, as an `Option`:

```rust
use std::ops::ControlFlow;

use clrhook::{Object, class, hooks};

class! {
    struct Player = "MyApp.Player" {
        target: Option<Player>,
    }
}

hooks! {
    after "MyApp.World:FindPlayer" => fn on_find(
        found: Option<Player>, _world: Object,
    ) -> ControlFlow<Option<Player>> {
        match found.and_then(|player| player.target()) {
            Some(target) => ControlFlow::Break(Some(target)),
            None => ControlFlow::Continue(()),
        }
    }
}
```

.NET checks the class of that object, so the method throws an `InvalidCastException` if it can't return such an object.

A `ControlFlow<String>` makes a new C# string of the text:

```rust
use std::ops::ControlFlow;

use clrhook::{Object, Str, hooks};

hooks! {
    after "MyApp.Player:GetTitle" => fn on_title(title: Str, _player: Object) -> ControlFlow<String> {
        ControlFlow::Break(format!("the great {title}"))
    }
}
```

`ControlFlow<Vec<i32>>` makes a new array in the same way.
Its elements can be numbers, structs, or anything new such as `Vec<String>`.
For objects that the hook has, it's an array of a fixed size instead, such as `ControlFlow<[Option<Player>; 2]>`, because the garbage collector doesn't look for them in a `Vec`.

For any other new object, `new!` declares what a constructor of its class takes, in the same order but with any names:

```rust
use std::ops::ControlFlow;

use clrhook::{Object, hooks, new};

new! {
    struct NewPlayer<'call> = "MyApp.Player" {
        name: String,
        scores: Vec<i32>,
        target: Option<Object<'call>>,
    }
}

hooks! {
    "MyApp.World:Spawn" => fn on_spawn(_world: Object, target: Object) -> ControlFlow<NewPlayer> {
        let name = "Ann".to_owned();
        ControlFlow::Break(NewPlayer { name, scores: vec![1, 2], target: Some(target) })
    }
}
```

It needs the lifetime only if there is an object in it that the hook has.
A constructor can also take a new object, for which the field has another type from `new!`.
The method calls the constructor after the hook, so its caller gets any exception from there.

For a struct with new objects in it, `new!` declares all fields in any order, with the same names as `value!` would have:

```rust
use std::ops::ControlFlow;

use clrhook::{Object, hooks, new};

new! {
    struct NewEntry = "System.ValueTuple`2<string, int>" {
        name = "Item1": String,
        score = "Item2": i32,
    }
}

hooks! {
    "MyApp.Game:GetBest" => fn on_best(_game: Object) -> ControlFlow<NewEntry> {
        ControlFlow::Break(NewEntry { name: "Ann".to_owned(), score: 100 })
    }
}
```

To replace an argument with anything that a `ControlFlow` can have, a hook takes it as a `Slot`, with the usual type first and the new one second:

```rust
use clrhook::{Object, Slot, Str, hooks};

hooks! {
    "MyApp.Player:Rename" => fn on_rename(_player: Object, name: Slot<Str, String>) {
        let new = format!("the great {}", name.get());
        name.set(new);
    }
}
```

The method and all later hooks get the new value, and the argument stays as it is if the hook doesn't call `set`.
An `after` hook can take the result as a `Slot`, which unlike a `Break` lets the later hooks run.

The same method runs for every `T` of a generic one, so a `Generic` checks on each call whether the value is of its type.
An `Option` is `None` if it isn't:

```rust
use clrhook::{Generic, Object, Slot, Str, hooks};

hooks! {
    "System.Collections.Generic.List`1:Add" => fn on_add(
        _list: Object, item: Slot<Option<Generic<Str>>, Generic<String>>,
    ) {
        if let Some(Generic(text)) = item.get() {
            let new = text.to_string().to_uppercase();
            item.set(Generic(new));
        }
    }
}
```

A new value has to be a `T` as well, or else the method throws an `InvalidCastException`.

A type from `delegate!` makes a delegate that calls a Rust function, wherever a new object can go:

```rust
use clrhook::{Object, Slot, delegate, hooks};

delegate! {
    struct Report = "System.Action`1<int>" => fn(progress: i32) {
        println!("{progress} percent");
    }
}

hooks! {
    "MyApp.Download:Start" => fn on_start(_download: Object, report: Slot<Object, Report>) {
        report.set(Report);
    }
}
```

With `call!`, a hook makes the program call another method, whose parameters it declares in the same order but with any names.
The object comes first, unless the method is static:

```rust
use clrhook::{Object, call, hooks};

call! {
    struct FindPlayer<'call> = "MyApp.World:Find" -> "MyApp.Player" {
        world: Option<Object<'call>>,
        name: String,
    }
}

call! {
    struct SetHealth<'call> = "MyApp.Player:set_Health" {
        player: FindPlayer<'call>,
        health: i32,
    }
}

hooks! {
    "MyApp.World:Tick" => fn on_tick(world: Object) -> Option<SetHealth> {
        let player = FindPlayer { world: Some(world), name: "Ann".to_owned() };
        Some(SetHealth { player, health: 100 })
    }
}
```

The call runs after the hook and before the method goes on, and `None` leaves it out.
Nothing happens if its object is null, as when there is no player with that name.
A call with the type of its result behind an arrow can also be an input of another call or of `new!`, or replace an argument or result.
Whatever it throws goes to the caller of the hooked method, as with a constructor.

An `after` hook can't change the arguments, and it doesn't run when the method ends with an exception.

An `async` method returns its task as soon as it has to wait, so its `after` hooks run before the work is done.
With `after async`, a hook runs when the task gets its value, and takes only that.
The method can also be one that isn't `async` and only returns the `Task<T>` or `ValueTask<T>` of another:

```rust
use clrhook::hooks;

hooks! {
    after async "MyApp.Shop:GetPrice(string)" => fn on_price(price: &mut i32) {
        *price /= 2;
    }
}
```

It can change or replace the value like any other result, and an exception from that ends up in the task.
The types behind the name are those of the method's parameters, and only needed if the class has several such methods with that name.
Without them, an `async` method comes before one that passes on a task.

Hooks run on the program's own threads, and the garbage collector waits for them.
Give slow work to a Rust thread through a channel.
The program's other threads go on meanwhile, so nothing should change an array or a `ref` that a hook is reading.

## Attach a hook library

Build the command and give it the process ID of the program and your library:

```bash
cargo build --release
target/release/clrhook attach 1234 libhooks.so
```

Run it as the same user as the program and with the same `TMPDIR`, because the runtime's socket is there.
A program started with [`DOTNET_EnableDiagnostics=0`](https://learn.microsoft.com/dotnet/core/runtime-config/debugging-profiling) has no such socket and can't be entered.
A program takes only one hook library or other profiler, until it is restarted.

If a hook doesn't fit, the command lists every mistake, and the program goes on as if nothing had happened.
You can then attach the corrected library.
If the runtime refuses to change a method after that, the command prints a warning, and all other hooks are active.

## Limits

- The program must have loaded the assembly of a hooked class, which .NET does when it first uses something from it.
- A method that is already running calls its hook from the next time on.
- Structs with a type parameter in them aren't possible, such as `Span<T>`, and neither is a `T` that `allows ref struct`.
- A `Generic<i32>` is an `int` but no enum, and an array or a `char` only arrives as `Generic<Object>`.
- Fields can only be read, and only if they aren't static and their class isn't generic.
- Structs with objects in them can only be changed as an argument or result, and not behind a `ref`.
  The method also needs access to the classes of these objects, so none of them can be private to another class.
- New objects need a constructor that the method has access to, and calls a method.
- `call!` can't use methods of structs or those with type parameters of their own, and finds a method only in the class that declares it.
- All delegates of a `delegate!` type share one function, which can't have a state of its own apart from a `static`.
- `after async` needs a task with a value.
  If the method only passes it on, the type of the value can't contain a `T`, and callers get another task than the one that was passed on.
- On .NET 11, runtime-async code that was optimized before the attach can have a small method inlined that returns a task.
  The runtime doesn't recompile such callers, so their calls miss the hooks of that method.
- `after` without `async` isn't possible for the runtime-async methods of .NET 11 and for methods with tail calls, which F# makes.
  Skipping isn't possible for runtime-async methods either.
- The runtime replaces some of its own methods with special machine code, such as `String.Length`, so their hooks never run.
- `dotnet watch` keeps assemblies open for changes, and the runtime allows no hooks in them.

## Development

[AGENTS.md](AGENTS.md) has the rules and the layout of the code, and [STYLE.md](STYLE.md) its style and the checks that every commit has to pass.
The tests need the .NET 11 SDK, and also run on .NET 9 and 10 where those are installed.

## License

[MIT](LICENSE.md)
