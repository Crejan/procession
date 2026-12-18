//! `preserve`: the command line of p-reserve.
//!
//! The verbs are declared in [`VERBS`]; `health`, the verbs that read a repository, `run`, `reprovision`, `prune`, `adopt`,
//! `check`, `verify` and `serve` are implemented, the rest are not yet. What each will do is in `SPEC.md`.

// takes a repository over by its engine
#[cfg(feature = "engine-rustic")]
mod adopt;
mod choices;
mod config;
#[cfg(test)]
mod guard;
mod health;
mod instances;
mod maintain;
mod owner;
mod repo;
mod serve;
mod site;
#[cfg(all(test, feature = "engine-tests"))]
mod site_tests;
mod write;

use std::process::ExitCode;

/// One verb of the command line.
struct Verb {
    name: &'static str,
    summary: &'static str,
    implemented: bool,
}

const VERBS: &[Verb] = &[
    Verb {
        name: "serve",
        summary: "run the daemon: the socket the other front ends use, its jobs and open repositories",
        implemented: true,
    },
    Verb { name: "run", summary: "back up the declared sources now", implemented: repo::HAS_ENGINE },
    Verb { name: "status", summary: "what is running, and what ran last", implemented: false },
    Verb {
        name: "health",
        summary: "the freshness of every source; exit code 0 ok, 1 warnings, 2 critical",
        implemented: true,
    },
    Verb { name: "snapshots", summary: "list the snapshots of a target", implemented: repo::HAS_ENGINE },
    Verb { name: "ls", summary: "list a directory of a snapshot", implemented: repo::HAS_ENGINE },
    Verb { name: "restore", summary: "restore a file or a directory of a snapshot", implemented: repo::HAS_ENGINE },
    Verb { name: "prune", summary: "forget by the retention policy, then prune", implemented: repo::HAS_ENGINE },
    Verb { name: "check", summary: "verify the repository", implemented: repo::HAS_ENGINE },
    Verb { name: "verify", summary: "restore a sample or a dump and test it", implemented: repo::HAS_ENGINE },
    Verb {
        name: "reprovision",
        summary: "make a repository only when it is proven absent, and restore or bootstrap a fresh dump source",
        implemented: repo::HAS_ENGINE,
    },
    Verb {
        name: "target-from-site",
        summary: "on a Mac: take the site's backup target; its repository password is made and shown once",
        implemented: cfg!(target_os = "macos"),
    },
    Verb {
        name: "adopt",
        summary: "on a Mac: take over an existing repository by adding preserve's own key; --retire deletes the old key",
        implemented: repo::HAS_ENGINE && cfg!(target_os = "macos"),
    },
];

const SCHEMA_VERSION: u32 = 1;

fn usage() -> String {
    let mut text = String::from("usage: preserve <verb> [args]\n       preserve catalog [--format json]\n\nverbs:\n");
    for verb in VERBS {
        text.push_str(&format!("  {:<16} {}\n", verb.name, verb.summary));
    }
    text
}

/// The verb table as one JSON object. Names and summaries are plain ASCII
/// without quotes or backslashes, so they need no escaping.
fn catalog_json() -> String {
    let verbs: Vec<String> = VERBS
        .iter()
        .map(|verb| {
            format!(
                "{{\"name\":\"{}\",\"summary\":\"{}\",\"implemented\":{}}}",
                verb.name, verb.summary, verb.implemented
            )
        })
        .collect();
    format!("{{\"schema_version\":{SCHEMA_VERSION},\"type\":\"catalog\",\"verbs\":[{}]}}", verbs.join(","))
}

fn run_repo(verb: repo::Verb, args: &[&str]) -> ExitCode {
    ExitCode::from(repo::run(verb, args, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
}

fn run_write(verb: write::Verb, args: &[&str]) -> ExitCode {
    ExitCode::from(write::run(verb, args, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
}

fn run_maintain(verb: maintain::Verb, args: &[&str]) -> ExitCode {
    ExitCode::from(maintain::run(verb, args, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["help"] | ["--help"] | ["-h"] => {
            print!("{}", usage());
            ExitCode::SUCCESS
        }
        ["--version"] | ["-V"] => {
            println!("preserve {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["catalog"] => {
            print!("{}", usage());
            ExitCode::SUCCESS
        }
        ["catalog", "--format", "json"] => {
            println!("{}", catalog_json());
            ExitCode::SUCCESS
        }
        ["health", rest @ ..] => {
            ExitCode::from(health::run(rest, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
        }
        ["snapshots", rest @ ..] => run_repo(repo::Verb::Snapshots, rest),
        ["ls", rest @ ..] => run_repo(repo::Verb::Ls, rest),
        ["restore", rest @ ..] => run_repo(repo::Verb::Restore, rest),
        ["run", rest @ ..] => run_write(write::Verb::Run, rest),
        ["reprovision", rest @ ..] => run_write(write::Verb::Reprovision, rest),
        ["prune", rest @ ..] => run_maintain(maintain::Verb::Prune, rest),
        ["check", rest @ ..] => run_maintain(maintain::Verb::Check, rest),
        ["verify", rest @ ..] => run_maintain(maintain::Verb::Verify, rest),
        // started by a run under a deadline; not a verb of the catalogue
        ["__store", rest @ ..] => {
            ExitCode::from(write::store_child(rest, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
        }
        ["serve", rest @ ..] => ExitCode::from(serve::run(rest)),
        ["target-from-site", rest @ ..] => ExitCode::from(site::run(
            rest,
            &site::Targets::of_this_system(),
            &mut std::io::stdout().lock(),
            &mut std::io::stderr().lock(),
        )),
        #[cfg(feature = "engine-rustic")]
        ["adopt", rest @ ..] => {
            ExitCode::from(adopt::run(rest, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
        }
        [verb, ..] if VERBS.iter().any(|known| known.name == *verb) => {
            eprintln!("preserve {verb}: not implemented yet");
            ExitCode::from(health::EXIT_USAGE)
        }
        [other, ..] => {
            eprintln!("preserve: unknown verb '{}'\n\n{}", p_reserve_core::text::shown(other), usage());
            ExitCode::from(health::EXIT_USAGE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_names_every_verb_and_carries_the_schema_version() {
        let json = catalog_json();
        assert!(json.starts_with("{\"schema_version\":1,"));
        for verb in VERBS {
            assert!(json.contains(&format!("\"name\":\"{}\"", verb.name)), "{}", verb.name);
        }
    }
}
