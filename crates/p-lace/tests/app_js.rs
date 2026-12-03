//! The logic of `assets/app.js` run by node against stand-ins for the browser (typed members, the JSON extension for htmx,
//! what happens with an answer, what a refresh carries over, a refresh that fails, a stream that breaks). The stand-ins
//! are no browser: layout, real htmx and the real DOM are not covered.

#[test]
fn the_script_does_what_the_pages_expect_of_it() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = std::process::Command::new("node")
        .env("TZ", "UTC")
        .arg(dir.join("tests/app_js_test.js"))
        .arg(dir.join("assets/app.js"))
        .output();
    match out {
        Ok(o) => {
            assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            assert!(String::from_utf8_lossy(&o.stdout).contains("all checks passed"));
        }
        Err(_) => {
            eprintln!("SKIPPED: node is not installed");
            assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
        }
    }
}
