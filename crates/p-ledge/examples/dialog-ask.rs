//! Asks one question through the dialog program the way `pledge serve` does, for a check by hand on a Mac
//! (`doc/dialog-for-a-mac.md`): pledge's own code starts the program, sends the show and reads the ending. It holds no
//! key and asks nothing of a key holder: what it prints is what pledge makes of the person's button, never a
//! signature and never an approval.
//!
//!   dialog-ask PROGRAM go-on [--timeout MS] [--cancel-after MS]
//!   dialog-ask PROGRAM admission [--general] [--timeout MS] [--cancel-after MS]
//!   dialog-ask PROGRAM request [--timeout MS] [--cancel-after MS]
//!
//! `go-on` is the question of a setup as pledge shows it, with the button that goes on to the touch; `admission` the
//! question about an unknown program, with a button to admit generally where `--general` is given; `request` a request,
//! which has no button but the one that declines. The last line says what pledge made of the person's answer.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use p_ledge::dialog::{Description, Dialogs, Outcome, Wait};
use p_ledge::dialog_process::ProcessDialogs;
use p_ledge::policy::Admission;

fn usage() -> ExitCode {
    eprintln!(
        "usage: dialog-ask PROGRAM go-on|admission|request [--general] [--timeout MS] [--cancel-after MS]\n  \
         PROGRAM is the dialog program, an absolute path; the last line printed is what pledge made of the answer"
    );
    ExitCode::from(2)
}

fn setup_question() -> Description {
    Description {
        title:
            "set up pledge for kim at the site harbor: make the keys confirmed, automatic, delegation and connection"
                .into(),
        fields: vec![
            ("site", "harbor".into()),
            ("person", "kim".into()),
            ("broker", "broker.harbor.example:8443 (TLS name broker.harbor.example)".into()),
            (
                "TLS root",
                "6D:41:0C:9A:55:E2:17:BE:03:D8:7A:F1:29:C4:60:8B:A3:5E:D2:91:4F:07:BC:36:E8:1A:72:CD:95:2B:F0:44"
                    .into(),
            ),
            ("approvals CA", "SHA256:Jq3o1Xl0Pz2sVb8mN5eYtRkWdHc7uAaZgFiL4xQvC9E".into()),
            ("SSH CA", "SHA256:b7Kd2MwXn0RjT6vYpUe1HsZcLq8AaGfOiN3xVt5CyE4".into()),
        ],
    }
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let (Some(program), Some(sample)) = (arguments.next(), arguments.next()) else { return usage() };
    let (mut general, mut timeout, mut cancel_after) = (false, 120_000_u64, None::<u64>);
    while let Some(argument) = arguments.next() {
        let mut number = || arguments.next().and_then(|n| n.parse::<u64>().ok());
        match argument.as_str() {
            "--general" => general = true,
            "--timeout" => match number() {
                Some(ms) => timeout = ms,
                None => return usage(),
            },
            "--cancel-after" => match number() {
                Some(ms) => cancel_after = Some(ms),
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let started = std::time::Instant::now();
    let cancelled = move || cancel_after.is_some_and(|ms| started.elapsed() >= Duration::from_millis(ms));
    let wait = Wait { timeout: Duration::from_millis(timeout), cancelled: &cancelled };
    let dialogs = ProcessDialogs::new(PathBuf::from(program));
    let not_an_answer = |outcome: &str| println!("after {:.1} s: {outcome}", started.elapsed().as_secs_f32());
    match sample.as_str() {
        "go-on" => match dialogs.go_on("unused: the window has its own", &setup_question(), &wait) {
            Outcome::Answer(true) => println!("go on: the person went on to the touch (this is no yes)"),
            Outcome::Answer(false) => println!("go on: no"),
            Outcome::Timeout => not_an_answer("nobody answered in time"),
            Outcome::Cancelled => not_an_answer("the question was no longer wanted"),
            Outcome::Unavailable => not_an_answer("the question could not be asked"),
        },
        "admission" => {
            let what =
                Description { title: "create an SSH signature".into(), fields: vec![("namespace", "git".into())] };
            match dialogs.ask_admission("/usr/bin/git", &what, general, &wait) {
                Outcome::Answer(answer) => println!(
                    "admission: {}",
                    match answer {
                        Admission::Block => "block",
                        Admission::DeclineOnce => "decline once",
                        Admission::AdmitOnce => "admit once",
                        Admission::AdmitGenerally => "admit generally",
                    }
                ),
                Outcome::Timeout => not_an_answer("nobody answered in time"),
                Outcome::Cancelled => not_an_answer("the question was no longer wanted"),
                Outcome::Unavailable => not_an_answer("the question could not be asked"),
            }
        }
        "request" => {
            let what = Description {
                title: "an agent asks for this to be carried out".into(),
                fields: vec![("action", "restart".into()), ("host", "a.example".into())],
            };
            match dialogs.ask_request(&what, &wait) {
                Outcome::Answer(_) => println!("request: declined"),
                Outcome::Timeout => not_an_answer("nobody answered in time"),
                Outcome::Cancelled => not_an_answer("the question was no longer wanted"),
                Outcome::Unavailable => not_an_answer("the question could not be asked"),
            }
        }
        _ => return usage(),
    }
    ExitCode::SUCCESS
}
