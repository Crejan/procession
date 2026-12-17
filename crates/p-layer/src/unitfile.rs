//! What the unit helper reads and writes in text: the four tuning keys of a unit file, the `ExecStart=` it wraps, and
//! the debug drop-in. No file is opened here; [`crate::units`] reads and writes, as the person.
//!
//! A unit file is read as systemd does for these keys: a key of a `[Service]` section, the last assignment wins, an
//! empty one resets, a line that ends in a backslash goes on in the next. Drop-ins are not read: a value that only a
//! drop-in sets is not seen.

use serde::{Deserialize, Serialize};

/// The tuning keys of a unit file, as text: `None` where the file does not set the key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tuning {
    /// `CPUAffinity=`.
    pub affinity: Option<String>,
    /// `CPUSchedulingPolicy=`.
    pub policy: Option<String>,
    /// `CPUSchedulingPriority=`.
    pub priority: Option<u8>,
    /// `Nice=`.
    pub nice: Option<i32>,
}

const KEYS: [&str; 4] = ["CPUAffinity", "CPUSchedulingPolicy", "CPUSchedulingPriority", "Nice"];

/// A line of a unit file, with the lines it goes on in.
struct Logical {
    /// Index of the first physical line.
    first: usize,
    /// Index after the last physical line.
    end: usize,
    /// The text, continuation lines joined by one space.
    text: String,
}

fn logical_lines(text: &str) -> Vec<Logical> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let first = at;
        let mut joined = String::new();
        loop {
            let line = lines[at];
            at += 1;
            if let Some(cut) = line.strip_suffix('\\')
                && at < lines.len()
            {
                joined.push_str(cut);
                joined.push(' ');
                continue;
            }
            joined.push_str(line);
            break;
        }
        out.push(Logical { first, end: at, text: joined });
    }
    out
}

/// For each logical line, its `key` and `value` where it is an assignment of a `[Service]` section.
fn assignments(lines: &[Logical]) -> Vec<Option<(String, String)>> {
    let mut in_service = false;
    let mut out = Vec::new();
    for line in lines {
        let t = line.text.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_service = t == "[Service]";
            out.push(None);
            continue;
        }
        let pair = (in_service && !t.starts_with(['#', ';']))
            .then(|| t.split_once('='))
            .flatten()
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()));
        out.push(pair);
    }
    out
}

/// The tuning keys `text` sets.
///
/// # Errors
/// What is wrong with a value: a priority or a nice that is not a number in range.
pub fn read_tuning(text: &str) -> Result<Tuning, String> {
    let lines = logical_lines(text);
    let mut tuning = Tuning::default();
    for pair in assignments(&lines) {
        let Some((key, value)) = pair else { continue };
        let value = (!value.is_empty()).then_some(value);
        match key.as_str() {
            "CPUAffinity" => tuning.affinity = value,
            "CPUSchedulingPolicy" => tuning.policy = value,
            "CPUSchedulingPriority" => {
                tuning.priority = match value {
                    None => None,
                    Some(v) => {
                        Some(v.parse().map_err(|_| format!("CPUSchedulingPriority={v} is not a number 0 to 99"))?)
                    }
                }
            }
            "Nice" => {
                tuning.nice = match value {
                    None => None,
                    Some(v) => Some(v.parse().map_err(|_| format!("Nice={v} is not a number"))?),
                }
            }
            _ => {}
        }
    }
    Ok(tuning)
}

fn text_of(tuning: &Tuning, key: &str) -> Option<String> {
    match key {
        "CPUAffinity" => tuning.affinity.clone(),
        "CPUSchedulingPolicy" => tuning.policy.clone(),
        "CPUSchedulingPriority" => tuning.priority.map(|p| p.to_string()),
        _ => tuning.nice.map(|n| n.to_string()),
    }
}

/// `text` with the keys in which `to` differs from `from` set (or, where `to` has none, taken out); the rest of the
/// file, its comments and its order are as they were. A key that is not in the file is added at the end of the last
/// `[Service]` section.
///
/// # Errors
/// There is no `[Service]` section to add to.
pub fn write_tuning(text: &str, from: &Tuning, to: &Tuning) -> Result<String, String> {
    let lines = logical_lines(text);
    let all = assignments(&lines);
    let physical: Vec<&str> = text.lines().collect();
    let mut replaced: Vec<Option<String>> = physical.iter().map(|l| Some((*l).to_owned())).collect();
    let mut added: Vec<String> = Vec::new();
    for key in KEYS {
        let wanted = text_of(to, key);
        if wanted == text_of(from, key) {
            continue;
        }
        let at: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, pair)| pair.as_ref().is_some_and(|(k, _)| k == key))
            .map(|(i, _)| i)
            .collect();
        match (&wanted, at.split_last()) {
            (Some(value), Some((last, rest))) => {
                for i in rest.iter().chain([last]) {
                    replaced[lines[*i].first..lines[*i].end].fill(None);
                }
                replaced[lines[*last].first] = Some(format!("{key}={value}"));
            }
            (Some(value), None) => added.push(format!("{key}={value}")),
            (None, _) => {
                for i in at {
                    replaced[lines[i].first..lines[i].end].fill(None);
                }
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    if !added.is_empty() {
        // After the last line of the last `[Service]` section that is not blank.
        let header =
            lines.iter().rposition(|l| l.text.trim() == "[Service]").ok_or("the unit file has no [Service] section")?;
        let next = lines[header + 1..]
            .iter()
            .position(|l| {
                let t = l.text.trim();
                t.starts_with('[') && t.ends_with(']')
            })
            .map_or(lines.len(), |p| header + 1 + p);
        let last = (header..next).rev().find(|i| !lines[*i].text.trim().is_empty() || *i == header).unwrap_or(header);
        let after = lines[last].end;
        for (i, line) in replaced.iter().enumerate() {
            if i == after {
                out.extend(added.iter().cloned());
            }
            if let Some(line) = line {
                out.push(line.clone());
            }
        }
        if after >= replaced.len() {
            out.extend(added.iter().cloned());
        }
    } else {
        out.extend(replaced.into_iter().flatten());
    }
    let mut written = out.join("\n");
    written.push('\n');
    Ok(written)
}

/// The command of the one `ExecStart=` of the `[Service]` section, as `(prefix, command line)`: the prefix is what
/// stands before the path (`-`, `:`), and the line is the rest, as the file has it.
///
/// # Errors
/// There is no `ExecStart=`, or more than one (a `Type=oneshot` unit), or one with a prefix other than `-` and `:`
/// (`@`, `+`, `!` change how the first word is run, which a wrapper in front would change).
pub fn exec_start(text: &str) -> Result<(String, String), String> {
    let lines = logical_lines(text);
    let mut found: Vec<String> = Vec::new();
    for pair in assignments(&lines) {
        let Some((key, value)) = pair else { continue };
        if key == "ExecStart" {
            if value.is_empty() {
                found.clear();
            } else {
                found.push(value);
            }
        }
    }
    let [one] = found.as_slice() else {
        return Err(if found.is_empty() {
            "the unit has no ExecStart= to wrap".into()
        } else {
            "the unit has more than one ExecStart=; a wrapper is for a unit with one".into()
        });
    };
    let prefix: String = one.chars().take_while(|c| "@-:+!".contains(*c)).collect();
    if prefix.chars().any(|c| !"-:".contains(c)) {
        return Err(format!("ExecStart=\"{prefix}...\": a prefix other than - and : would change under a wrapper"));
    }
    Ok((prefix.clone(), one[prefix.len()..].trim_start().to_owned()))
}

/// A debug wrapper: an id, and the command that goes in front of the unit's own (`{out}` is the output file).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wrapper {
    pub id: String,
    pub command: String,
}

/// The wrappers the program offers.
pub const PRESETS: [(&str, &str); 5] = [
    ("strace", "/usr/bin/strace -f -tt -o {out} --"),
    ("ltrace", "/usr/bin/ltrace -f -o {out} --"),
    ("valgrind", "/usr/bin/valgrind --log-file={out}"),
    ("perf-record", "/usr/bin/perf record -g -o {out}"),
    ("heaptrack", "/usr/bin/heaptrack -o {out}"),
];

/// Why a name that was a preset once is none now, for the refusal of a set; `None` for any other name.
#[must_use]
pub fn removed_preset_reason(id: &str) -> Option<&'static str> {
    (id == "gdbserver").then_some(
        "gdbserver is no built-in wrapper: its loopback port is open to every account of the host; \
         a site whose hosts have one trusted account each adds it as its own debug_wrapper",
    )
}

/// The first line of a drop-in `player` wrote: it is how `status` knows which wrapper is on.
pub const MARK: &str = "# p-layer-debug: ";

/// The drop-in that puts `wrapper` in front of `unit`'s command.
#[must_use]
pub fn drop_in(unit: &str, wrapper: &Wrapper, prefix: &str, command: &str) -> String {
    let out = format!("%t/p-layer/{unit}.{}", wrapper.id);
    let wrapped = wrapper.command.replace("{out}", &out);
    format!(
        "{MARK}{id}\n# Written by `player debug`; `player debug {unit} --clear` takes it away. It takes effect at the next start.\n\
         [Service]\nRuntimeDirectory=p-layer\nRuntimeDirectoryPreserve=yes\nExecStart=\nExecStart={prefix}{wrapped} {command}\n",
        id = wrapper.id
    )
}

/// The wrapper id a drop-in names, if it is one `player` wrote.
#[must_use]
pub fn wrapper_of(drop_in: &str) -> Option<String> {
    drop_in.lines().next()?.strip_prefix(MARK).map(|id| id.trim().to_owned())
}

/// Whether `id` is fit to name a wrapper: letters, digits, `_` and `-`, at most 32.
#[must_use]
pub fn valid_wrapper_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The path of the executable a wrapper command starts with.
#[must_use]
pub fn tool_of(command: &str) -> &str {
    command.split_whitespace().next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::PRESETS;

    #[test]
    fn no_built_in_debug_preset_opens_a_listener() {
        for (id, command) in PRESETS {
            let listens = command.split(' ').any(|word| {
                let host = word.contains(':') || word.contains("localhost");
                let address = word.split('.').count() == 4
                    && word.split('.').all(|n| n.chars().next().is_some_and(|c| c.is_ascii_digit()));
                host || address
            });
            assert!(!listens, "the preset {id} names a listening address or a port: {command}");
        }
    }
}
