# AGENTS.md: `clrhook_cli`

The [hard rules](../../AGENTS.md#hard-rules) apply, and both most directly here, because this crate is what reaches out to another process.

## Scope

The crate builds the `clrhook` binary, which asks a .NET runtime to load a hook library.
It never runs inside the program and does not use the `clrhook` library.

| Files in `src` | What they hold |
| --- | --- |
| `main.rs` | The arguments, and what each subcommand does |
| `ipc.rs` | Finding the runtime's socket and talking to it |

`ipc.rs` knows only the one command it needs, and reads an answer as nothing but a status.
Its unit tests play the runtime, and parse a message field by field as the runtime does.
