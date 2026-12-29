# clrhook

clrhook calls Rust functions when methods of a running .NET program run, and hands them the arguments directly.
It enters the program through the runtime's own [`AttachProfiler` command](https://github.com/dotnet/diagnostics/blob/main/documentation/design-docs/ipc-protocol.md), so the program needs no changes and no restart.

It works with .NET on Linux x64 and is tested with .NET 9, 10 and 11.
Unity, native AOT and .NET Framework have no such command, so it can't enter them.

> [!CAUTION]
> Hooks run inside the program, so a crash in their unsafe code ends it.
> Anti-cheat software may detect clrhook and the libraries built with it.
> Use it at your own discretion, because it comes with no warranty and its authors are not liable for what you do with it.

## Attach a hook library

Build the command and give it the process ID of the program and your library:

```bash
cargo build --release
target/release/clrhook attach 1234 libhooks.so
```

Run it as the same user as the program and with the same `TMPDIR`, because the runtime's socket is there.
A program started with [`DOTNET_EnableDiagnostics=0`](https://learn.microsoft.com/dotnet/core/runtime-config/debugging-profiling) has no such socket and can't be entered.
A program takes only one hook library or other profiler, until it is restarted.

## Development

[AGENTS.md](AGENTS.md) has the rules and the layout of the code, and [STYLE.md](STYLE.md) its style and the checks that every commit has to pass.
The tests need the .NET 11 SDK, and also run on .NET 9 and 10 where those are installed.

## License

[MIT](LICENSE.md)
