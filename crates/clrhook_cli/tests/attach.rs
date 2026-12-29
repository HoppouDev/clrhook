//! Attaches hook libraries to the C# app in `tests/app`, on every installed .NET from version 9 on.

#![expect(clippy::unwrap_used, reason = "a test ends when its helpers fail")]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

const CLRHOOK: &str = env!("CARGO_BIN_EXE_clrhook");
/// How long the app may take for a scenario, which only a hanging one exceeds.
const PATIENCE: Duration = Duration::from_secs(60);

/// The versions to test, such as `11.0.1`.
static RUNTIMES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let list = output(Command::new("dotnet").arg("--list-runtimes")).unwrap();
    let versions: Vec<_> = list
        .lines()
        .filter_map(|line| {
            line.strip_prefix("Microsoft.NETCore.App ")?
                .split(' ')
                .next()
        })
        .filter(|version| major(version) >= 9)
        .map(str::to_owned)
        .collect();
    assert!(!versions.is_empty(), "the tests need .NET 9 or later");
    versions
});

/// The folder with the app, built for each version of .NET.
static APP: LazyLock<PathBuf> = LazyLock::new(|| {
    let artifacts = Path::new(env!("CARGO_TARGET_TMPDIR")).join("app");
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/app");
    output(
        Command::new("dotnet")
            .args(["build", "--configuration", "Release", "--artifacts-path"])
            .args([&artifacts, &project])
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
    )
    .unwrap();
    artifacts.join("bin/MyApp")
});

fn major(version: &str) -> u32 {
    version.split('.').next().unwrap().parse().unwrap()
}

/// Runs a command to its end, and returns what it printed or why it failed.
fn output(command: &mut Command) -> Result<String, String> {
    let output = command.output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    if output.status.success() {
        Ok(text(&output.stdout))
    } else {
        Err(text(&output.stdout) + &text(&output.stderr))
    }
}

/// Builds one of the example libraries of the `clrhook` crate.
fn library(name: &str) -> PathBuf {
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args(["build", "--package", "clrhook", "--example", name]);
    if !cfg!(debug_assertions) {
        cargo.arg("--release");
    }
    output(&mut cargo).unwrap();
    let file = format!("examples/lib{name}.so");
    Path::new(CLRHOOK).with_file_name(file)
}

/// The app in a process of its own, which ends with it.
struct App {
    process: Child,
    input: ChildStdin,
    lines: Receiver<String>,
}

impl App {
    fn start(runtime: &str) -> Self {
        let framework = if major(runtime) < 11 {
            "net9.0"
        } else {
            "net11.0"
        };
        let mut process = Command::new("dotnet")
            .args(["exec", "--fx-version", runtime])
            .arg(APP.join(format!("release_{framework}/MyApp.dll")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            output
                .lines()
                .map_while(Result::ok)
                .try_for_each(|line| sender.send(line))
        });
        let app = Self {
            process,
            input,
            lines,
        };
        app.read();
        app
    }

    /// Returns what the app and its hooks print until the app is done.
    fn read(&self) -> Vec<String> {
        let next = || self.lines.recv_timeout(PATIENCE).expect("the app is gone");
        std::iter::repeat_with(next)
            .take_while(|line| line != "done")
            .collect()
    }

    fn run(&mut self, scenario: &str) -> Vec<String> {
        writeln!(self.input, "{scenario}").unwrap();
        self.read()
    }

    fn attach(&self, library: &Path) -> Result<String, String> {
        let pid = self.process.id().to_string();
        output(Command::new(CLRHOOK).args(["attach", &pid]).arg(library))
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }
}

/// Runs `test` on every version of .NET at once, each with an app of its own.
fn on_every_runtime(test: impl Fn(&str, App) + Sync) {
    thread::scope(|scope| {
        for runtime in RUNTIMES.iter() {
            let test = &test;
            thread::Builder::new()
                .name(format!(".NET {runtime}"))
                .spawn_scoped(scope, move || test(runtime, App::start(runtime)))
                .unwrap();
        }
    });
}

#[test]
fn loads_a_library_once() {
    let hooks = library("hooks");
    on_every_runtime(|runtime, mut app| {
        assert_eq!(app.run("version"), [runtime]);
        let message = app.attach(&hooks).unwrap();
        assert!(message.contains("libhooks.so is active"), "{message}");
        assert_eq!(app.run("version"), [runtime]);
        let error = app.attach(&hooks).unwrap_err();
        assert!(error.contains("already loaded"), "{error}");
        assert_eq!(app.run("version"), [runtime]);
    });
}

#[test]
fn refuses_a_file_without_hooks_and_stays_open_for_others() {
    let hooks = library("hooks");
    on_every_runtime(|runtime, mut app| {
        let error = app.attach(Path::new(CLRHOOK)).unwrap_err();
        assert!(error.contains("the runtime refused"), "{error}");
        assert_eq!(app.run("version"), [runtime]);
        app.attach(&hooks).unwrap();
        assert_eq!(app.run("version"), [runtime]);
    });
}
