//! The text form of the four views for `player`: the record of the route as tables with a header line, then the rest
//! of the record as `name: value` lines. A field that is absent or `null` shows as `-`. Every string of the record is
//! shown as the daemon wrote it when it passes the rule of p-ermit, else escaped by that rule, so no string can end a
//! line or reach the terminal as a control sequence.

use std::fmt::Write;

use serde_json::Value;

/// The isolation sources of `isolation`, in the order of the record.
const ISOLATION: [&str; 5] = ["sysfs_isolated", "isolcpus", "nohz_full", "rcu_nocbs", "irqaffinity"];

/// A string of the record, fit for a terminal: as it is when [`p_ermit::text::check`] passes, else
/// [`p_ermit::text::escape`]d.
#[must_use]
pub fn shown(s: &str) -> String {
    if p_ermit::text::check(s).is_ok() { s.to_owned() } else { p_ermit::text::escape(s).text }
}

/// A value as one cell: `-` for nothing, a fraction with `decimals` places, a list joined by commas.
fn cell(v: &Value, decimals: usize) -> String {
    match v {
        Value::Null => "-".into(),
        Value::String(s) if s.is_empty() => "-".into(),
        Value::String(s) => shown(s),
        Value::Number(n) if n.is_f64() => n.as_f64().map_or_else(|| "-".into(), |f| format!("{f:.decimals$}")),
        Value::Array(items) if items.is_empty() => "-".into(),
        Value::Array(items) => items.iter().map(|i| cell(i, decimals)).collect::<Vec<_>>().join(","),
        other => shown(&other.to_string()),
    }
}

pub(crate) fn plain(v: &Value) -> String {
    cell(v, 1)
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// Columns padded to their widest cell, two spaces apart; the last column is not padded.
fn table(out: &mut String, head: &[String], body: &[Vec<String>]) {
    let mut widths: Vec<usize> = head.iter().map(|h| h.chars().count()).collect();
    for row in body {
        for (w, c) in widths.iter_mut().zip(row) {
            *w = (*w).max(c.chars().count());
        }
    }
    for row in std::iter::once(head).chain(body.iter().map(Vec::as_slice)) {
        let mut line = String::new();
        for (i, (c, w)) in row.iter().zip(&widths).enumerate() {
            if i + 1 == row.len() {
                line.push_str(c);
            } else {
                let _ = write!(line, "{c:<w$}  ");
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
}

fn heads(names: &[&str]) -> Vec<String> {
    names.iter().map(|&n| n.to_owned()).collect()
}

fn isolation(out: &mut String, v: &Value) {
    let sources: Vec<String> = ISOLATION.iter().map(|s| format!("{s} {}", plain(&v[*s]))).collect();
    let _ = writeln!(out, "isolation: {}", sources.join(", "));
}

fn unreadable(out: &mut String, record: &Value) {
    for u in rows(&record["unreadable"]) {
        let _ = writeln!(out, "unreadable: {}: {}", plain(&u["source"]), plain(&u["reason"]));
    }
}

/// `player host`: a row per CPU, the load average, the isolation sources.
#[must_use]
pub fn host(record: &Value) -> String {
    let mut out = String::new();
    let body: Vec<Vec<String>> = rows(&record["cpus"])
        .iter()
        .map(|c| {
            ["cpu", "package", "core", "node", "siblings", "role", "busy_percent", "isolated_by"]
                .iter()
                .map(|k| plain(&c[*k]))
                .collect()
        })
        .collect();
    table(&mut out, &heads(&["CPU", "PKG", "CORE", "NODE", "SIBLINGS", "ROLE", "BUSY%", "ISOLATED_BY"]), &body);
    let l = &record["loadavg"];
    if l.is_object() {
        let _ = writeln!(
            out,
            "load average: {} {} {}, runnable {} of {}",
            cell(&l["one"], 2),
            cell(&l["five"], 2),
            cell(&l["fifteen"], 2),
            plain(&l["runnable"]),
            plain(&l["total"])
        );
    } else {
        out.push_str("load average: -\n");
    }
    isolation(&mut out, &record["isolation"]);
    unreadable(&mut out, record);
    out
}

/// `player threads`: a row per thread, the command line last.
#[must_use]
pub fn threads(record: &Value) -> String {
    let mut out = String::new();
    let keys = [
        "pid",
        "tid",
        "uid",
        "kind",
        "state",
        "policy",
        "priority",
        "nice",
        "last_cpu",
        "allowed",
        "cpu_percent",
        "voluntary_per_s",
        "involuntary_per_s",
        "comm",
        "cmdline",
    ];
    let body: Vec<Vec<String>> =
        rows(&record["threads"]).iter().map(|t| keys.iter().map(|k| plain(&t[*k])).collect()).collect();
    let head = [
        "PID", "TID", "UID", "KIND", "S", "POLICY", "PRIO", "NICE", "CPU", "ALLOWED", "CPU%", "VOL/S", "INVOL/S",
        "COMM", "CMDLINE",
    ];
    table(&mut out, &heads(&head), &body);
    unreadable(&mut out, record);
    out
}

/// `player changes`: a row per change, the oldest first.
#[must_use]
pub fn changes(record: &Value) -> String {
    let mut out = String::new();
    let keys = ["id", "tid", "comm", "knob", "from", "to", "effective"];
    let body: Vec<Vec<String>> =
        rows(&record["changes"]).iter().map(|c| keys.iter().map(|k| plain(&c[*k])).collect()).collect();
    table(&mut out, &heads(&["ID", "TID", "COMM", "KNOB", "FROM", "TO", "NOW"]), &body);
    out
}

/// `player tune`, `player irq` and `player undo`: a line per change done, with the id `undo` takes; for an IRQ, the
/// CPUs the kernel serves it on and what an undo does not restore.
#[must_use]
pub fn done(record: &Value) -> String {
    let mut out = String::new();
    for c in rows(&record["changes"]).iter().chain(std::iter::once(record).filter(|r| r["knob"].is_string())) {
        let value = |v: &Value| match v {
            Value::Object(o) => format!("{} {}", plain(&o["policy"]), plain(&o["priority"])),
            other => plain(other),
        };
        let _ = writeln!(
            out,
            "{}: {} -> {} (now {}); id {}",
            plain(&c["knob"]),
            value(&c["from"]),
            value(&c["to"]),
            value(&c["effective"]),
            plain(&c["call_id"]),
        );
        if c["effective_affinity"].is_string() {
            let _ = writeln!(out, "  the kernel serves it on CPUs {}", plain(&c["effective_affinity"]));
        }
        if c["note"].is_string() {
            let _ = writeln!(out, "  {}", plain(&c["note"]));
        }
    }
    out
}

/// `player ws list`: a row per registered workspace, with the units its directory holds, then whether lingering is on.
#[must_use]
pub fn workspaces(record: &Value) -> String {
    let mut out = String::new();
    let body: Vec<Vec<String>> = rows(&record["workspaces"])
        .iter()
        .map(|w| vec![plain(&w["name"]), rows(&w["units"]).len().to_string(), plain(&w["units_dir"])])
        .collect();
    table(&mut out, &heads(&["WORKSPACE", "UNITS", "DIRECTORY"]), &body);
    for w in rows(&record["workspaces"]).iter().filter(|w| w["problem"].is_object()) {
        let _ = writeln!(
            out,
            "problem: {}: {}: {}",
            plain(&w["name"]),
            plain(&w["problem"]["check"]),
            plain(&w["problem"]["message"])
        );
    }
    lingering(&mut out, record);
    out
}

fn lingering(out: &mut String, record: &Value) {
    let word = if record["lingering"].as_bool() == Some(true) { "on" } else { "off" };
    let _ = writeln!(out, "lingering: {word} (your units outlive your login sessions only where it is on)");
}

/// A time in seconds since the epoch, as `-` or RFC 3339.
fn since(v: &Value) -> String {
    v.as_u64().map_or_else(
        || "-".into(),
        |s| humantime::format_rfc3339_seconds(std::time::UNIX_EPOCH + std::time::Duration::from_secs(s)).to_string(),
    )
}

/// The tuning keys of a unit's file as one cell: `cpus=0-3 fifo/10 nice=-5`, `-` where it sets none.
fn tuning_cell(t: &Value) -> String {
    let mut words = Vec::new();
    if t["affinity"].is_string() {
        words.push(format!("cpus={}", plain(&t["affinity"])));
    }
    match (t["policy"].is_string(), t["priority"].is_number()) {
        (true, true) => words.push(format!("{}/{}", plain(&t["policy"]), plain(&t["priority"]))),
        (true, false) => words.push(plain(&t["policy"])),
        (false, true) => words.push(format!("priority={}", plain(&t["priority"]))),
        (false, false) => {}
    }
    if t["nice"].is_number() {
        words.push(format!("nice={}", plain(&t["nice"])));
    }
    if words.is_empty() { "-".into() } else { words.join(" ") }
}

fn unit_row(u: &Value) -> Vec<String> {
    let state = if u["linked"].as_bool() == Some(true) {
        format!("{} {}", plain(&u["active_state"]), plain(&u["sub_state"]))
    } else if u["link"] == "conflict" {
        format!("conflict with {}", plain(&u["conflicts_with"]))
    } else {
        "not linked".into()
    };
    vec![
        plain(&u["name"]),
        plain(&u["link"]),
        state,
        plain(&u["main_pid"]),
        plain(&u["restarts"]),
        since(&u["active_since"]),
        tuning_cell(&u["tuning"]),
        plain(&u["debug"]),
    ]
}

/// `player status`: a row per unit of a workspace, its link, its state, its main PID, its restarts and since when it
/// is active.
#[must_use]
pub fn units(record: &Value) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "workspace: {} ({})", plain(&record["workspace"]), plain(&record["units_dir"]));
    let body: Vec<Vec<String>> = rows(&record["units"]).iter().map(unit_row).collect();
    table(
        &mut out,
        &heads(&["UNIT", "LINK", "STATE", "PID", "RESTARTS", "ACTIVE SINCE", "FILE TUNING", "DEBUG"]),
        &body,
    );
    lingering(&mut out, record);
    out
}

/// `player start` and the other unit verbs: what was done, and the unit's state now.
#[must_use]
pub fn unit_done(record: &Value) -> String {
    let mut out = String::new();
    for link in rows(&record["links"]) {
        let _ = writeln!(out, "{}", plain(link));
    }
    let state = &record["state"];
    let _ = writeln!(
        out,
        "{} {} ({}): {}",
        plain(&record["verb"]),
        plain(&record["unit"]),
        plain(&record["workspace"]),
        unit_row(state)[1..6].join("  ")
    );
    out
}

/// `player tune UNIT`: the file's keys before and after, and a line per thread change done.
#[must_use]
pub fn unit_tuned(record: &Value) -> String {
    let mut out = String::new();
    let file = &record["file"];
    let _ = writeln!(
        out,
        "{} ({}): file {}: {} -> {}",
        plain(&record["unit"]),
        plain(&record["workspace"]),
        if file["written"].as_bool() == Some(true) { "written" } else { "unchanged" },
        tuning_cell(&file["before"]),
        tuning_cell(&file["after"])
    );
    if file["written"].as_bool() == Some(true) {
        let _ = writeln!(
            out,
            "  {} ({}); a restart starts the unit as the file says",
            plain(&file["path"]),
            if file["reloaded"].as_bool() == Some(true) { "manager reloaded" } else { "manager not reloaded" }
        );
    }
    let _ = writeln!(
        out,
        "{}: {} of its threads carried the previous setting",
        if record["running"].as_bool() == Some(true) { "running" } else { "not running" },
        plain(&record["threads"])
    );
    out.push_str(&done(record));
    out
}

/// `player debug UNIT PRESET` and `--clear`.
#[must_use]
pub fn unit_debug(record: &Value) -> String {
    if record["wrapper"].is_null() {
        let word = if record["removed"].as_bool() == Some(true) { "removed" } else { "there was none" };
        return format!("debug wrapper: {word}\n");
    }
    let mut out = format!(
        "debug wrapper {} written to {}; it takes effect {}\n",
        plain(&record["wrapper"]),
        plain(&record["dropin"]),
        plain(&record["takes_effect"])
    );
    if record["tool_found"].as_bool() != Some(true) {
        let _ =
            writeln!(out, "warning: {} is not there; the unit will not start with the wrapper", plain(&record["tool"]));
    }
    out
}

/// `player logs`: a line per entry, with its time and priority.
#[must_use]
pub fn logs(record: &Value) -> String {
    let mut out = String::new();
    for e in rows(&record["entries"]) {
        let _ = writeln!(out, "{} {} {}", since(&e["time"]), plain(&e["priority"]), plain(&e["message"]));
    }
    out
}

/// `player linger`.
#[must_use]
pub fn linger_done(record: &Value) -> String {
    format!(
        "{} (uid {}): lingering is {}\n",
        plain(&record["login"]),
        plain(&record["uid"]),
        if record["lingering"].as_bool() == Some(true) { "on" } else { "off" }
    )
}

/// The sum of a row's `per_s`, `-` in a first reading.
fn rate(row: &Value) -> String {
    row["per_s"]
        .as_array()
        .map_or_else(|| "-".into(), |r| format!("{:.1}", r.iter().filter_map(Value::as_f64).sum::<f64>()))
}

fn counts(row: &Value, columns: usize) -> Vec<String> {
    let c = rows(&row["counts"]);
    (0..columns).map(|i| c.get(i).map_or_else(|| "-".into(), plain)).collect()
}

/// `player irqs`: a row per IRQ, with its count since boot per CPU and its rate over all CPUs, then the rows without a
/// number (`LOC` and the inter-processor interrupts).
#[must_use]
pub fn irqs(record: &Value) -> String {
    let mut out = String::new();
    let cpus: Vec<String> = rows(&record["cpus"]).iter().map(|c| format!("CPU{}", plain(c))).collect();
    let mut head = heads(&["IRQ", "CHIP", "AFFINITY", "EFFECTIVE", "THREAD", "POLICY", "PRIO", "TOTAL", "RATE/S"]);
    head.extend(cpus.iter().cloned());
    head.extend(heads(&["NAME", "DEVICES"]));
    let body: Vec<Vec<String>> = rows(&record["irqs"])
        .iter()
        .map(|r| {
            let t = &r["thread"];
            let mut row: Vec<String> = [&r["irq"], &r["chip"], &r["affinity"], &r["effective"]].map(plain).into();
            row.extend([&t["tid"], &t["policy"], &t["priority"], &r["total"]].map(plain));
            row.push(rate(r));
            row.extend(counts(r, cpus.len()));
            row.extend([plain(&r["name"]), plain(&r["devices"])]);
            row
        })
        .collect();
    table(&mut out, &head, &body);
    out.push('\n');
    let mut head = heads(&["ID", "TOTAL", "RATE/S"]);
    head.extend(cpus.iter().cloned());
    head.push("NAME".into());
    let body: Vec<Vec<String>> = rows(&record["named"])
        .iter()
        .map(|r| {
            let total: u64 = rows(&r["counts"]).iter().filter_map(Value::as_u64).sum();
            let mut row = vec![plain(&r["id"]), total.to_string(), rate(r)];
            row.extend(counts(r, cpus.len()));
            row.push(plain(&r["name"]));
            row
        })
        .collect();
    table(&mut out, &head, &body);
    unreadable(&mut out, record);
    out
}

/// `player kernel`: a row per parameter of the command line, then isolation, RT throttling and irqbalance.
#[must_use]
pub fn kernel(record: &Value) -> String {
    let mut out = String::new();
    let body: Vec<Vec<String>> = rows(&record["parameters"])
        .iter()
        .map(|p| ["param", "value", "description"].iter().map(|k| plain(&p[*k])).collect())
        .collect();
    table(&mut out, &heads(&["PARAM", "VALUE", "DESCRIPTION"]), &body);
    isolation(&mut out, &record["isolation"]);
    let rt = &record["rt_throttling"];
    let throttling = match rt["runtime_us"].as_i64() {
        Some(-1) => "no limit".to_owned(),
        Some(runtime) => format!("{runtime} us of every {} us", plain(&rt["period_us"])),
        None => "-".to_owned(),
    };
    let _ = writeln!(out, "rt throttling: {throttling}");
    let irqbalance = match record["irqbalance"]["running"].as_bool() {
        Some(true) => format!("running, pids {}", plain(&record["irqbalance"]["pids"])),
        Some(false) => "not running".to_owned(),
        None => "-".to_owned(),
    };
    let _ = writeln!(out, "irqbalance: {irqbalance}");
    unreadable(&mut out, record);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raw_control_character_from_the_daemon_cannot_break_a_line() {
        let record = serde_json::json!({
            "threads": [{ "tid": 1, "comm": "a\nb\u{1b}[2J\u{202e}c", "cmdline": "x\ry" }],
            "unreadable": [{ "source": "p\nq", "reason": "r" }],
        });
        let out = threads(&record);
        assert_eq!(out.lines().count(), 3, "{out}");
        p_ermit::probe::assert_clean_in("the table", &out.replace('\n', ""));
        assert!(out.contains("a\\u{a}b\\u{1b}[2J\\u{202e}c") && out.contains("x\\u{d}y"), "{out}");
    }
}
