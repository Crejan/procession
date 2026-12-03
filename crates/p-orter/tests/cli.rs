//! The binary's command line.

use std::process::Command;

use p_ermit::probe::{PROBE_ALL, assert_clean_in};

#[test]
fn no_message_of_the_binary_carries_a_control_character_or_a_bidirectional_mark() {
    for words in [&["check"][..], &["serve"], &["setup"], &["run", "mail", "inbox"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_porter"))
            .arg("--config")
            .arg(format!("/nonexistent/{PROBE_ALL}"))
            .args(words)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(3), "{words:?}");
        assert!(out.stdout.is_empty(), "{words:?}");
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(said.contains("nonexistent"), "{said}");
        said.lines().for_each(|line| assert_clean_in("stderr", line));
    }
}

/// A sudo rule allows `porter run mail *`: nothing after the verb may be read as an option.
#[test]
fn a_config_after_the_verb_is_a_parameter_and_not_read_as_the_settings() {
    let out = Command::new(env!("CARGO_BIN_EXE_porter"))
        .args(["--config", "/nonexistent/first", "run", "mail", "inbox", "--config", "/nonexistent/second"])
        .output()
        .unwrap();
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(said.contains("/nonexistent/first") && !said.contains("/nonexistent/second"), "{said}");
}
