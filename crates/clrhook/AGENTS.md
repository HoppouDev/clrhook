# AGENTS.md: `clrhook` library

The [hard rules](../../AGENTS.md#hard-rules) apply.

## Scope

A hook library is a `cdylib` that uses this crate, and the .NET runtime loads it into the program.
Everything that runs inside the program belongs here, and nothing here knows how the library got there.

| Files in `src` | What they hold |
| --- | --- |
| `macros.rs` | The macros that a hook library is written with |
| `types.rs` | The Rust types for the types of C#, and what they have in common |
| `object.rs` | The Rust types for strings, arrays and other objects |
| `hook.rs` | What `hooks!` makes of a hook, and what surrounds its call |
| `com.rs` | The COM objects by which the runtime enters the library |
| `generic.rs` | Values whose type is a `T` |
| `slot.rs` | Arguments and results that a hook can replace |
| `make.rs` | Making C# values of what a hook returns, and calling methods for it |
| `delegate.rs` | Making delegates that call a function |
| `install.rs` | Checking the hooks and changing the methods |
| `layout.rs` | Looking up declared classes and structs with their fields |
| `metadata.rs` | Finding classes, methods and fields by name |
| `task.rs` | Finding the code behind an `async` method |
| `passed.rs` | Changing the values of tasks that a method only passes on |
| `body.rs` | Adding calls to the code of a method |
| `runtime.rs` | Calls into the runtime |
| `report.rs` | Where problems are described |

## Loading

The runtime calls `DllGetClassObject`, which `hooks!` adds to the library, creates one object with it and calls `InitializeForAttach` on that.
When this function fails, the runtime unloads the library and the program goes on unchanged, so it has to find everything that can go wrong.
The client data names a file for the problems, and without one they go to the program's stderr.

Looking up the fields of a class loads it, which only .NET's own threads may do, and any other thread crashes the program with it.
The thread of an attach is none at first, so `runtime::enter` makes it one before anything else happens.

The object has a function for each of the runtime's many events.
Those that clrhook has no use for all lead to one function that does nothing, and the positions of the others come from the table types of `clr-profiler-sys`, never from a number written by hand.
A panic must not leave a function that the runtime calls, because it would end the program.

## From a hook to its method

`hooks!` makes a constant list of hooks, each with a function that has the C calling convention.
That function turns what the method hands over into the types that the hook asks for, and keeps panics away from the program.

`Installation::new` finds the method of each hook by name, and picks the overload by asking each type of the hook whether it `matches` the C# type.
Each type also gets to `prepare` itself, for which `value!` structs compare their fields with those in the program and `class!` types store the places of theirs.
All mistakes are collected before the attach fails.
Then the installation adds the call to a copy of the method's code: the arguments, the address of the function and a `calli` with its signature.
After the call of a hook that can skip, the method returns unless the hook says `Flow::Run`.
Every hook gets one more argument at the end, the address of its own local variable for what the method needs to make the result, or null if there is none.
An object from there passes a `castclass` before the method returns it, because Rust can't check interfaces and generic classes.
So do all objects in a struct that a hook can change, for which the method reads them back by their places right after the hook.
Only structs on the stack can be changed with objects in them, because the garbage collector has to know of every object that is written elsewhere.
Only .NET code may make objects, so for a new one the method calls the constructor with what the hook has left.
That can include objects, which the garbage collector has to find there, so the variable is a `ValueTuple` of the first input and one of the others.
Its order in memory is up to the runtime, and the attach stores the place of each input for the hook.
A type from `call!` is a constructor with a method behind the name of its class, so all of this applies to it as well.
When a hook returns an `Option` of one, the method calls the other one right behind the hook, drops its result and goes on, and the check for null is in the method because Rust never sees the object.
If that is null, the method calls back into Rust to free what the hook has left for the other inputs.
A new struct also has a place in that variable, where the method fills it field by field, because not every struct has a constructor for that.
For a new string or array, the hook leaves the address of a copy, and the method makes an object of that length and calls back into Rust to fill it.
A delegate can only lead to a .NET method, so the module gets one more class with a static method that calls the function like a hook.
That happens only after all hooks have been checked, so that a failed attach leaves no such class behind.
If the elements of an array have to be made as well, the method does that in a loop, for which it calls into Rust before each one.
Objects that the hook has must not wait in Rust's memory for that, so an array with those has a fixed size and room for each in the variable.
A `Slot` works the same for an argument, but the hook gets the address of a variable with two more addresses, that of the old value and that for the new one.
The hook sets the second to null when it has left a new value, and only then does the method make that and store it.
A value of type `T` is boxed before the call, so the hook gets an object whose class says what it is.
What the hook makes for a `T` gets boxed as its own type, and `unbox.any` checks whether that is a `T`.
An `after` hook is called before every `ret`.
The result waits in a new local variable meanwhile, because nothing on the stack has an address, and the method returns what is in there after the hooks.
The code of an `async` method is in the `MoveNext` of a class that the compiler makes, which an attribute of the method names.
It hands the value to `SetResult` of its `<>t__builder` field, so an `after async` hook is called right before that.
The compiler's own handler ends before that place, so the calls get one that gives an exception to `SetException`, or else it would end the program.
The code of a runtime-async method returns the value itself, so the hook is called before every `ret`.
A method that only passes on a task has no code with the value.
Its module gets three static methods, and each `ret` first calls the one that adds a `ContinueWith` to the task.
The continuation calls the hooks and returns a finished task with the new value, or the old task if it has none.
The default managed calling convention of that `calli` equals the C calling convention for the types in use, and doesn't tell the garbage collector that it may run.
So objects can't move while a hook runs, but the collector has to wait for it.
A struct is handed over by its address, because the rules for passing one in registers are complicated and differ between types.
So is every argument or result that a hook takes as `&mut T`, which makes it write to the method's own copy.
The lifetime `'call` keeps everything that a hook gets from outliving the call.

`Installation::activate` asks the runtime to recompile the methods, together with those that have them inlined.
The runtime then asks for the new code through `GetReJITParameters`, or explains through `ReJITError` why it can't use it.

The runtime's interfaces can't be used while a hook runs, so `class!` types check the class of an object by following the base classes in memory.

All of it uses documented interfaces, except for how strings, arrays and classes look in memory.
Attaching compares the places in a string and that of a base class with what the runtime says, but those in an array are from the source of .NET 9, 10 and 11.
