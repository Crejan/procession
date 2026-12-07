//! The hand script's tool (`mac/hand-test/helper-run.sh`): speaks to the snapshot helper by hand, from whatever
//! signature the copy of this program has, and prints one line per answer. Never installed or packaged.
//!
//!   helper-drive TEAM status | take | release N | hold SECONDS | spawn-take PROGRAM
//!
//! TEAM is the team the helper is signed by (a program signed by no team cannot name it itself). `hold` takes a snapshot,
//! prints its hold, waits, and releases it, so that the script can look at the mount and kill the process; `spawn-take`
//! connects, runs PROGRAM (with the argument `catalog`) to its end while the connection stays open in this process, and
//! only then sends `take`: the shape of check H2, a program that has run the signed preserve and keeps its connection.
//! Exit code: 0 answered, 3 refused or not answered, 2 usage.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use std::io::Write;
    use std::process::ExitCode;
    use std::time::Duration;

    use p_reserve_core::snapshot::client::Helper;
    use p_reserve_core::snapshot::protocol::Hold;
    use p_reserve_core::snapshot::source::{HelperError, SnapshotHelper};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let usage = || {
        eprintln!("usage: helper-drive TEAM status | take | release N | hold SECONDS | spawn-take PROGRAM");
        ExitCode::from(2)
    };
    let Some((&team, rest)) = args.split_first() else { return usage() };
    // A refused or silent peer is let go by the helper at once; 30 s is for a helper that does not answer at all.
    let helper = match Helper::connect_for(team, Duration::from_secs(30)) {
        Ok(helper) => helper,
        Err(why) => {
            println!("unreachable {why}");
            return ExitCode::from(3);
        }
    };
    let words = |why: &HelperError| match why {
        HelperError::Unreachable(why) => format!("unreachable {why}"),
        HelperError::Refused(code) => format!("refused {}", code.name()),
    };
    let flush = || {
        let _ = std::io::stdout().flush();
    };
    let take = |helper: &Helper| -> Result<Hold, HelperError> { helper.take() };
    match rest {
        ["status"] => {
            // The client has no verb `status`, only `take` and `release`. The helper answers a release of a hold no
            // one has with `no-such-hold`, which shows that it answers at all and takes no snapshot.
            let line = match helper.release(&Hold { number: 0, path: String::new() }) {
                Ok(()) | Err(HelperError::Refused(_)) => "answered".to_owned(),
                Err(why) => words(&why),
            };
            println!("status {line}");
            ExitCode::from(if line == "answered" { 0 } else { 3 })
        }
        ["spawn-take", program] => {
            let ran = std::process::Command::new(program).arg("catalog").output();
            println!("spawned {}", if ran.is_ok() { "ran" } else { "did not run" });
            flush();
            match take(&helper) {
                Ok(hold) => {
                    println!("take ok hold={} path={}", hold.number, hold.path);
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    println!("take {}", words(&why));
                    ExitCode::from(3)
                }
            }
        }
        ["take"] => match take(&helper) {
            Ok(hold) => {
                println!("take ok hold={} path={}", hold.number, hold.path);
                // Left to the end of this connection, as a killed preserve leaves it.
                std::mem::forget(helper);
                ExitCode::SUCCESS
            }
            Err(why) => {
                println!("take {}", words(&why));
                ExitCode::from(3)
            }
        },
        ["release", number] => match number.parse() {
            Ok(number) => match helper.release(&Hold { number, path: String::new() }) {
                Ok(()) => {
                    println!("release ok");
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    println!("release {}", words(&why));
                    ExitCode::from(3)
                }
            },
            Err(_) => usage(),
        },
        ["hold", seconds] => match (seconds.parse::<u64>(), take(&helper)) {
            (Ok(seconds), Ok(hold)) => {
                println!("hold ok hold={} path={}", hold.number, hold.path);
                flush();
                std::thread::sleep(Duration::from_secs(seconds));
                println!("released {}", words_ok(helper.release(&hold)));
                ExitCode::SUCCESS
            }
            (Err(_), _) => usage(),
            (_, Err(why)) => {
                println!("hold {}", words(&why));
                ExitCode::from(3)
            }
        },
        _ => usage(),
    }
}

#[cfg(target_os = "macos")]
fn words_ok(result: Result<(), p_reserve_core::snapshot::source::HelperError>) -> &'static str {
    if result.is_ok() { "ok" } else { "not" }
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("helper-drive is for macOS");
    std::process::ExitCode::from(2)
}
