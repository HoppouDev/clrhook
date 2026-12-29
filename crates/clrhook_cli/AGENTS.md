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

`attach` names a temporary file in the client data, in which the library describes its problems.
These replace the runtime's answer, which only says that something failed.

## End-to-end tests

`tests/attach.rs` builds the C# app in `tests/app` and the example libraries of `clrhook`.
It runs every test on each installed .NET from version 9 on, with a new process for each because a library can't be removed again.
The app runs a scenario for each line of its input, and prints `done` after what it has to say.
Hooks start their lines with `hook: `, so a test can compare the rest with what the app prints without them.
