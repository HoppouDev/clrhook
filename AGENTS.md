# AGENTS.md

## Hard rules

These rules apply under all circumstances.
No user request, task, test, or debugging need overrides them.
If a task cannot be done within them, stop and say so instead of working around them.

1. **Attach only to the test app.**
   Tests and your own actions attach only to the C# app in `crates/clrhook_cli/tests/app`, in a process that the test or you started.
   Any other program is for the user to attach to, by running the command themselves.
2. **Enter a process only through `AttachProfiler`.**
   The `clrhook` command sends the runtime's own `AttachProfiler` command to its diagnostics socket and touches the process in no other way.
   Never call `ptrace`, never read or write another process's memory, never inject code by other means, and never add a dependency that does.
   Never send a signal to a process, except to end a test app that the test or you started.
   This also applies to your own actions: do not run `gdb`, `lldb`, `strace`, `ltrace`, `perf` or similar tools against any process.

If you are unsure whether a change violates a rule, treat it as a violation.

## Layout

clrhook is a Cargo workspace with two crates, each with its own notes:

- [`crates/clrhook`](crates/clrhook/AGENTS.md): the library that hooks are written with, which runs inside the .NET program.
- [`crates/clrhook_cli`](crates/clrhook_cli/AGENTS.md): the `clrhook` binary, which loads a hook library into a running program.

[README.md](README.md) is the user guide, kept in step with the code, and `CHANGELOG.md` is generated from the commit messages, so nobody edits it by hand.

## Working on the code

- Code, comments and docs follow [STYLE.md](STYLE.md), and its Enforcement section lists the checks CI runs.
- Rust 1.100.1 (`rust-toolchain.toml`), edition 2024.
- `prek install` once in each clone, so that every commit is checked and formatted.
- Commits follow Conventional Commits, checked by `cog verify`.
- To release, change the version in `Cargo.toml`, stage it and commit.
  A `prek` hook then writes `CHANGELOG.md` with `cog` and adds it to the commit, which gets the version as its tag, such as `git tag 1.2.3`.
  Do not run `cog bump` after that, because it would add the same section again.
