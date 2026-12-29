# AGENTS.md: `clrhook_cli`

The [hard rules](../../AGENTS.md#hard-rules) apply, and both most directly here, because this crate is what reaches out to another process.

## Scope

The crate builds the `clrhook` binary, which asks a .NET runtime to load a hook library.
It never runs inside the program and does not use the `clrhook` library.
