# AGENTS.md: `clrhook` library

The [hard rules](../../AGENTS.md#hard-rules) apply.

## Scope

A hook library is a `cdylib` that uses this crate, and the .NET runtime loads it into the program.
Everything that runs inside the program belongs here, and nothing here knows how the library got there.

| Files in `src` | What they hold |
| --- | --- |
| `macros.rs` | The macros that a hook library is written with |
| `com.rs` | The COM objects by which the runtime enters the library |
| `install.rs` | What happens in the program when the library is loaded |
| `report.rs` | Where problems are described |

## Loading

The runtime calls `DllGetClassObject`, which `hooks!` adds to the library, creates one object with it and calls `InitializeForAttach` on that.
When this function fails, the runtime unloads the library and the program goes on unchanged, so it has to find everything that can go wrong.
The client data names a file for the problems, and without one they go to the program's stderr.

The object has a function for each of the runtime's many events.
Those that clrhook has no use for all lead to one function that does nothing, and the positions of the others come from the table types of `clr-profiler-sys`, never from a number written by hand.
A panic must not leave a function that the runtime calls, because it would end the program.
