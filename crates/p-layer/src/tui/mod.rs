//! The state of `player tui`: what the screen shows, which key does what, and the one rule that matters: **a change
//! leaves this module only as [`Effect::Send`], and that comes out of exactly one place, the confirmation screen:
//! `Enter` sends what a change can undo; what it cannot undo needs a second key, `y`, after `Enter`.** The screen of the confirmation is built from the request itself (its method, its path and its
//! body are the last line of it), so what the person confirms is what is sent. While a form, a confirmation or an
//! answer is on the screen the views stand still, so that the act does not change under the person's eyes.
//!
//! No input or output happens here; [`term`] reads the keys, asks the daemon and draws the lines this module gives.
//! The requests are the ones the CLI sends, on the same routes, and the daemon decides (the TUI runs as the person, so
//! the daemon reads the person from the socket as it does for the CLI).

pub mod term;

use std::fmt::Write as _;

use serde_json::Value;

use crate::table::{self, plain};

/// A key, after the terminal's byte sequences are read.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Tab,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    /// Control-C: leaves from every screen.
    Interrupt,
}

/// What the program has to do after a key.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    None,
    Quit,
    /// Ask the daemon for the views again.
    Refresh,
    /// Send this request, and give its answer to [`App::answered`].
    Send(Act),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Tab {
    Host,
    Threads,
    Irqs,
    Kernel,
    Units,
    Changes,
    /// The journal of the unit the Units tab had selected; reached with `l`, left with `Esc`.
    Logs,
}

const TABS: [(Tab, &str); 6] = [
    (Tab::Host, "Host"),
    (Tab::Threads, "Threads"),
    (Tab::Irqs, "IRQs"),
    (Tab::Kernel, "Kernel"),
    (Tab::Units, "Units"),
    (Tab::Changes, "Changes"),
];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Method {
    Post,
    Delete,
}

/// How the daemon's answer to an act is shown (the CLI's text for it).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Done,
    UnitDone,
    UnitTuned,
    UnitDebug,
}

impl Shape {
    fn text(self, record: &Value) -> String {
        match self {
            Shape::Done => table::done(record),
            Shape::UnitDone => table::unit_done(record),
            Shape::UnitTuned => table::unit_tuned(record),
            Shape::UnitDebug => table::unit_debug(record),
        }
    }
}

/// A change, as it will be sent: the request of the CLI, and what the person is shown about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    pub method: Method,
    pub path: String,
    /// JSON, or empty.
    pub body: String,
    pub shape: Shape,
    /// What it does, in words, from the rows on the screen.
    pub what: Vec<String>,
    /// True for what a Change cannot undo (a unit's start, stop, restart, enable with replace, a debug wrapper): `Enter`
    /// alone does not send it, a second key does (T1, answer b).
    pub second_key: bool,
}

impl Act {
    /// The request as the last line of the confirmation.
    #[must_use]
    pub fn request_line(&self) -> String {
        let method = match self.method {
            Method::Post => "POST",
            Method::Delete => "DELETE",
        };
        if self.body.is_empty() {
            format!("{method} {}", self.path)
        } else {
            format!("{method} {} {}", self.path, self.body)
        }
    }
}

/// The row an act is about.
#[derive(Clone, Debug)]
enum Target {
    Thread(Value),
    Irq(Value),
    Unit { ws: String, row: Value },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum FormKind {
    ThreadTune,
    IrqTune,
    UnitTune,
    UnitDebug,
    Filter,
}

#[derive(Clone, Debug)]
struct Form {
    kind: FormKind,
    target: Option<Target>,
    title: String,
    labels: Vec<&'static str>,
    values: Vec<String>,
    at: usize,
    error: String,
}

#[derive(Clone, Debug)]
enum Mode {
    Browse,
    Form(Form),
    /// The act on the screen; the flag is true once `Enter` was pressed on an act that needs the second key.
    Confirm(Act, bool),
    /// The request is out; its answer fills this (see [`App::answered`]).
    Waiting,
    Result(Vec<String>),
}

/// Which screen of a change the person is at, for the key loop: a key that moves from one stage to another is the last
/// key of its read (see [`term::apply_keys`]), because the next key is meant for the screen that is drawn after it.
/// Moving about the same list or typing in the same form is no move.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Browse,
    Form,
    /// The confirmation; the flag is true once its `Enter` asked for the second key.
    Confirm(bool),
    Waiting,
    Result,
}

/// The journal of a unit, as far as read.
#[derive(Default)]
struct Journal {
    ws: String,
    unit: String,
    cursor: Option<String>,
    lines: Vec<String>,
}

const JOURNAL_LINES: usize = 5000;
const HSCROLL: usize = 8;

/// The whole state of the screen.
pub struct App {
    tab: Tab,
    host: Option<Value>,
    threads: Option<Value>,
    irqs: Option<Value>,
    kernel: Option<Value>,
    changes: Option<Value>,
    /// One record per workspace.
    units: Vec<Value>,
    journal: Journal,
    /// The threads filter (`text=`).
    filter: String,
    selected: usize,
    top: usize,
    left: usize,
    mode: Mode,
    /// One line: what is wrong with the last reading, or what a key could not do.
    note: String,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// A form's value as a filled-in option.
fn given(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() { None } else { Some(s.to_owned()) }
}

fn name_of(row: &Value) -> String {
    plain(&row["name"])
}

impl App {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tab: Tab::Host,
            host: None,
            threads: None,
            irqs: None,
            kernel: None,
            changes: None,
            units: Vec::new(),
            journal: Journal::default(),
            filter: String::new(),
            selected: 0,
            top: 0,
            left: 0,
            mode: Mode::Browse,
            note: String::new(),
        }
    }

    // What `term` needs to ask for.

    #[must_use]
    pub fn tab(&self) -> Tab {
        self.tab
    }

    #[must_use]
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Whether the views are read again: not while a form, a confirmation or an answer is on the screen.
    #[must_use]
    pub fn live(&self) -> bool {
        matches!(self.mode, Mode::Browse)
    }

    /// The unit of the journal tab and where its reading stands.
    #[must_use]
    pub fn journal(&self) -> (&str, &str, Option<&str>) {
        (&self.journal.ws, &self.journal.unit, self.journal.cursor.as_deref())
    }

    // What `term` gives back.

    /// A reading of a view; an error is shown as the note.
    pub fn feed(&mut self, tab: Tab, answer: Result<Value, String>) {
        match answer {
            Ok(record) => {
                self.note.clear();
                match tab {
                    Tab::Host => self.host = Some(record),
                    Tab::Threads => self.threads = Some(record),
                    Tab::Irqs => self.irqs = Some(record),
                    Tab::Kernel => self.kernel = Some(record),
                    Tab::Changes => self.changes = Some(record),
                    Tab::Units | Tab::Logs => {}
                }
            }
            Err(why) => self.note = why,
        }
    }

    /// The caller's changes, read on every tick whatever the tab, so that `u` knows what it reverts; an error here does
    /// not hide a note about the view.
    pub fn feed_changes(&mut self, answer: Result<Value, String>) {
        if let Ok(record) = answer {
            self.changes = Some(record);
        }
    }

    /// The units, a record per workspace.
    pub fn feed_units(&mut self, answer: Result<Vec<Value>, String>) {
        match answer {
            Ok(records) => {
                self.note.clear();
                self.units = records;
            }
            Err(why) => self.note = why,
        }
    }

    /// A page of the journal.
    pub fn feed_journal(&mut self, answer: Result<Value, String>) {
        match answer {
            Ok(record) => {
                self.note.clear();
                self.journal.lines.extend(table::logs(&record).lines().map(str::to_owned));
                let over = self.journal.lines.len().saturating_sub(JOURNAL_LINES);
                self.journal.lines.drain(..over);
                if let Some(next) = record["cursor"].as_str() {
                    self.journal.cursor = Some(next.to_owned());
                }
            }
            Err(why) => self.note = why,
        }
    }

    /// The daemon's answer to the act that was sent (or why there is none): the screen shows it until a key.
    pub fn answered(&mut self, lines: Vec<String>) {
        self.mode = Mode::Result(lines);
    }

    // Rows.

    fn rows(&self) -> Vec<Target> {
        let array = |record: &Option<Value>, member: &str| -> Vec<Value> {
            record.as_ref().and_then(|r| r[member].as_array().cloned()).unwrap_or_default()
        };
        match self.tab {
            Tab::Threads => array(&self.threads, "threads").into_iter().map(Target::Thread).collect(),
            Tab::Irqs => array(&self.irqs, "irqs").into_iter().map(Target::Irq).collect(),
            Tab::Units => self
                .units
                .iter()
                .flat_map(|ws| {
                    let name = plain(&ws["workspace"]);
                    ws["units"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(move |row| Target::Unit { ws: name.clone(), row })
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn selection(&self) -> Option<Target> {
        self.rows().into_iter().nth(self.selected)
    }

    /// The text of the tab and the line of the selected row in it.
    fn body(&self) -> (Vec<String>, Option<usize>) {
        let lines = |text: String| text.lines().map(str::to_owned).collect::<Vec<_>>();
        let none = || vec!["waiting for the daemon".to_owned()];
        let record = |r: &Option<Value>, text: fn(&Value) -> String| r.as_ref().map_or_else(none, |r| lines(text(r)));
        match self.tab {
            Tab::Host => (record(&self.host, table::host), None),
            Tab::Kernel => (record(&self.kernel, table::kernel), None),
            Tab::Changes => (record(&self.changes, table::changes), None),
            Tab::Threads => (record(&self.threads, table::threads), Some(self.selected + 1)),
            Tab::Irqs => (record(&self.irqs, table::irqs), Some(self.selected + 1)),
            Tab::Units => {
                if self.units.is_empty() {
                    return (
                        vec![
                            "no workspace is registered (`player ws add <dir>`), or the daemon has not answered".into(),
                        ],
                        None,
                    );
                }
                let mut out = Vec::new();
                let mut before = 0;
                let mut at = None;
                for ws in &self.units {
                    let n = ws["units"].as_array().map_or(0, Vec::len);
                    if (before..before + n).contains(&self.selected) {
                        // The block starts with the workspace's line and the header.
                        at = Some(out.len() + 2 + self.selected - before);
                    }
                    before += n;
                    out.extend(lines(table::units(ws)));
                    out.push(String::new());
                }
                (out, at)
            }
            Tab::Logs => (self.journal.lines.clone(), None),
        }
    }

    // Keys.

    /// The screen of a change that is shown now.
    #[must_use]
    pub fn stage(&self) -> Stage {
        match &self.mode {
            Mode::Browse => Stage::Browse,
            Mode::Form(_) => Stage::Form,
            Mode::Confirm(_, asked) => Stage::Confirm(*asked),
            Mode::Waiting => Stage::Waiting,
            Mode::Result(_) => Stage::Result,
        }
    }

    /// One key.
    pub fn key(&mut self, key: Key) -> Effect {
        if key == Key::Interrupt {
            return Effect::Quit;
        }
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Browse => self.browse(key),
            Mode::Form(form) => self.form(form, key),
            Mode::Confirm(act, asked) => self.confirm(act, asked, key),
            Mode::Waiting => {
                self.mode = Mode::Waiting;
                Effect::None
            }
            Mode::Result(_) => Effect::Refresh,
        }
    }

    /// T1, answer b: `Enter` applies, `Esc` leaves. An act a Change cannot undo needs a second key, `y`, after `Enter`.
    /// Any other key does nothing, and the note says so. The only way out of this module for a change.
    fn confirm(&mut self, act: Act, asked: bool, key: Key) -> Effect {
        match (key, asked) {
            (Key::Esc, _) => {
                self.note = "cancelled: nothing was sent".into();
                Effect::None
            }
            (Key::Enter, false) if !act.second_key => {
                self.note.clear();
                self.mode = Mode::Waiting;
                Effect::Send(act)
            }
            (Key::Enter, false) => {
                self.mode = Mode::Confirm(act, true);
                Effect::None
            }
            (Key::Char('y'), true) => {
                self.note.clear();
                self.mode = Mode::Waiting;
                Effect::Send(act)
            }
            _ => {
                self.note = if asked {
                    "nothing sent: y sends it, Esc leaves; no other key does anything"
                } else {
                    "nothing sent: Enter applies, Esc leaves; no other key does anything"
                }
                .into();
                self.mode = Mode::Confirm(act, asked);
                Effect::None
            }
        }
    }

    fn go(&mut self, tab: Tab) -> Effect {
        self.tab = tab;
        self.selected = 0;
        self.top = 0;
        self.left = 0;
        self.note.clear();
        Effect::Refresh
    }

    fn browse(&mut self, key: Key) -> Effect {
        let count = self.rows().len();
        let last = count.saturating_sub(1);
        match key {
            Key::Char('q') => return Effect::Quit,
            Key::Char(c @ '1'..='6') => return self.go(TABS[c as usize - '1' as usize].0),
            Key::Tab => {
                let at = TABS.iter().position(|(t, _)| *t == self.tab).map_or(0, |i| i + 1);
                return self.go(TABS[at % TABS.len()].0);
            }
            Key::Up | Key::Char('k') => self.selected = self.selected.saturating_sub(1),
            Key::Down | Key::Char('j') => self.selected = (self.selected + 1).min(last),
            Key::PageUp => self.selected = self.selected.saturating_sub(10),
            Key::PageDown => self.selected = (self.selected + 10).min(last),
            Key::Home => self.selected = 0,
            Key::End => self.selected = last,
            Key::Left | Key::Char('<') => self.left = self.left.saturating_sub(HSCROLL),
            Key::Right | Key::Char('>') => self.left += HSCROLL,
            Key::Esc if self.tab == Tab::Logs => return self.go(Tab::Units),
            Key::Char('/') if self.tab == Tab::Threads => {
                self.open(
                    FormKind::Filter,
                    None,
                    "Show only threads with this text in the name or the command line",
                    vec!["text"],
                );
                if let Mode::Form(form) = &mut self.mode {
                    form.values[0].clone_from(&self.filter);
                }
            }
            Key::Char('u') => self.undo(),
            Key::Char(c) => self.act_key(c),
            _ => {}
        }
        Effect::None
    }

    fn open(&mut self, kind: FormKind, target: Option<Target>, title: &str, labels: Vec<&'static str>) {
        let values = vec![String::new(); labels.len()];
        self.mode =
            Mode::Form(Form { kind, target, title: title.to_owned(), labels, values, at: 0, error: String::new() });
    }

    /// The keys of the act on the selected row.
    fn act_key(&mut self, c: char) {
        let Some(target) = self.selection() else {
            return;
        };
        match (&target, c) {
            (Target::Thread(row), 't') => {
                let title = format!("Tune thread {} {}", plain(&row["tid"]), plain(&row["comm"]));
                self.open(
                    FormKind::ThreadTune,
                    Some(target.clone()),
                    &title,
                    vec!["CPUs (0-3,6)", "policy (other, fifo, rr)", "priority (1-99)", "nice (-20 to 19)"],
                );
            }
            (Target::Irq(row), 't') => {
                let title = format!("Change the CPUs of IRQ {} {}", plain(&row["irq"]), plain(&row["name"]));
                self.open(FormKind::IrqTune, Some(target.clone()), &title, vec!["CPUs (0-3,6)"]);
            }
            (Target::Unit { ws, row }, 't') => {
                let title = format!("Tune unit {} of {ws}", name_of(row));
                self.open(
                    FormKind::UnitTune,
                    Some(target.clone()),
                    &title,
                    vec!["CPUs (0-3,6)", "policy (other, fifo, rr)", "priority (1-99)", "nice (-20 to 19)"],
                );
            }
            (Target::Unit { ws, row }, 'b') => {
                let title = format!("Debug wrapper for unit {} of {ws}", name_of(row));
                self.open(FormKind::UnitDebug, Some(target.clone()), &title, vec!["preset"]);
            }
            (Target::Unit { ws, row }, 'B') => {
                self.mode = Mode::Confirm(
                    unit_act(
                        ws,
                        row,
                        "debug",
                        Method::Delete,
                        Shape::UnitDebug,
                        "take the debug wrapper away from",
                        true,
                    ),
                    false,
                );
            }
            (Target::Unit { ws, row }, 'l') => {
                self.journal = Journal { ws: ws.clone(), unit: name_of(row), ..Journal::default() };
                self.tab = Tab::Logs;
                self.note.clear();
            }
            (Target::Unit { ws, row }, verb @ ('s' | 'x' | 'r' | 'e' | 'E' | 'd')) => {
                // Start, stop, restart and the replacing enable are what T1 names as not undone by a Change; enable and
                // disable are not in its list.
                let (route, words, second_key) = match verb {
                    's' => ("start", "start", true),
                    'x' => ("stop", "stop", true),
                    'r' => ("restart", "restart", true),
                    'e' => ("enable", "enable", false),
                    'E' => ("force-enable", "enable, replacing a conflicting link of", true),
                    _ => ("disable", "disable", false),
                };
                self.mode =
                    Mode::Confirm(unit_act(ws, row, route, Method::Post, Shape::UnitDone, words, second_key), false);
            }
            _ => {}
        }
    }

    /// `u`: the caller's last change, put back.
    fn undo(&mut self) {
        let last = self.changes.as_ref().and_then(|r| r["changes"].as_array()).and_then(|c| c.last().cloned());
        let Some(change) = last else {
            self.note = "you have no change to undo".into();
            return;
        };
        let value = |v: &Value| match v {
            Value::Object(o) => format!("{} {}", plain(&o["policy"]), plain(&o["priority"])),
            other => plain(other),
        };
        let id = plain(&change["id"]);
        self.mode = Mode::Confirm(
            Act {
                second_key: false,
                method: Method::Post,
                path: format!("/api/changes/{id}/revert"),
                body: String::new(),
                shape: Shape::Done,
                what: vec![
                    format!("Undo your last change {id}:"),
                    format!(
                        "  {} of thread {} {} was {} and was set to {}; it is {} now",
                        plain(&change["knob"]),
                        plain(&change["tid"]),
                        plain(&change["comm"]),
                        value(&change["from"]),
                        value(&change["to"]),
                        value(&change["effective"])
                    ),
                    format!("  the old value {} is put back, if the daemon's rules take it", value(&change["from"])),
                ],
            },
            false,
        );
    }

    fn form(&mut self, mut form: Form, key: Key) -> Effect {
        match key {
            Key::Esc => {
                self.note = "cancelled: nothing was sent".into();
                return Effect::None;
            }
            Key::Tab | Key::Down => form.at = (form.at + 1) % form.values.len(),
            Key::Up => form.at = (form.at + form.values.len() - 1) % form.values.len(),
            Key::Backspace => {
                form.values[form.at].pop();
            }
            // Printable ASCII only: nothing a terminal would read as a command gets into the screen or a request.
            Key::Char(c) if c.is_ascii() && !c.is_ascii_control() && form.values[form.at].len() < 200 => {
                form.values[form.at].push(c);
            }
            Key::Enter => {
                if form.kind == FormKind::Filter {
                    self.filter = form.values[0].trim().to_owned();
                    self.selected = 0;
                    self.top = 0;
                    return Effect::Refresh;
                }
                match build(&form) {
                    Ok(act) => {
                        self.mode = Mode::Confirm(act, false);
                        return Effect::None;
                    }
                    Err(why) => form.error = why,
                }
            }
            _ => {}
        }
        self.mode = Mode::Form(form);
        Effect::None
    }

    // The screen.

    /// The screen as `height` lines of at most `width` characters. A line may carry the escape sequence of the reverse
    /// video; nothing else of the daemon's reaches it unescaped (the tables escape what a record holds).
    pub fn render(&mut self, width: usize, height: usize) -> Vec<String> {
        let mut screen = vec![self.tab_line(width)];
        let room = height.saturating_sub(3);
        let (lines, selected) = match &self.mode {
            Mode::Browse => self.body(),
            Mode::Form(form) => (form_lines(form), None),
            Mode::Confirm(act, asked) => (confirm_lines(act, *asked), None),
            Mode::Waiting => (vec!["sent; waiting for the daemon's answer".into()], None),
            Mode::Result(lines) => (lines.clone(), None),
        };
        let browsing = matches!(self.mode, Mode::Browse);
        let tail = browsing && self.tab == Tab::Logs;
        if let Some(at) = selected {
            if at < self.top + 1 {
                self.top = at.saturating_sub(1);
            } else if at >= self.top + room {
                self.top = at + 1 - room;
            }
        } else if tail {
            self.top = lines.len().saturating_sub(room);
        } else if !browsing {
            self.top = 0;
        }
        let left = if browsing { self.left } else { 0 };
        for (i, line) in lines.iter().enumerate().skip(self.top).take(room) {
            let shown: String = line.chars().skip(left).take(width).collect();
            screen.push(if browsing && selected == Some(i) { format!("\x1b[7m{shown}\x1b[0m") } else { shown });
        }
        while screen.len() < height.saturating_sub(2) {
            screen.push(String::new());
        }
        screen.push(self.note.chars().take(width).collect());
        screen.push(self.hint().chars().take(width).collect());
        screen.truncate(height);
        screen
    }

    fn tab_line(&self, width: usize) -> String {
        let mut out = String::new();
        let mut used = 0;
        for (i, (tab, name)) in TABS.iter().enumerate() {
            let word = format!(" {} {name} ", i + 1);
            used += word.chars().count();
            if *tab == self.tab {
                let _ = write!(out, "\x1b[7m{word}\x1b[0m");
            } else {
                out.push_str(&word);
            }
        }
        if self.tab == Tab::Logs {
            let word = format!(" Log of {} ", self.journal.unit);
            used += word.chars().count();
            let _ = write!(out, "\x1b[7m{word}\x1b[0m");
        }
        if !self.filter.is_empty() && self.tab == Tab::Threads {
            let word = format!(" filter: {}", self.filter);
            let room = width.saturating_sub(used);
            out.extend(word.chars().take(room));
        }
        out
    }

    fn hint(&self) -> &'static str {
        match &self.mode {
            Mode::Browse => match self.tab {
                Tab::Threads => "q quit  1-6 tab  arrows move  / filter  t tune the thread  u undo my last change",
                Tab::Irqs => "q quit  1-6 tab  arrows move  t change the IRQ's CPUs  u undo my last change",
                Tab::Units => {
                    "q quit  1-6 tab  s start x stop r restart e enable E enable --replace d disable t tune b/B debug l log  u undo"
                }
                Tab::Logs => "Esc back to the units  q quit",
                _ => "q quit  1-6 tab  u undo my last change",
            },
            Mode::Form(_) => "Enter to the confirmation  Tab next field  Esc cancel",
            Mode::Confirm(act, asked) => match (act.second_key, asked) {
                (false, _) => "Enter applies  Esc leaves",
                (true, false) => "Enter asks once more  Esc leaves",
                (true, true) => "y sends it  Esc leaves",
            },
            Mode::Waiting => "",
            Mode::Result(_) => "any key goes back",
        }
    }
}

fn unit_act(ws: &str, row: &Value, route: &str, method: Method, shape: Shape, words: &str, second_key: bool) -> Act {
    let name = name_of(row);
    let now = if row["linked"].as_bool() == Some(true) {
        format!("{} {}", plain(&row["active_state"]), plain(&row["sub_state"]))
    } else {
        format!("link {}", plain(&row["link"]))
    };
    Act {
        second_key,
        method,
        path: format!("/api/units/{ws}/{name}/{route}"),
        body: String::new(),
        shape,
        what: vec![format!("{} unit {name} of workspace {ws}", capital(words)), format!("  now: {now}")],
    }
}

fn capital(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// The tuning body of the CLI: the members given, `cpus` as `affinity`.
#[must_use]
pub fn tuning_body(cpus: Option<String>, policy: Option<String>, priority: Option<u8>, nice: Option<i32>) -> String {
    #[derive(serde::Serialize)]
    struct Body {
        #[serde(skip_serializing_if = "Option::is_none")]
        affinity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        policy: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        priority: Option<u8>,
        #[serde(skip_serializing_if = "Option::is_none")]
        nice: Option<i32>,
    }
    serde_json::to_string(&Body { affinity: cpus, policy, priority, nice }).unwrap_or_default()
}

/// The act of a filled-in form, or what is wrong with it. Whatever the daemon decides (a policy that is none, CPUs that
/// are not there) is the daemon's to refuse; only what cannot be a number is caught here.
fn build(form: &Form) -> Result<Act, String> {
    let value = |i: usize| given(&form.values[i]);
    let Some(target) = &form.target else {
        return Err("no row".into());
    };
    let number = |i: usize, what: &str| -> Result<Option<i64>, String> {
        value(i).map(|v| v.parse::<i64>().map_err(|_| format!("{what} is a number"))).transpose()
    };
    match (form.kind, target) {
        (FormKind::IrqTune, Target::Irq(row)) => {
            let cpus = value(0).ok_or("name the CPUs")?;
            let irq = plain(&row["irq"]);
            Ok(Act {
                second_key: false,
                method: Method::Post,
                path: format!("/api/irqs/{irq}/affinity"),
                body: serde_json::json!({ "cpus": cpus }).to_string(),
                shape: Shape::Done,
                what: vec![
                    format!("Change the CPUs of IRQ {irq} {}", plain(&row["name"])),
                    format!("  affinity {} -> {}", plain(&row["affinity"]), table::shown(&cpus)),
                ],
            })
        }
        (FormKind::ThreadTune | FormKind::UnitTune, target) => {
            let priority = number(2, "the priority")?;
            let nice = number(3, "nice")?;
            let priority =
                priority.map(|p| u8::try_from(p).map_err(|_| "the priority is 1 to 99".to_owned())).transpose()?;
            let nice = nice.map(|n| i32::try_from(n).map_err(|_| "nice is -20 to 19".to_owned())).transpose()?;
            let (cpus, policy) = (value(0), value(1));
            if cpus.is_none() && policy.is_none() && priority.is_none() && nice.is_none() {
                return Err("fill in at least one value".into());
            }
            let body = tuning_body(cpus.clone(), policy.clone(), priority, nice);
            let mut what = Vec::new();
            let (path, now) = match target {
                Target::Thread(row) => {
                    what.push(format!(
                        "Tune thread {} {} (pid {}, uid {})",
                        plain(&row["tid"]),
                        plain(&row["comm"]),
                        plain(&row["pid"]),
                        plain(&row["uid"])
                    ));
                    (format!("/api/threads/{}/tuning", plain(&row["tid"])), Some(row.clone()))
                }
                Target::Unit { ws, row } => {
                    what.push(format!("Tune unit {} of workspace {ws}: its file, and its running threads that still carry the file's previous setting", name_of(row)));
                    what.push(format!("  the file's tuning now: {}", plain(&row["tuning"])));
                    (format!("/api/units/{ws}/{}/tuning", name_of(row)), None)
                }
                Target::Irq(_) => return Err("no row".into()),
            };
            let live = |member: &str| now.as_ref().map_or_else(|| "-".to_owned(), |r| plain(&r[member]));
            if let Some(c) = &cpus {
                what.push(format!("  CPUs {} -> {}", live("allowed"), table::shown(c)));
            }
            if policy.is_some() || priority.is_some() {
                what.push(format!(
                    "  policy and priority {} {} -> {} {}",
                    live("policy"),
                    live("priority"),
                    policy.as_deref().map_or_else(|| live("policy"), table::shown),
                    priority.map_or_else(|| live("priority"), |p| p.to_string())
                ));
            }
            if let Some(n) = nice {
                what.push(format!("  nice {} -> {n}", live("nice")));
            }
            let shape = if now.is_some() { Shape::Done } else { Shape::UnitTuned };
            Ok(Act { second_key: false, method: Method::Post, path, body, shape, what })
        }
        (FormKind::UnitDebug, Target::Unit { ws, row }) => {
            let preset = value(0).ok_or("name the preset")?;
            Ok(Act {
                second_key: true,
                method: Method::Post,
                path: format!("/api/units/{ws}/{}/debug", name_of(row)),
                body: serde_json::json!({ "preset": preset }).to_string(),
                shape: Shape::UnitDebug,
                what: vec![
                    format!(
                        "Put the debug wrapper {} in front of unit {} of workspace {ws}",
                        table::shown(&preset),
                        name_of(row)
                    ),
                    format!("  now: {}", plain(&row["debug"])),
                    "  it takes effect at the unit's next start".into(),
                ],
            })
        }
        _ => Err("no row".into()),
    }
}

fn form_lines(form: &Form) -> Vec<String> {
    let mut out = vec![form.title.clone(), String::new()];
    for (i, (label, value)) in form.labels.iter().zip(&form.values).enumerate() {
        let cursor = if i == form.at { "_" } else { "" };
        out.push(format!("{} {label}: {value}{cursor}", if i == form.at { ">" } else { " " }));
    }
    out.push(String::new());
    if form.kind != FormKind::Filter {
        out.push("A field left empty is left as it is.".into());
    }
    if !form.error.is_empty() {
        out.push(format!("not accepted: {}", form.error));
    }
    out
}

fn confirm_lines(act: &Act, asked: bool) -> Vec<String> {
    let mut out = act.what.clone();
    out.push(String::new());
    out.push("It is sent as:".into());
    out.push(format!("  {}", table::shown(&act.request_line())));
    out.push(String::new());
    out.extend(match (act.second_key, asked) {
        (false, _) => vec!["Enter applies it. Esc leaves, and nothing is sent.".to_owned()],
        (true, false) => vec![
            "A change cannot undo this.".to_owned(),
            "Enter, and then a second key (y) that the next screen names, sends it. Esc leaves, and nothing is sent."
                .to_owned(),
        ],
        (true, true) => vec![
            "A change cannot undo this. Nothing is sent yet.".to_owned(),
            "Press y to send it. Esc leaves, and nothing is sent. Enter and every other key do nothing.".to_owned(),
        ],
    });
    out
}

/// What the daemon's answer to an act shows: its text, or the refusal with the check that refused it, and what a
/// refused tuning had done before it stopped.
#[must_use]
pub fn answer_lines(act: &Act, answer: Result<(u16, String), String>) -> Vec<String> {
    let mut out = vec![table::shown(&act.request_line()), String::new()];
    let (status, body) = match answer {
        Ok(reply) => reply,
        Err(why) => {
            out.push(format!("no answer: {why}"));
            out.push("The daemon may or may not have acted; look at `changes` before trying again.".into());
            return out;
        }
    };
    if p_ermit::text::check(&body).is_err() {
        out.push("the answer is not a record fit to be shown".into());
        return out;
    }
    let record: Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 200 {
        out.extend(act.shape.text(&record).lines().map(str::to_owned));
    } else {
        if record["applied"].is_array() {
            out.extend(table::done(&serde_json::json!({ "changes": record["applied"] })).lines().map(str::to_owned));
        }
        let reply = crate::client::Reply { status, body };
        out.push(format!("refused ({status}): {}: {}", reply.check(), reply.message()));
    }
    out
}
