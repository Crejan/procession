//! `place`: resources and who holds them. See `p_lace::cli`.

use p_lace::cli::{run, Env};

fn main() {
    let outcome = run(std::env::args_os(), &Env::process());
    print!("{}", outcome.stdout);
    eprint!("{}", outcome.stderr);
    std::process::exit(i32::from(outcome.code));
}
