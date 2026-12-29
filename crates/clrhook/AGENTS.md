# AGENTS.md: `clrhook` library

The [hard rules](../../AGENTS.md#hard-rules) apply.

## Scope

A hook library is a `cdylib` that uses this crate, and the .NET runtime loads it into the program.
Everything that runs inside the program belongs here, and nothing here knows how the library got there.

| Files in `src` | What they hold |
| --- | --- |
| `macros.rs` | The macros that a hook library is written with |
| `types.rs` | The Rust types for the types of C# |
| `hook.rs` | What `hooks!` makes of a hook, and what surrounds its call |
| `com.rs` | The COM objects by which the runtime enters the library |
| `install.rs` | Checking the hooks and changing the methods |
| `metadata.rs` | Finding classes and methods by name |
| `body.rs` | Adding calls to the code of a method |
| `runtime.rs` | Calls into the runtime |
| `report.rs` | Where problems are described |

## Loading

The runtime calls `DllGetClassObject`, which `hooks!` adds to the library, creates one object with it and calls `InitializeForAttach` on that.
When this function fails, the runtime unloads the library and the program goes on unchanged, so it has to find everything that can go wrong.
The client data names a file for the problems, and without one they go to the program's stderr.

The object has a function for each of the runtime's many events.
Those that clrhook has no use for all lead to one function that does nothing, and the positions of the others come from the table types of `clr-profiler-sys`, never from a number written by hand.
A panic must not leave a function that the runtime calls, because it would end the program.

## From a hook to its method

`hooks!` makes a constant list of hooks, each with a function that has the C calling convention.
That function turns what the method hands over into the types that the hook asks for, and keeps panics away from the program.

`Installation::new` finds the method of each hook by name, and picks the overload by asking each type of the hook whether it `matches` the C# type.
It collects all mistakes before it gives up.
Then it adds the call to a copy of the method's code: the arguments, the address of the function and a `calli` with its signature.
The default managed calling convention of that `calli` equals the C calling convention for the types in use, and doesn't tell the garbage collector that it may run.
So objects can't move while a hook runs, but the collector has to wait for it.

`Installation::activate` asks the runtime to recompile the methods, together with those that have them inlined.
The runtime then asks for the new code through `GetReJITParameters`, or explains through `ReJITError` why it can't use it.

All of it uses documented interfaces, except for how objects look in memory.
