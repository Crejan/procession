//! Shows who pledge takes a process to be, for a check by hand on a Mac (`doc/program-identity-on-a-mac.md`): the
//! chain of a process, link by link with what its code signature says, and the program that names it with what may
//! be answered about it. It decides nothing and holds no key; it is what `pledge serve` reads of a peer, said aloud.
//!
//!   program-identity self                  the chain of this very process
//!   program-identity pid PID              the chain of process PID
//!   program-identity child PROGRAM [ARG]  starts PROGRAM, shows the chain of that child, and ends it
//!
//! One line per link, then `reaches-launchd` and `who`, each as `word key=value ...`; a path is last on its line.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use p_ledge::code_identity::{Chain, Reach, Signing, chain_of};

    fn show(chain: &Chain) {
        for (n, hop) in chain.hops.iter().enumerate() {
            let Some(link) = &hop.link else {
                println!("hop {n} pid={} unreadable", hop.pid);
                continue;
            };
            let (signing, team) = match &link.signing {
                Signing::DeveloperId { team } => ("developer-id", team.as_str()),
                Signing::Apple => ("apple", "-"),
                Signing::AdHoc => ("ad-hoc", "-"),
                Signing::Other => ("other", "-"),
                Signing::Unsigned => ("unsigned", "-"),
            };
            let yes = |flag| if flag { "yes" } else { "no" };
            let letting = if link.letting_in.is_empty() { "-".to_owned() } else { link.letting_in.join(",") };
            println!(
                "hop {n} pid={} signing={signing} team={team} identifier={} hash={} runtime={} valid={} debugged={} \
                 letting-in={letting} path={}",
                hop.pid,
                link.identifier.as_deref().unwrap_or("-"),
                link.hash.as_deref().unwrap_or("-"),
                yes(link.hardened_runtime),
                yes(link.valid),
                yes(link.debugged),
                link.path.as_deref().unwrap_or("-"),
            );
        }
        println!("reaches-launchd {}", if chain.reaches_launchd { "yes" } else { "no" });
        match chain.who() {
            None => println!("who nobody"),
            Some(who) => {
                let reach = match who.reach {
                    Reach::Generally => "generally".to_owned(),
                    Reach::Once(why) => format!("once ({})", why.words()),
                };
                let lower = if who.lower.is_empty() { "-".to_owned() } else { who.lower.join(",") };
                println!("who reach={reach} lower={lower} name={}", who.name);
            }
        }
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["self"] => {
            let pid = i32::try_from(std::process::id()).unwrap_or(0);
            show(&chain_of(pid));
        }
        ["pid", pid] => match pid.parse::<i32>() {
            Ok(pid) => show(&chain_of(pid)),
            Err(_) => {
                eprintln!("program-identity: PID is a number");
                return std::process::ExitCode::from(2);
            }
        },
        ["child", program, rest @ ..] => {
            let mut child = match std::process::Command::new(program).args(rest).spawn() {
                Ok(child) => child,
                Err(e) => {
                    eprintln!("program-identity: cannot start {program}: {e}");
                    return std::process::ExitCode::from(2);
                }
            };
            // The child is a process of the system, which has had to be started before it can be read.
            std::thread::sleep(std::time::Duration::from_millis(300));
            show(&chain_of(i32::try_from(child.id()).unwrap_or(0)));
            let _ = child.kill();
            let _ = child.wait();
        }
        _ => {
            eprintln!("usage: program-identity self | pid PID | child PROGRAM [ARG...]");
            return std::process::ExitCode::from(2);
        }
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("program-identity: reads a Mac's processes; on this system there is nothing it can read");
    std::process::ExitCode::from(2)
}
