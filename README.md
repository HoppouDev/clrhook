# clrhook

clrhook calls Rust functions when methods of a running .NET program run, and hands them the arguments directly.
It enters the program through the runtime's own [`AttachProfiler` command](https://github.com/dotnet/diagnostics/blob/main/documentation/design-docs/ipc-protocol.md), so the program needs no changes and no restart.

It works with .NET on Linux x64 and is tested with .NET 9, 10 and 11.
Unity, native AOT and .NET Framework have no such command, so it can't enter them.

> [!CAUTION]
> Hooks run inside the program, so a crash in their unsafe code ends it.
> Anti-cheat software may detect clrhook and the libraries built with it.
> Use it at your own discretion, because it comes with no warranty and its authors are not liable for what you do with it.

## Development

[AGENTS.md](AGENTS.md) has the rules and the layout of the code, and [STYLE.md](STYLE.md) its style and the checks that every commit has to pass.

## License

[MIT](LICENSE.md)
