//! Attaches hook libraries to the C# app in `tests/app`, on every installed .NET from version 9 on.

#![expect(clippy::unwrap_used, reason = "a test ends when its helpers fail")]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use std::{fs, thread};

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
        let (output, writer) = io::pipe().unwrap();
        let mut process = Command::new("dotnet")
            .args(["exec", "--fx-version", runtime])
            .arg(APP.join(format!("release_{framework}/MyApp.dll")))
            .stdin(Stdio::piped())
            .stdout(writer.try_clone().unwrap())
            .stderr(writer)
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let output = BufReader::new(output);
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

/// Compares what a scenario prints with hooks that change nothing to `expected`, on every version of .NET.
///
/// Without the lines of the hooks, it has to be the same as before the attach.
fn check(scenario: &str, expected: &[&str]) {
    let is_own = |line: &&str| !line.starts_with("hook: ") && !line.starts_with("clrhook: ");
    let before: Vec<_> = expected.iter().copied().filter(is_own).collect();
    check_change(scenario, &before, expected);
}

/// Compares what a scenario prints before the attach and with the hooks, on every version of .NET.
fn check_change(scenario: &str, before: &[&str], after: &[&str]) {
    let hooks = library("hooks");
    on_every_runtime(|_, mut app| {
        assert_eq!(app.run(scenario), before);
        app.attach(&hooks).unwrap();
        assert_eq!(app.run(scenario), after);
    });
}

#[test]
fn hands_over_numbers() {
    check(
        "numbers",
        &[
            "hook: -1 255 -2 65535 -3 4000000000 -4 18446744073709551615 -5 6 1.5 -2.5 true x 200 5",
            "-1 255 -2 65535 -3 4000000000 -4 18446744073709551615 -5 6 1.5 -2.5 True x Green Friday",
            "hook: -128 0 -32768 0 -2147483648 0 -9223372036854775808 0 -9223372036854775808 0 -0.25 1e300 false é 0 0",
            "-128 0 -32768 0 -2147483648 0 -9223372036854775808 0 -9223372036854775808 0 -0.25 1E+300 False é Red Sunday",
        ],
    );
}

#[test]
fn picks_the_overload_by_its_types() {
    check(
        "overloads",
        &["int 1", "hook: long 2", "long 2", "char 3", "string 4"],
    );
}

#[test]
fn hands_over_objects_unless_they_are_null() {
    check(
        "objects",
        &[
            "hook: a new player",
            "hook: a new player",
            "hook: a player greets itself",
            "Ann greets Ann",
            "hook: a player greets another",
            "Ann greets Bob",
            "hook: a player greets nobody",
            "Ann greets nobody",
            "hook: a player follows another",
            "Ann follows Bob",
            "clrhook: skipped the hook of MyApp.Player:Follow, because `_other` is null or of another class",
            "Ann follows nobody",
        ],
    );
}

#[test]
fn reads_fields_of_every_kind() {
    check(
        "fields",
        &[
            "hook: a new player",
            "hook: a new player",
            "hook: 3 true Position { layer: 1, x: 2.0, y: 3 } [10, 20] (None 0 false) Some('é') None Eve 1000",
            "3 True (1 2 3) 10 20 ( 0 False) é  Eve 1000",
            "hook: 3 true Position { layer: 1, x: 2.0, y: 3 } [10, 20] (Some(\"Eve\") 5 true) Some('A') Some(\"Eve\") Flo 99.5",
            "3 True (1 2 3) 10 20 (Eve 5 True) A Eve Flo 99.5",
            "hook: (Some(\"Eve\") 5 true) (None 6 false) 0x3fc00000 1.5",
            "(Eve 5 True) ( 6 False) 1.5",
            "hook: (Some(\"Eve\") 5 true)",
            "applied (Eve 5 True)",
            "hook: [Some(\"Eve\"), None, Some(\"Flo\")]",
            "Eve  Flo",
        ],
    );
}

#[test]
fn reads_fields_of_generic_base_classes() {
    check(
        "inherited fields",
        &["hook: 5 [6, 7] Some(\"label\")", "5 2 label"],
    );
}

#[test]
fn replaces_the_object_of_a_generic_class() {
    check_change(
        "other boxes",
        &["in the box is text", "in the box is 1"],
        &["in the box is news", "no box of numbers"],
    );
}

#[test]
fn tells_classes_with_the_same_name_apart_by_their_assembly() {
    check("copied classes", &["hook: a new output", "set"]);
}

#[test]
fn checks_the_class_of_every_object() {
    let skipped = "clrhook: skipped the hook of MyApp.Methods:Meet, because `_rock` is null or of another class";
    check(
        "classes",
        &[
            "hook: a new player",
            "hook: Some(\"Gus\") meets Some(\"Gus\") and Some(\"Gus\")",
            skipped,
            "Gus meets Gus and Gus",
            "hook: None meets None and None",
            "hook: a rock meets something",
            "a rock meets a rock and text",
            "hook: a new player",
            "hook: Some(\"Hal\") meets None and None",
            skipped,
            "Hal meets a rock and ",
            "hook: None meets Some(\"Gus\") and None",
            "hook: a rock meets something",
            "a rock meets Gus and System.Int32[]",
            "hook: None meets None and None",
            "hook: a rock meets something",
            "a rock meets a rock and 5",
            "hook: compares -200",
            "-200",
        ],
    );
}

#[test]
fn names_the_line_that_reads_a_null_field() {
    let hooks = library("hooks");
    on_every_runtime(|_, mut app| {
        app.attach(&hooks).unwrap();
        let lines = app.run("null field");
        let message = lines.concat();
        assert!(message.contains("examples/hooks.rs"), "{message}");
        assert!(message.contains("the field owner is null"), "{message}");
        assert_eq!(lines.last().unwrap(), "the rock moves 2");
    });
}

#[test]
fn hands_over_strings() {
    check(
        "strings",
        &[
            "hook: Some(5) Some(\"plain\")",
            "5 plain",
            "hook: Some(12) Some(\"Grüße, 世界 😀\")",
            "12 Grüße, 世界 😀",
            "hook: Some(0) Some(\"\")",
            "0 ",
            "hook: None None",
            " ",
        ],
    );
}

#[test]
fn hands_over_arrays() {
    check(
        "arrays",
        &[
            "hook: [1, -2, 3] [1, 0] [Position { layer: 1, x: 2.0, y: 3 }, Position { layer: 4, x: 5.0, y: 6 }] Some([Some(\"one\"), None, Some(\"three\")])",
            "1 -2 3 | True False | (1 2 3) (4 5 6) | one  three",
            "hook: [] [] [] None",
            " |  |  | ",
        ],
    );
}

#[test]
fn hands_over_structs_of_every_size() {
    check(
        "structs",
        &[
            "hook: Vector3 { x: 1.5, y: -2.5, z: 3.0 } Position { layer: 1, x: 2.0, y: 3 } Big { a: 4, inner: Position { layer: 5, x: 6.0, y: 7 }, flag: 1 } Vector3 { x: 8.0, y: 9.0, z: 10.0 }",
            "<1.5, -2.5, 3> (1 2 3) Big { A = 4, Inner = (5 6 7), Flag = True } <8, 9, 10>",
            "hook: Vector3 { x: 0.0, y: 0.0, z: 0.0 } Position { layer: 255, x: 0.0, y: -1 } Big { a: -9223372036854775808, inner: Position { layer: 0, x: 0.0, y: 0 }, flag: 0 } Vector3 { x: -1.0, y: -2.0, z: -3.0 }",
            "<0, 0, 0> (255 0 -1) Big { A = -9223372036854775808, Inner = (0 0 0), Flag = False } <-1, -2, -3>",
        ],
    );
}

#[test]
fn reads_and_changes_what_references_lead_to() {
    let hooks = library("hooks");
    on_every_runtime(|_, mut app| {
        let before = app.run("references");
        assert_eq!(before, ["1 0.5 (1 2 3) old Red", "moved to (1 2 13)"]);
        app.attach(&hooks).unwrap();
        assert_eq!(
            app.run("references"),
            [
                "hook: 1 Position { layer: 1, x: 2.0, y: 3 } Some(\"old\") 0",
                "11 5.5 (1 2 3) old Green",
                "hook: Position { layer: 1, x: 2.0, y: 3 } 10",
                "moved to (1 -0.5 13)",
            ]
        );
    });
}

#[test]
fn changes_arguments_for_later_hooks_and_the_method() {
    check_change(
        "changes",
        &["1 2 3 4.5 5.5 False g Red (1 2 3) Big { A = 4, Inner = (5 6 7), Flag = False } 8"],
        &[
            "hook: 1 2 3 4.5 5.5 false 103 0 Position { layer: 1, x: 2.0, y: 3 } Big { a: 4, inner: Position { layer: 5, x: 6.0, y: 7 }, flag: 0 } 8",
            "hook: -1 65535 -1 -0.5 1e300 true 233 200 Position { layer: 1, x: 0.25, y: 3 } Big { a: 4, inner: Position { layer: 5, x: 6.0, y: -7 }, flag: 1 } -800000",
            "-1 65535 -1 -0.5 1E+300 True é Green (1 0.25 3) Big { A = 4, Inner = (5 6 -7), Flag = True } -800000",
        ],
    );
}

#[test]
fn keeps_objects_in_place_during_garbage_collections() {
    check("collections", &["hook: checks", "collected"]);
}

#[test]
fn finds_constructors_properties_and_nested_and_generic_classes() {
    check(
        "names",
        &[
            "hook: a new player",
            "hook: a new name",
            "now Dee",
            "hook: level 5",
            "level 5",
            "hook: open 1",
            "text 1",
            "hook: open 2",
            "7 2",
        ],
    );
}

#[test]
fn hands_over_the_object_of_strings_and_numbers() {
    check("built-in types", &["hook: ab 4", "hook: 5", "[ab  ] Int32"]);
}

#[test]
fn runs_hooks_once_and_in_order() {
    check_change(
        "bodies",
        &[
            "3 left",
            "2 left",
            "1 left",
            "0 left",
            "no result",
            "2",
            "1",
        ],
        &[
            "hook: loop 3",
            "hook: again 2",
            "2 left",
            "1 left",
            "hook: loop ended at 0",
            "hook: loop 0",
            "hook: again -1",
            "hook: try 0",
            "no result",
            "hook: try 5",
            "2",
            "hook: try 7",
        ],
    );
}

#[test]
fn skips_a_method_and_its_later_hooks() {
    check_change(
        "skips",
        &["ran 1", "new", "ran 2", "new"],
        &["hook: 1", "old", "hook: 2", "hook: 2 again", "ran 2", "new"],
    );
}

#[test]
fn reaches_a_method_that_was_inlined() {
    let hooks = library("hooks");
    on_every_runtime(|_, mut app| {
        assert_eq!(app.run("inline"), ["Outer"]);
        app.attach(&hooks).unwrap();
        assert_eq!(app.run("call"), ["hook: inner 2", "hook: Inner 2", "Inner"]);
    });
}

#[test]
fn hands_over_results_wherever_a_method_returns() {
    let own = |numbers| {
        [
            "divided",
            "-1 2",
            "divided",
            "no result",
            "Ida ",
            "True False",
            "<0.5, 1, 1.5> Big { A = 4, Inner = (1 2 3), Flag = True }",
            "(Jo 3 True) (Kim 0 False)",
            numbers,
        ]
    };
    let [
        divided,
        minus_two,
        _,
        no_result,
        names,
        colors,
        structs,
        hits,
        numbers,
    ] = own("102 2");
    check_change(
        "results",
        &own("2 2"),
        &[
            "hook: -5 gives -1",
            divided,
            "hook: 5 gives 2",
            minus_two,
            divided,
            no_result,
            "hook: a new player",
            "hook: Some(\"Ida\")",
            "hook: None",
            names,
            "hook: 0 true",
            "hook: 200 false",
            colors,
            "hook: Vector3 { x: 1.0, y: 2.0, z: 3.0 } * 0.5 = Vector3 { x: 0.5, y: 1.0, z: 1.5 }",
            "hook: Vector3 { x: 0.5, y: 1.0, z: 1.5 } again",
            "hook: Big { a: 4, inner: Position { layer: 1, x: 2.0, y: 3 }, flag: 1 }",
            structs,
            "hook: a new player",
            "hook: (Some(\"Jo\") 3 true) after 3",
            "hook: a new player",
            "hook: (Some(\"Kim\") 0 false) after 0",
            hits,
            numbers,
        ],
    );
}

#[test]
fn changes_results_for_later_hooks_and_the_caller() {
    check_change(
        "new results",
        &[
            "shrink 3",
            "3 1.5 True Red (1 3 2)",
            "shrink 500",
            "100 250 False Green (1 500 2)",
        ],
        &[
            "shrink 3",
            "hook: 3 becomes 3",
            "hook: -7 again",
            "-7 150 False Green (1 0.25 2)",
            "shrink 500",
            "hook: 500 becomes 100",
            "hook: -7 again",
            "-7 25000 True Green (1 0.25 2)",
        ],
    );
}

#[test]
fn returns_the_result_of_a_hook_that_skips_the_method() {
    check_change(
        "skipped results",
        &["shrink 7", "7 3.5 True Red (1 7 2) 7"],
        &["-8 1E+300 True Green (9 -0.5 -9) -9223372036854775808"],
    );
}

#[test]
fn replaces_results_by_other_objects() {
    check_change(
        "other objects",
        &["Ida Kim", "Ida 1 nobody null", "copy"],
        &[
            "hook: a new player",
            "hook: a new player",
            "hook: a new player",
            "hook: Some(\"Ida\")",
            "Jo Ida",
            "a rock 2 Ida null",
            "no player",
        ],
    );
}

#[test]
fn makes_new_strings_during_garbage_collections() {
    check_change(
        "new strings",
        &["'Grüße' Grüße 5 Grüße", "5 6 5 '' 160000"],
        &[
            "'' Grüße, 世界 😀0! 500000 Grüße",
            "<5 6> text 5 'from Rust' 0",
        ],
    );
}

#[test]
fn makes_new_objects_during_garbage_collections() {
    check_change(
        "new objects",
        &[" a rock 40000", "    ", " ", "  "],
        &[
            "hook: a new player",
            "load 1 Ned [1] (1, ) Green True 0.5 < 1  [] (, text) Red False 1 <>> Neo 0",
            "System.Object text late 0  [] (, ) Red False 0 <> 5 boxed",
            "text cause",
            "0 3 (1 2.5 3) (4 5.5 6)",
            "no label",
        ],
    );
}

#[test]
fn makes_structs_with_new_objects() {
    let parcel = "True <late 0  [] (, ) Red False 0 <>> 7 note 4 (1 2 3) [4] (entry 4, 4) May";
    check_change(
        "new structs",
        &["(old, 3) False <> 0  (0 0 0) [] (, )  ", "20000"],
        &[
            "hook: a new player",
            &format!("(new, 4) {parcel} (boxed, 5)"),
            "0",
        ],
    );
}

#[test]
fn calls_other_methods_and_goes_on() {
    let ticks = [
        "tick 1", "10", "tick 2", "20", "tick 3", "30", "tick 4", "40",
    ];
    let others = [
        "tick 5",
        "50",
        "tick 6",
        "60",
        "rest 1",
        "",
        "20000",
        "(1 4 2)",
        " False False",
    ];
    check_change(
        "calls",
        &[&ticks[..], &others].concat(),
        &[
            "hook: a new player",
            "hook: a new player",
            "hook: a new name",
            "now Zoe",
            "tick 1",
            "11",
            "tick 2",
            "21",
            "Bob moves 7",
            "tick 3",
            "31",
            "tick 4",
            "hook: a new player",
            "Dan joins at (1 2.5 3) with 4 5",
            "41",
            "too bad",
            "tick 6",
            "61",
            "hook: level 2",
            "level 2",
            "rest 1",
            "Bob",
            "0",
            "hook: level 4",
            "level 4",
            "(1 5 2)",
            "new True False",
        ],
    );
}

#[test]
fn replaces_arguments_and_results_with_new_objects() {
    check_change(
        "new arguments",
        &[
            "text Amy old Amy 1,2 3 False a rock ",
            " Amy    4 True a rock 5",
            "Amy greets Ben, Amy greets nobody",
            "null label 1 label 2 load 1 0  [] (, ) Red False 0 <> sent 1 0  [] (, ) Red False 0 <>",
            "Amy",
            "Amy",
            "20000",
            "20000",
        ],
        &[
            "hook: a new player",
            "hook: a new player",
            "new text Zoe not Some(\"old\") Amy 2,1 -7 False Amy (boxed, 1)",
            "nothing Amy    4 False a rock 5",
            "Amy greets the great Ben, Amy greets the great nobody",
            "hook: no label",
            "hook: <label 1>",
            "hook: label 2",
            "no label <label 1> label 2 new 1 0  [] (, ) Red False 0 <> new <sent> 2 0  [] (, ) Red False 0 <>",
            "hook: a new player",
            "Cat",
            "no player",
            "0",
            "0",
        ],
    );
}

#[test]
fn makes_arrays_with_objects_in_them() {
    check_change(
        "new arrays",
        &[
            " , 0 , ",
            "  Ann Bob 2",
            " Ann: a b",
            "accepted",
            "accepted",
            "accepted",
            "20000",
            "20000",
            "20000",
        ],
        &[
            "hook: a new player",
            "hook: a new player",
            "0 name 0 name 1 name 2, 3 |1|2 2, 0|0 1|0 1 2",
            "True False True (Cid, 1) (, 2) (Cid, 3) Bob  Ann 2",
            "hook: a new player",
            "xxx 0  [] (, ) Red False 0 <> xx 0  [] (, ) Red False 0 <> Dan: a b a b",
            "ArgumentException",
            "accepted",
            "InvalidCastException",
            "0",
            "0",
            "0",
        ],
    );
}

#[test]
fn takes_and_changes_values_of_type_parameters() {
    check_change(
        "type parameters",
        &[
            "Int32 5",
            "Nullable`1 6",
            "Nullable`1 ",
            "Object 7",
            "SByte -8",
            "Boolean True",
            "String text",
            "String ",
            "Entity Kim",
            "Boss Lea",
            "Position (1 2.5 3)",
            "Hit ( 4 False)",
            "Color Red",
            "1 2 3 4 5",
            "a 1 1 ",
            "a b",
            "1 1 b 5",
            "(2 2 2) Kim new",
            "a",
            "1",
            "1",
            "1",
            "Kim",
            "20000",
        ],
        &[
            "hook: a new player",
            "hook: a new player",
            "hook: number 5",
            "Int32 5",
            "hook: number 6",
            "Nullable`1 6",
            "hook: null",
            "Nullable`1 ",
            "hook: number 7",
            "Object 7",
            "hook: small -8",
            "SByte -8",
            "hook: flag true",
            "Boolean True",
            "hook: text text",
            "String text",
            "hook: null",
            "String ",
            "hook: player Kim",
            "Entity Kim",
            "hook: a new player",
            "hook: player Lea",
            "Boss Lea",
            "hook: position 1 2.5 3",
            "Position (1 2.5 3)",
            "hook: hit 4",
            "Hit ( 4 False)",
            "Color Red",
            "10 20 30 4 5",
            "? b true b ? b true b 1 ",
            "hook: T",
            "hook: object",
            "a b",
            "7 8 2 b 50",
            "(9 2 2) Max new",
            "made",
            "made",
            "made",
            "no text",
            "no text",
            "0",
        ],
    );
}

#[test]
fn takes_enums_of_generic_classes_as_numbers() {
    check_change(
        "nested enums",
        &["Large for Int32 Small"],
        &["hook: size 200", "Large for Int32 Large"],
    );
}

#[test]
fn reads_what_a_lambda_has_captured() {
    check("lambdas", &["hook: 4 four", "four 4"]);
}

#[test]
fn makes_delegates_that_call_functions() {
    check_change(
        "delegates",
        &[
            "6 7",
            "a b none",
            " b ccc dd",
            "7 (, 0) (, 0) ",
            "",
            "1 0",
            "text raised 3 3",
            "True",
            "20000",
        ],
        &[
            "hook: a new player",
            "10 12",
            "clrhook: skipped the hook of System.Func`3<string, MyApp.Player, string>, because `name` is null or of another class",
            "a of Roy b InvalidOperationException",
            "hook: moved to 1 2 3 true",
            " b dd ccc",
            "10 (Roy, 1) (, 1) made 0 0  [] (, ) Red False 0 <> made 1 0  [] (, ) Red False 0 <>",
            "System.Func`2[System.Int32,System.Int32]",
            "hook: called",
            "0 0",
            "hook: raised 3",
            "text raised 3 0",
            "True",
            "0",
        ],
    );
}

#[test]
fn keeps_panics_of_delegates_away_from_the_program() {
    let hooks = library("hooks");
    on_every_runtime(|_, mut app| {
        app.attach(&hooks).unwrap();
        let lines = app.run("failing delegates");
        let panics = lines.iter().filter(|line| *line == "expected").count();
        assert_eq!(panics, 2, "{lines:?}");
        assert!(lines.contains(&"InvalidOperationException".to_owned()));
        assert_eq!(lines.last().unwrap(), "survived");
    });
}

#[test]
fn changes_the_values_of_passed_on_tasks() {
    check_change(
        "passed tasks",
        &[
            "5 RanToCompletion null ready RanToCompletion  RanToCompletion",
            "True True",
            "direct 0  [] (, ) Red False 0 <> RanToCompletion, 6 RanToCompletion, (1, one) RanToCompletion, 1 RanToCompletion",
            "FormatException",
            "TaskCanceledException",
            "FormatException",
            "ArgumentException",
            "a rock RanToCompletion",
            "5 5 ready 1 1",
        ],
        &[
            "hook: cached Some(\"very ready\")",
            "hook: cached None",
            "16 RanToCompletion null very ready RanToCompletion  RanToCompletion",
            "hook: cached Some(\"very ready\")",
            "True True",
            "late 0  [] (, ) Red False 0 <> RanToCompletion, -7 RanToCompletion, (2, one) RanToCompletion, 2 RanToCompletion",
            "FormatException",
            "TaskCanceledException",
            "FormatException",
            "ArgumentException",
            "InvalidCastException",
            "hook: cached Some(\"very ready\")",
            "16 -6 very ready 2 2",
        ],
    );
}

#[test]
fn changes_passed_on_tasks_while_garbage_is_collected() {
    let hooks = library("hooks");
    on_every_runtime(|_, mut app| {
        // It can't run before the attach, because .NET 11 doesn't find callers with the method inlined.
        app.attach(&hooks).unwrap();
        assert_eq!(app.run("many passed tasks"), ["0"]);
    });
}

#[test]
fn changes_results_that_are_generic_structs() {
    check_change(
        "generic structs",
        &["4 null (0, 0) (3, 0.75) [(1 2 3), Red]"],
        &[
            "hook: MaybeInt { has_value: 1, value: 8 } MaybeInt { has_value: 1, value: 4 }",
            "hook: MaybeInt { has_value: 0, value: 0 } MaybeInt { has_value: 0, value: 0 }",
            "hook: Entry { key: Position { layer: 1, x: 2.0, y: 3 }, value: 0 } Ida 5",
            "null 7 (255, -0.5) (3, 1.5) [(1 0.25 3), Green]",
        ],
    );
}

#[test]
fn changes_structs_with_objects_and_checks_their_classes() {
    check_change(
        "structs with objects",
        &[
            "(Ida, 4) (Ida, 4) 160000",
            "( 2 False) (Lea 0 False)",
            "[Ida, ] [Ida, ]",
            "( 0 False) 0",
            "accepted",
            "accepted",
        ],
        &[
            "hook: a new player",
            "(Jo, 8) (, 8) 0",
            "hook: None 2 0",
            "hook: Some(\"Lea\") 0 0",
            "(Lea 3 True) ( 1 True)",
            "[Ida, Lea] [Ida, ]",
            "(Lea 0 False) 2",
            "refused",
            "refused",
        ],
    );
}

#[test]
fn changes_structs_with_generic_types_in_generic_structs() {
    check_change(
        "nested types",
        &[
            "(, 0) (5, 5) (<1, 2, 3>, 4) [Red, (3, )]",
            "0 0 False",
            "accepted",
            "accepted",
            "accepted",
        ],
        &[
            "hook: a new player",
            "hook: 0 0 0",
            "hook: 1 5 5",
            "(9, 0) (, 5) (<1, 2, 7>, 4) [Green, (4, Moe)]",
            "1 3 True",
            "refused",
            "refused",
            "refused",
        ],
    );
}

#[test]
fn changes_arguments_of_async_methods() {
    check_change("async", &["8"], &["hook: wait 4", "10"]);
}

#[test]
fn changes_the_values_of_tasks_and_hands_exceptions_to_them() {
    check_change(
        "task values",
        &[
            "text 5 1 (1, )",
            "2 3 20000",
            "done waiting",
            "done waiting",
            "done waiting",
            "done waiting",
        ],
        &[
            "hook: 101",
            "<text> 5 101 (, )",
            "20 30 0",
            "done waiting",
            "InvalidCastException",
            "done waiting",
            "ArgumentException",
        ],
    );
}

#[test]
fn runs_the_method_when_its_hook_panics() {
    let hooks = library("hooks");
    on_every_runtime(|_, mut app| {
        app.attach(&hooks).unwrap();
        let lines = app.run("panic");
        assert!(lines.concat().contains("bad luck"), "{lines:?}");
        assert!(lines.contains(&"survived 13".to_owned()));
        assert!(!lines.contains(&"survived 14".to_owned()));
        assert_eq!(lines.last().unwrap(), "spared 13");
    });
}

/// What is wrong with the hooks in `mistakes.rs`, except for what depends on the version of .NET.
const MISTAKES: &[&str] = &[
    "Error: MyApp.Methods.Pick: there is no colon between the class and the method",
    "MyApp.Nobody:Pick: the program has loaded no assembly with the class MyApp.Nobody",
    "MyApp.Methods:Drop: the class has no method Drop of its own",
    "MyApp.Methods:Pick: the hook takes (f32), but the method takes (int) or (long) or (char) or (string)",
    "MyApp.Player:Greet: the hook takes (Option<Object>), but the method takes (MyApp.Player, MyApp.Player)",
    "MyApp.Methods:Generic: the hook takes (Object), but the method takes (T)",
    "MyApp.Methods:Say: the hook fits several overloads: (object) or (string)",
    "MyApp.Entity:Move: the method has no .NET code to change, like all abstract and native methods",
    "MyApp.Methods:Wrap: the hook takes (Wrapped), but the method takes (System.ValueTuple`1<T>)",
    "MyApp.Methods:Spans: the hook takes (usize, i32), but the method takes (System.Span`1<int>, System.Nullable`1<int>)",
    "MyApp.Methods:Locked: the method has no access to the class MyApp.Locked+Key, so hooks can't put anything there",
    "MyApp.Methods:Locks: the method has no access to the class MyApp.Locked+Key, so hooks can't put anything there",
    "MyApp.Methods:Split: the hook takes (NoArguments, i32), but after the method it takes (System.ValueTuple`2<byte, double>, int) and can only change the result",
    "MyApp.Methods:Split: the hook takes (NestedArguments, i32), but after the method it takes (System.ValueTuple`2<byte, double>, int) and can only change the result",
    "MyApp.Methods:Text: the hook takes (Option<WrongName>), but the method takes (string)",
    "MyApp.Methods:Arrays: the hook takes (&[u32], &[u8], &[WrongFields], Object), but the method takes (int[], bool[], MyApp.Position[], string[])",
    "MyApp.Methods:References: the hook takes (&mut i32, &f64, &WrongFields, &Option<Str>, &u8), but the method takes (ref int, ref double, ref readonly MyApp.Position, ref string, ref MyApp.Color)",
    "MyApp.Player:Follow: the hook takes (WrongPlayer, Unrelated), but the method takes (MyApp.Player, MyApp.Player)",
    "MyApp.Methods:Team: the hook takes (&[Option<Unrelated>]), but the method takes (MyApp.Player[])",
    "MyApp.Methods:Meet: the hook takes (Interface, Generic, Option<Object>), but the method takes (MyApp.Entity, MyApp.IEntity, object)",
    "MyApp.Player:Greet: the hook takes (NoStruct, Object), but the method takes (MyApp.Player, MyApp.Player)",
    "MyApp.Methods:Inner: the hook returns Flow, which isn't possible for a method that returns string",
    "MyApp.Methods:Divide: the hook returns ControlFlow<i64>, which isn't possible for a method that returns int",
    "MyApp.Methods:Loop: the hook returns ControlFlow<i32>, which isn't possible for a method that returns void",
    "MyApp.Methods:Strike: the hook returns ControlFlow<Option<WrongHit>>, which isn't possible for a method that returns MyApp.Hit",
    "MyApp.Methods:NameOf: the hook returns ControlFlow<Option<Unrelated>>, which isn't possible for a method that returns string",
    "MyApp.Methods:IsRed: the hook returns ControlFlow<String>, which isn't possible for a method that returns bool",
    "MyApp.Methods:Divide: the hook takes (i64, i32), but after the method it takes (int, int) and can only change the result",
    "MyApp.Methods:Loop: the hook takes (&mut i32), but after the method it takes (int) and can only change the result",
    "MyApp.Methods:NameOf: the hook takes (&mut i32, Object), but after the method it takes (string, MyApp.Player) and can only change the result",
    "MyApp.Methods:Make: MyApp.Player has no constructor that takes (i32), but one that takes (string)",
    "MyApp.Methods:Make: several constructors of System.Text.StringBuilder fit: (string) or (System.Text.StringBuilder)",
    "MyApp.Methods:Make: MyApp.Entity is abstract, static, an interface or a delegate, so `new!` can't make one",
    "MyApp.Methods:Make: System.Action is abstract, static, an interface or a delegate, so `new!` can't make one",
    "MyApp.Methods:Make: the method has no access to the constructor of MyApp.Single",
    "MyApp.Methods:Make: System.Collections.Generic.List`1 is generic, so add its types, as in `System.Collections.Generic.List`1<int>`",
    "MyApp.Methods:Make: the program has loaded no assembly with the class MyApp.Nowhere",
    "MyApp.Methods:Place: MyApp.Position has no field z, but all of these have to be declared: layer, x, y",
    "MyApp.Methods:Place: MyApp.Position also has other fields, and all of these have to be declared: layer, x, y",
    "MyApp.Methods:Place: the field x of MyApp.Position is of the type double, not String",
    "MyApp.Methods:Load: the hook returns ControlFlow<NewRock>, which isn't possible for a method that returns MyApp.Load",
    "MyApp.Methods:Sizes: the hook returns ControlFlow<Vec<u32>>, which isn't possible for a method that returns int[]",
    "MyApp.Tasks:Pass: the hook takes (i64), but after the method it takes (int) and can only change the result",
    "MyApp.Box`1:Keep: the value of the task has a `T` in its type, so the method has to be `async` itself",
    "MyApp.Methods:Rest: no method with these parameters returns a task with a value, but the methods take (int)",
    "MyApp.Methods:Fetch: several methods with tasks have this name, so add the types of one, as in `:Name(int)`: (string) or (int)",
    "MyApp.Methods:Fetch(long): no method with these parameters returns a task with a value, but the methods take (string) or (int)",
    "MyApp.Methods:Relay: the hook takes (i64), but after the method it takes (int) and can only change the result",
    "MyApp.Box`1:Take: the hook takes (Object), but after the method it takes (T) and can only change the result",
    "MyApp.Methods:Visit: the hook returns ControlFlow<i32>, which isn't possible for a method that returns MyApp.IEntity",
    "MyApp.News:Greet: the hook takes (Object, Slot<Object, i32>), but the method takes (MyApp.Player, string)",
    "MyApp.News:Greet: the hook takes (Slot<Object, NewRock>, Str), but the method takes (MyApp.Player, string)",
    "MyApp.News:Greet: MyApp.Player has no constructor that takes (i32), but one that takes (string)",
    "MyApp.News:Greet: the hook takes (Str, Object, Slot<Str, String>), but after the method it takes (string, MyApp.Player, string) and can only change the result",
    "MyApp.News:Names: the hook returns ControlFlow<Vec<Vec<i32>>>, which isn't possible for a method that returns string[]",
    "MyApp.News:Entities: the hook returns ControlFlow<[Option<Str>; 1]>, which isn't possible for a method that returns MyApp.IEntity[]",
    "MyApp.Methods:Loop: the hook takes (Any<i32>), but the method takes (int)",
    "MyApp.Generics:Narrow: the `T` of the method can also be a `ref struct`, which never becomes an object",
    "MyApp.Generics:Same: the hook returns ControlFlow<i32>, which isn't possible for a method that returns T",
    "MyApp.Delegates:Apply: the function for System.Func`2<int, int> takes (f32) and returns i32, but the delegate takes (int) and returns int",
    "MyApp.Delegates:Apply: the function for System.Func`2<int, int> takes (i32) and returns nothing, but the delegate takes (int) and returns int",
    "MyApp.Delegates:Either: MyApp.Player is no delegate type, so `delegate!` can't make one",
    "MyApp.Methods:References: the hook takes (&Cell<i32>, &f64, &Cell<WrongFields>, &Option<Str>, &u8), but the method takes (ref int, ref double, ref readonly MyApp.Position, ref string, ref MyApp.Color)",
    "MyApp.Methods:Last: the hook takes (&Cell<i32>, Object), but the method takes (ref readonly int, int[])",
    "MyApp.Methods:Last: the hook takes (&Cell<i32>, &i32, Object), but after the method it takes (ref readonly int, ref readonly int, int[]) and can only change the result",
    "MyApp.Position:ToString: the hook takes (&Cell<WrongFields>), but the method takes (ref readonly MyApp.Position)",
    "MyApp.Big:ToString: the hook takes (&Cell<WrongOrder>), but the method takes (ref readonly MyApp.Big)",
    "MyApp.Delegates:Changing: the function for MyApp.Change takes (&Cell<i32>, &Cell<WrongFields>) and returns nothing, but the delegate takes (ref int, ref readonly MyApp.Position) and returns void",
    "MyApp.Calls:Rest: there is no colon between the class and the method in MyApp.Rock",
    "MyApp.Calls:Rest: the class has no method of its own for MyApp.Player:Jump",
    "MyApp.Calls:Tick: the call takes (Option<Object<'call>>, i32), but MyApp.Player:Rename takes (MyApp.Player, string)",
    "MyApp.Calls:Leader: MyApp.Team:Find returns MyApp.Player, not MyApp.Load",
    "MyApp.Calls:Tick: MyApp.Team:First has type parameters of its own, so `call!` can't use it",
    "MyApp.Calls:Tick: the hooked method has no access to MyApp.Team:Hide",
    "System.ValueTuple`2<byte, double>: the field Item2 is of the type double, not f32",
    "System.ValueTuple`2<System.Nullable`1<int>, int>: it takes 16 bytes in C# and 12 in Rust, so put `#[repr(align(8))]` in front of it",
    "System.Nullable`1: System.Nullable`1 is generic, so add its types, as in `System.Nullable`1<int>`",
    "System.ValueTuple`2<int, System.Nullable`1>: System.Nullable`1 is generic, so add its types, as in `System.Nullable`1<int>`",
    "MyApp.Positon: the program has loaded no assembly with the class MyApp.Positon",
    "MyApp.Position: the field x is of the type double, not f32",
    "MyApp.Position: there is no field z, or it is static",
    "MyApp.Big: all fields have to be declared in this order: A, Inner, Flag",
    "MyApp.Union: it has a layout that Rust can't repeat, so declare it with `class!`",
    "MyApp.Player: there is no field name, or it is static",
    "MyApp.Player: there is no field Count, or it is static",
    "MyApp.Player: the field Tag is of the type string, not Option<Any<i32>>",
    "MyApp.Player: the field Health is of the type double, not f32",
    "MyApp.Player: the field Level is of the type int, not &mut i32",
    "MyApp.Player: the field Friend is of the type MyApp.Entity, not Option<Unbound>",
    "MyApp.Box`1: generic classes aren't possible, so use `Object`",
    "MyApp.Hit: the field Source is of the type MyApp.Player, not Option<Hidden>",
    "MyApp.Playr: the program has loaded no assembly with the class MyApp.Playr",
    "MyApp.IEntity: it is an interface, which has no fields, so use `Object`",
    "MyApp.Thing`1: generic classes aren't possible, so use `Object`",
    "MyApp.Player: it is no struct, so declare it with `class!`",
];

#[test]
fn lists_every_mistake_and_takes_the_corrected_library() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("libhooks.so");
    let (mistakes, hooks) = (library("mistakes"), library("hooks"));
    on_every_runtime(|runtime, mut app| {
        let file = file.with_extension(runtime);
        fs::copy(&mistakes, &file).unwrap();
        let error = app.attach(&file).unwrap_err();
        // Which assemblies have the class and how async methods work depends on the version of .NET.
        let (differing, others): (Vec<_>, Vec<_>) = error.lines().partition(|line| {
            ["System.SR:Format", "MyApp.Methods:Wait"]
                .iter()
                .any(|one| line.starts_with(one))
        });
        assert!(differing[0].contains("System.Private.CoreLib, System.Console"));
        let wait = [
            "MyApp.Methods:Wait: skipping isn't possible for runtime-async methods",
            "MyApp.Methods:Wait: `after` isn't possible for runtime-async methods",
        ];
        let expected = if major(runtime) < 11 {
            &[][..]
        } else {
            &wait[..]
        };
        assert_eq!(&differing[1..], expected);
        assert_eq!(others, MISTAKES);
        assert_eq!(app.run("overloads")[1], "long 2");
        // Cargo also writes a new file under the old name.
        fs::remove_file(&file).unwrap();
        fs::copy(&hooks, &file).unwrap();
        app.attach(&file).unwrap();
        assert_eq!(app.run("overloads")[1], "hook: long 2");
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

/// Attaches to a runtime that answers `status` after its library has reported a problem.
fn attach_with_problem(status: u32) -> std::process::Output {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("dotnet-diagnostic-1-1-socket");
    let listener = UnixListener::bind(socket).unwrap();
    thread::scope(|scope| {
        scope.spawn(|| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut header = [0; 20];
            stream.read_exact(&mut header).unwrap();
            let size = u16::from_le_bytes([header[14], header[15]]);
            let mut message = vec![0; usize::from(size) - header.len()];
            stream.read_exact(&mut message).unwrap();
            // The name of the report comes last.
            let message = String::from_utf8_lossy(&message);
            let start = message.rfind(folder.path().to_str().unwrap()).unwrap();
            fs::write(&message[start..], "a problem\n").unwrap();
            stream
                .write_all(b"DOTNET_IPC_V1\0\x18\0\xFF\0\0\0")
                .unwrap();
            stream.write_all(&status.to_le_bytes()).unwrap();
        });
        Command::new(CLRHOOK)
            .args(["attach", "1", CLRHOOK])
            .env("TMPDIR", folder.path())
            .output()
            .unwrap()
    })
}

#[test]
fn warns_about_problems_of_a_library_that_stays() {
    let output = attach_with_problem(0);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("is active in process 1"));
    let warning = String::from_utf8_lossy(&output.stderr);
    assert!(warning.starts_with("Warning: "), "{warning}");
    assert!(warning.ends_with("\na problem\n"), "{warning}");
}

#[test]
fn fails_with_the_problems_of_a_library_that_was_refused() {
    let output = attach_with_problem(0x8013_1375);
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"");
    assert_eq!(output.stderr, b"Error: a problem\n");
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
