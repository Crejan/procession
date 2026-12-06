//! A client of `control.sock` for a check by hand on a Mac (`mac/hand-test/control-run.sh`): it sends one command as the
//! program it is signed as and says what came back, in one line. It decides nothing and holds no key.
//!
//!   control-peer send SOCKET NAME [ARGS]    connects itself, sends the command, prints the reply line
//!   control-peer via-nc SOCKET NAME [ARGS]  has Apple's `nc` connect and send, as a child of this program
//!
//! ARGS is a JSON object, `{}` where none is given. The line is the reply as it came, or `dropped` where the connection
//! ended with no reply (pledge drops a peer it does not admit and says nothing to it), or `timeout`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

fn command_line(name: &str, args: &str) -> String {
    format!(r#"{{"schema_version":1,"type":"command","ref":"1","name":"{name}","args":{args}}}"#)
}

fn send(socket: &str, line: &str) -> String {
    let Ok(mut stream) = UnixStream::connect(socket) else { return "dropped".into() };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    if stream.write_all(format!("{line}\n").as_bytes()).is_err() {
        return "dropped".into();
    }
    let mut reply = String::new();
    match BufReader::new(stream).read_line(&mut reply) {
        Ok(0) => "dropped".into(),
        Ok(_) => reply.trim_end().to_owned(),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => "timeout".into(),
        Err(_) => "dropped".into(),
    }
}

fn via_nc(socket: &str, line: &str) -> String {
    let out = Command::new("/bin/sh")
        .args(["-c", r#"printf '%s\n' "$1" | /usr/bin/nc -w 5 -U "$2""#, "sh", line, socket])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(out) if !out.stdout.is_empty() => String::from_utf8_lossy(&out.stdout).trim_end().to_owned(),
        _ => "dropped".into(),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (how, socket, name, extra) = match args.as_slice() {
        [how, socket, name] => (how.as_str(), socket.as_str(), name.as_str(), "{}"),
        [how, socket, name, extra] => (how.as_str(), socket.as_str(), name.as_str(), extra.as_str()),
        _ => {
            eprintln!("usage: control-peer send|via-nc SOCKET NAME [ARGS]");
            return ExitCode::from(2);
        }
    };
    let line = command_line(name, extra);
    println!(
        "{}",
        match how {
            "send" => send(socket, &line),
            "via-nc" => via_nc(socket, &line),
            _ => {
                eprintln!("usage: control-peer send|via-nc SOCKET NAME [ARGS]");
                return ExitCode::from(2);
            }
        }
    );
    ExitCode::SUCCESS
}
