//! Hooks for the app that the end-to-end tests attach to.

use clrhook::{Object, hooks};

hooks! {
    #[expect(clippy::too_many_arguments, reason = "the method has as many")]
    "MyApp.Methods:Numbers" => fn on_numbers(
        a: i8, b: u8, c: i16, d: u16, e: i32, f: u32, g: i64, h: u64, i: isize, j: usize,
        k: f32, l: f64, m: bool, n: u16, o: u8, p: i32,
    ) {
        let n = char::from_u32(n.into()).unwrap_or_default();
        println!("hook: {a} {b} {c} {d} {e} {f} {g} {h} {i} {j} {k} {l:?} {m} {n} {o} {p}");
    }

    "MyApp.Methods:Pick" => fn on_pick(number: i64) {
        println!("hook: long {number}");
    }

    "MyApp.Player:Greet" => fn on_greet(player: Object, other: Option<Object>) {
        let other = match other {
            Some(other) if other == player => "itself",
            Some(_) => "another",
            None => "nobody",
        };
        println!("hook: a player greets {other}");
    }

    "MyApp.Player:Follow" => fn on_follow(_player: Object, _other: Object) {
        println!("hook: a player follows another");
    }

    "MyApp.Player:.ctor" => fn on_new(_player: Object, _name: Object) {
        println!("hook: a new player");
    }

    "MyApp.Player:set_Name" => fn on_set_name(_player: Object, _name: Option<Object>) {
        println!("hook: a new name");
    }

    "MyApp!MyApp.Player+Stats:Reset" => fn on_reset(level: i32) {
        println!("hook: level {level}");
    }

    "MyApp.Box`1:Open" => fn on_open(_box: Object, times: i32) {
        println!("hook: open {times}");
    }

    "MyApp.Methods:Loop" => fn on_loop(count: i32) {
        println!("hook: loop {count}");
    }

    "MyApp.Methods:Loop" => fn on_loop_again(count: i32) {
        println!("hook: again {count}");
    }

    "MyApp.Methods:Try" => fn on_try(number: i32) {
        println!("hook: try {number}");
    }

    "MyApp.Methods:Panic" => fn on_panic(number: i32) {
        assert_ne!(number, 13, "bad luck");
        println!("hook: {number}");
    }

    "MyApp.Methods:Inner" => fn on_inner(number: i32) {
        println!("hook: inner {number}");
    }
}
