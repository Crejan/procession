//! The operator's hand run on a Mac is one script, `mac/hand-test/run.sh`, and two pages say what each of its steps
//! runs and shows: the first signed run (`doc/holder-for-a-mac.md`) and the first approval
//! (`doc/first-approval-on-a-mac.md`). Nothing of the run is executed here: this holds the script and the pages to
//! the same steps, the same commands and the same expected words, so that neither changes without the other.

mod common;

use std::process::Command;

use common::{run, text};

#[test]
fn the_hand_run_script_and_its_pages_name_the_same_steps_and_words() {
    let out =
        run(Command::new("sh").args(["mac/hand-test/run.sh", "--check-pages"]).current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its pages differ:\n{}", text(&out));
}

#[test]
fn the_setup_hand_script_and_its_page_name_the_same_steps_and_words() {
    let out = run(Command::new("sh")
        .args(["mac/hand-test/setup-run.sh", "--check-pages"])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its page differ:\n{}", text(&out));
}
