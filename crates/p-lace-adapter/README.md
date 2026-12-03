# p-lace-adapter

The adapter contract of `place`
([`crates/p-lace/SPEC.md`, section 7](../p-lace/SPEC.md#7-the-adapter-contract))
as a library: the wire format of the four verbs, `describe` read and checked,
an action's parameters against its JSON Schema and its choices from the
register (`Describe::check_params` takes the call), and the answer written by
the text rule. The core of place, its dummy adapter and any other program in Rust
read and write the contract with this one crate. It starts no process and holds
no server code.

An adapter written with it:

```rust,no_run
use p_lace_adapter::{Answer, Call, Verb, read_call};

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let answer = match read_call(&args, std::io::stdin()) {
        Ok(call) => match call.verb() {
            Verb::Describe => todo!("Answer::describe(&describe)"),
            _ => Answer::refused("not built"),
        },
        Err(e) => Answer::failed(&e.to_string()),
    };
    answer.emit()
}
```

`crates/p-lace/src/bin/place-dummy-adapter.rs` is a whole one.

License: MIT OR Apache-2.0.
