# AGENTS.md: `clrhook` library

The [hard rules](../../AGENTS.md#hard-rules) apply.

## Scope

A hook library is a `cdylib` that uses this crate, and the .NET runtime loads it into the program.
Everything that runs inside the program belongs here, and nothing here knows how the library got there.
