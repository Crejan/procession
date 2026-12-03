//! `porter [--config <file>] serve | check | setup [--if-due] | run <catalogue> <verb> [parameter...] | --version`.
//!
//! `--config` stands **before** the command, never after it: a sudo rule allows `porter run <catalogue> *`, and
//! whatever follows the verb is a parameter.

use std::path::PathBuf;
use std::process::ExitCode;

use p_orter::{commands, runner, settings};

const USAGE: &str = "usage: porter [--config <file>] serve | check | setup [--if-due] | \
                     run <catalogue> <verb> [parameter...] | --version";

fn main() -> ExitCode {
    let mut words: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let mut config = PathBuf::from(settings::DEFAULT_FILE);
    if words.first().is_some_and(|w| w == "--config") && words.len() > 1 {
        config = words.remove(1).into();
        words.remove(0);
    }
    let Ok(words) = words.into_iter().map(std::ffi::OsString::into_string).collect::<Result<Vec<_>, _>>() else {
        eprintln!("porter: a word is not UTF-8");
        return ExitCode::from(runner::RC_REFUSED);
    };
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["run", rest @ ..] => {
            let rest: Vec<String> = rest.iter().map(|w| (*w).to_owned()).collect();
            return ExitCode::from(runner::main(&config, &rest, &mut std::io::stdout(), &mut std::io::stderr()));
        }
        ["--version"] => Ok(vec![format!("porter {} (built from {})", env!("CARGO_PKG_VERSION"), env!("BUILT_FROM"))]),
        ["serve"] => commands::serve(&config).map(|()| Vec::new()),
        ["check"] => commands::check(&config),
        ["setup"] => commands::setup(&config, false).map(|line| vec![line]),
        ["setup", "--if-due"] => commands::setup(&config, true).map(|line| vec![line]),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(runner::RC_REFUSED);
        }
    };
    match done {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("porter: {}", commands::shown(&e));
            ExitCode::from(runner::RC_UNAVAILABLE)
        }
    }
}
