//! The logic of `assets/app.js` run by node against stand-ins for the browser (typed members, the JSON extension for htmx,
//! what happens with an answer, what a refresh carries over, a refresh that fails, a stream that breaks). The stand-ins
//! are no browser: layout, real htmx and the real DOM are not covered.

#[test]
fn the_script_does_what_the_pages_expect_of_it() {
    node(&[], "app.js: all checks passed");
}

#[test]
fn a_refresh_gives_the_focus_back_to_a_button_or_a_link_only_on_an_exact_match() {
    node(&["focus"], "app.js focus: all checks passed");
}

/// The script under test, run with `args`; it passed where it says `done`.
fn node(args: &[&str], done: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = std::process::Command::new("node")
        .env("TZ", "UTC")
        .arg(dir.join("tests/app_js_test.js"))
        .arg(dir.join("assets/app.js"))
        .args(args)
        .output();
    match out {
        Ok(o) => {
            assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            assert!(String::from_utf8_lossy(&o.stdout).contains(done));
        }
        Err(_) => {
            eprintln!("SKIPPED: node is not installed");
            assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
        }
    }
}
