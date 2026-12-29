//! The `clrhook` command, which loads hook libraries into running .NET programs.

#![forbid(unsafe_code)]

mod ipc;

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::Context;
use clap::{Args, Parser, Subcommand};

/// Calls Rust functions when methods of a running .NET program run.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Load a hook library into a running .NET program.
    Attach(AttachArgs),
}

#[derive(Args)]
struct AttachArgs {
    /// The process ID of the program.
    pid: u32,
    /// The hook library, such as `target/release/libhooks.so`.
    library: PathBuf,
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Attach(args) => attach(args.pid, &args.library),
    }
}

fn attach(pid: u32, library: &Path) -> anyhow::Result<()> {
    // The program has its own working directory, so it needs the full path.
    let library = fs::canonicalize(library)
        .with_context(|| format!("can't open the library {}", library.display()))?;
    let socket = ipc::find_socket(&env::temp_dir(), pid)?;
    let mut stream = UnixStream::connect(&socket)
        .with_context(|| format!("can't connect to {}", socket.display()))?;
    stream.set_read_timeout(Some(ipc::TIMEOUT))?;
    ipc::attach(&mut stream, &library, &[])?;
    println!("{} is active in process {pid}", library.display());
    Ok(())
}
