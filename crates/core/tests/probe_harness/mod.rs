//! The harness of the probe-replay tests: `println!` of the included probe programs writes into a
//! buffer, and the buffer is compared with the output the build this code replaces gave
//! (`tests/data/probes/<name>.txt`). A test file declares it with `#[macro_use] mod probe_harness;`
//! before any probe module, so that the macro below is the `println!` those modules see.

use std::cell::RefCell;

thread_local! {
    static PROBE_OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn probe_emit(text: &str) {
    PROBE_OUTPUT.with(|out| out.borrow_mut().push_str(text));
}

macro_rules! println {
    () => {
        $crate::probe_harness::probe_emit("\n")
    };
    ($($arg:tt)*) => {{
        $crate::probe_harness::probe_emit(&format!($($arg)*));
        $crate::probe_harness::probe_emit("\n");
    }};
}

pub fn probe_check(name: &str, run: fn()) {
    PROBE_OUTPUT.with(|out| out.borrow_mut().clear());
    run();
    let got = PROBE_OUTPUT.with(|out| out.borrow().clone());
    let path = format!(
        "{}/tests/data/probes/{name}.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    if got != expected {
        let (mut got_lines, mut expected_lines) = (got.lines(), expected.lines());
        for number in 1.. {
            let (g, e) = (got_lines.next(), expected_lines.next());
            assert!(
                g == e,
                "{name} differs at line {number}\n  got      {g:?}\n  expected {e:?}"
            );
            assert!(g.is_some(), "{name} differs in its final line break");
        }
    }
}

/// One test per probe program: `snapshots!(p_one, p_two)`.
macro_rules! snapshots {
    ($($name:ident),+ $(,)?) => {$(
        // `p_traits` names associated constants after the traits it probes (`Debug`, `Clone`, ...).
        #[allow(non_upper_case_globals)]
        mod $name {
            include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/probes/", stringify!($name), ".rs"));
            pub fn probe_run() {
                main()
            }
        }
        #[test]
        fn $name() {
            $crate::probe_harness::probe_check(stringify!($name), $name::probe_run);
        }
    )+};
}
