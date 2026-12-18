//! What a Mac's person changes of what is backed up, through the requests `sources.*` and `excludes.*`
//! (`doc/adr/what-the-mac-apps-gain-for-the-next-candidate.md`, point 2; `doc/socket-protocol.md`).
//!
//! The sources are the person's choice in `choices.json` where `p-reserve.toml` declares none; the excludes are the
//! person's own file `~/.backup_excludes`, which the daemon writes on their behalf. The daemon takes a change at once: the
//! configuration it serves by is made anew from the one it read at start and the choices, a backup reads the excludes
//! before it starts. Every change, whoever made it, reaches every subscriber of the topic `settings` whole; a hand edit of
//! the excludes file is noticed at the next `status`, the next backup and the next look of the schedule.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use p_reserve_core::leave_out::{self, Refused};
use serde_json::{Value, json};

use super::{Daemon, State, log};
use crate::choices::{Choices, Chosen, MAX_SOURCES, word};
use crate::config::{Config, PairConfig, SourceConfig};
use crate::serve::proto::{self, Change, Code, Topic};
use crate::site::{Site, Targets};

/// What a Mac's daemon holds beside the configuration it serves by.
pub(super) struct Mac {
    pub(super) site: Arc<Site>,
    /// The configuration as it was read at start: the choices are laid over it each time they change.
    base: Config,
    choices: Mutex<Choices>,
}

impl Mac {
    pub(super) fn of(config: &Config) -> Option<Mac> {
        let Targets::Site(site) = &config.from else { return None };
        Some(Mac { site: Arc::clone(site), base: config.clone(), choices: Mutex::new(Choices::default()) })
    }

    fn choices(&self) -> MutexGuard<'_, Choices> {
        self.choices.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `base` with the person's sources laid over it, where the file declares none.
    fn effective(&self, choices: &Choices) -> Config {
        let mut config = self.base.clone();
        let Some(chosen) = choices.sources.as_ref().filter(|_| !config.sources_in_file) else { return config };
        config.source = chosen
            .iter()
            .map(|one| SourceConfig {
                name: one.name.clone(),
                path: Some(one.path.clone()),
                snapshot: Some(p_reserve_core::snapshot::source::Mode::Required),
                dump: None,
                zfs: None,
            })
            .collect();
        // a pair of the file that names a source that is no longer there goes with it
        config.pair.retain(|pair| chosen.iter().any(|one| one.name == pair.source));
        for one in chosen {
            if !config.pair.iter().any(|pair| pair.source == one.name) {
                config.pair.push(PairConfig {
                    source: one.name.clone(),
                    target: crate::site::NAME.to_owned(),
                    freshness: Default::default(),
                });
            }
        }
        config
    }
}

/// Why a change was not made: the code of the error, its reason and the one member beside it.
struct Reject {
    code: Code,
    reason: &'static str,
    extra: Option<(&'static str, Value)>,
}

fn refused(reason: &'static str) -> Reject {
    Reject { code: Code::Refused, reason, extra: None }
}

fn refused_with(reason: &'static str, key: &'static str, value: Value) -> Reject {
    Reject { code: Code::Refused, reason, extra: Some((key, value)) }
}

/// The excludes as the file holds them now.
struct Excludes {
    from: &'static str,
    revision: String,
    lines: Vec<String>,
    refused: Option<Refused>,
}

impl Excludes {
    fn read(site: &Site) -> Excludes {
        let default = || Excludes {
            from: "default",
            revision: word(&[b"default"]),
            lines: leave_out::DEFAULT.iter().map(|line| (*line).to_owned()).collect(),
            refused: None,
        };
        let Some(file) = site.excludes_file() else { return default() };
        match leave_out::read_text(&file) {
            Ok(None) => default(),
            Ok(Some(text)) => Excludes {
                from: "person",
                revision: word(&[b"person", text.as_bytes()]),
                lines: text.lines().map(str::to_owned).collect(),
                refused: leave_out::parse(&text).err(),
            },
            Err(why) => Excludes {
                from: "person",
                revision: word(&[b"refused", why.code().as_bytes()]),
                lines: Vec::new(),
                refused: Some(why),
            },
        }
    }

    fn json(&self) -> Value {
        let mut value = json!({"from": self.from, "revision": self.revision, "lines": self.lines});
        if let Some(why) = &self.refused {
            let mut refused = json!({"reason": why.code()});
            if let Some(line) = why.line() {
                refused["line"] = json!(line);
            }
            value["refused"] = refused;
        }
        value
    }
}

impl Daemon {
    /// The configuration the daemon serves by now.
    pub(super) fn config(&self) -> Arc<Config> {
        Arc::clone(&self.config.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Lay the person's saved choices over the configuration. For a daemon that starts: nothing is subscribed yet.
    pub(crate) fn with_choices(self, choices: Choices) -> Daemon {
        if let Some(mac) = &self.mac {
            *self.config.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(mac.effective(&choices));
            *mac.choices() = choices;
            let value = self.settings_json();
            self.lock().settings = value;
        }
        self
    }

    /// The part of `settings` that holds the sources: where they come from, their `revision` and the list.
    fn sources_json(&self, mac: &Mac, choices: &Choices) -> Value {
        let config = self.config();
        let from = if config.sources_in_file {
            "file"
        } else if choices.sources.is_some() {
            "person"
        } else {
            "default"
        };
        let mut parts: Vec<&[u8]> = vec![from.as_bytes()];
        let paths: Vec<PathBuf> = config.source.iter().map(|s| s.root().to_owned()).collect();
        for (source, path) in config.source.iter().zip(&paths) {
            parts.push(source.name.as_bytes());
            parts.push(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()));
        }
        let _ = mac;
        json!({"from": from, "revision": word(&parts), "list": self.sources()})
    }

    fn settings_of(&self, mac: &Mac, choices: &Choices) -> Value {
        json!({
            "sources": self.sources_json(mac, choices),
            "excludes": Excludes::read(&mac.site).json(),
            "bounds": {"sources_max": MAX_SOURCES},
        })
    }

    /// `status.settings`: what is backed up and what bounds a change; `None` where this is not a Mac's daemon.
    pub(super) fn settings_json(&self) -> Option<Value> {
        let mac = self.mac.as_ref()?;
        let choices = mac.choices();
        Some(self.settings_of(mac, &choices))
    }

    /// Tell the subscribers of `settings` what it is now, if it is not what they were last told. Called with the
    /// daemon's lock held, which is taken before any lock of the settings.
    pub(super) fn notice_settings(&self, state: &mut State) {
        let Some(now) = self.settings_json() else { return };
        if state.settings.as_ref() != Some(&now) {
            state.settings = Some(now.clone());
            state.emit(Topic::Settings, "settings", None, &now);
        }
    }

    /// The daemon has been asked for a change. Answers it, and tells everyone what it made of the settings.
    pub(super) fn change_settings(&self, conn: u64, id: &str, change: &Change) {
        let Some(mac) = &self.mac else { return self.refuse(conn, Some(id), Code::Unsupported, None) };
        match self.apply(mac, change) {
            Ok((member, value)) => {
                self.reply(conn, id, json!({member: value}));
                let mut state = self.lock();
                self.notice_settings(&mut state);
            }
            Err(Reject { code, reason, extra }) => {
                self.send(conn, proto::error(Some(id), code, Some(reason), extra));
            }
        }
    }

    /// Make the change. The choices are held for all of it, so that two changes cannot cross.
    fn apply(&self, mac: &Mac, change: &Change) -> Result<(&'static str, Value), Reject> {
        let mut choices = mac.choices();
        let changed = |choices: &Choices| refused_with("changed", "settings", self.settings_of(mac, choices));
        match change {
            Change::SourcesAdd { .. } | Change::SourcesRemove { .. } | Change::SourcesReset { .. } => {
                let now = self.config();
                if now.sources_in_file {
                    return Err(refused("set-in-file"));
                }
                let revision = self.sources_json(mac, &choices)["revision"].clone();
                let (Change::SourcesAdd { base, .. }
                | Change::SourcesRemove { base, .. }
                | Change::SourcesReset { base }) = change
                else {
                    unreachable!("the arm names them")
                };
                if revision != json!(base) {
                    return Err(changed(&choices));
                }
                let list: Vec<Chosen> = now
                    .source
                    .iter()
                    .map(|source| Chosen { name: source.name.clone(), path: source.root().to_owned() })
                    .collect();
                let next = match change {
                    Change::SourcesAdd { name, path, .. } => {
                        Some(self.with_added(mac, list, name, path, choices.sources.is_none())?)
                    }
                    Change::SourcesRemove { name, .. } => Some(with_removed(list, name)?),
                    _ => None,
                };
                let mut after = choices.clone();
                after.sources = next;
                after.save().map_err(|e| {
                    log(&format!("the choices cannot be kept: {}", p_reserve_core::text::for_log(&e.to_string())));
                    Reject { code: Code::Failed, reason: "write", extra: None }
                })?;
                *self.config.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(mac.effective(&after));
                *choices = after;
                self.look_again.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(("sources", self.sources_json(mac, &choices)))
            }
            Change::ExcludesSet { lines, base } => {
                let file = self.excludes_file(mac)?;
                let present = Excludes::read(&mac.site);
                if present.revision != *base {
                    return Err(changed(&choices));
                }
                let text = leave_out::text_of(lines).map_err(|why| match why {
                    Refused::File(_) => refused_with("out-of-bounds", "member", json!("lines")),
                    Refused::Line(line, _) => refused_with("excludes-line", "line", json!(line)),
                })?;
                write(&file, text.as_bytes())?;
                Ok(("excludes", Excludes::read(&mac.site).json()))
            }
            Change::ExcludesReset { base } => {
                let file = self.excludes_file(mac)?;
                if Excludes::read(&mac.site).revision != *base {
                    return Err(changed(&choices));
                }
                match std::fs::remove_file(&file) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        log(&format!(
                            "the excludes file cannot be removed: {}",
                            p_reserve_core::text::for_log(&e.to_string())
                        ));
                        return Err(Reject { code: Code::Failed, reason: "write", extra: None });
                    }
                    _ => {}
                }
                Ok(("excludes", Excludes::read(&mac.site).json()))
            }
        }
    }

    fn excludes_file(&self, mac: &Mac) -> Result<PathBuf, Reject> {
        mac.site.excludes_file().ok_or(Reject { code: Code::Failed, reason: "no-home", extra: None })
    }

    /// `list` and the new source, where the daemon takes it. While the list is the default (`default`: the person has
    /// chosen none), the home it holds does not count as a source that the new one overlaps: otherwise nothing inside the
    /// home could be added, and the last source cannot be removed, so a person could never narrow what is backed up.
    /// The person then removes the home themselves, or keeps both.
    fn with_added(
        &self,
        mac: &Mac,
        mut list: Vec<Chosen>,
        name: &str,
        path: &Path,
        default: bool,
    ) -> Result<Vec<Chosen>, Reject> {
        if list.iter().any(|one| one.name == name) {
            return Err(refused("exists"));
        }
        if list.len() >= MAX_SOURCES {
            return Err(refused("too-many"));
        }
        let outside = || refused_with("out-of-bounds", "member", json!("path"));
        let usable = std::fs::canonicalize(path)
            .ok()
            .filter(|real| real.is_dir() && std::fs::read_dir(real).is_ok())
            .ok_or_else(|| refused("not-a-directory"))?;
        // A source lies in the person's home in this candidate (the operator's answer of 2026-12-18 to the record's
        // question 2); a link out of it is not a way round.
        let home = mac.site.home.as_ref().and_then(|home| std::fs::canonicalize(home).ok()).ok_or_else(outside)?;
        if !usable.starts_with(&home) {
            return Err(outside());
        }
        let always = mac.site.always_left_out();
        let inside = |kept: &Path| {
            usable.starts_with(kept) || std::fs::canonicalize(kept).is_ok_and(|real| usable.starts_with(real))
        };
        if always.iter().any(|kept| inside(kept)) {
            return Err(refused("always-left-out"));
        }
        let apart = |other: &Path| !usable.starts_with(other) && !other.starts_with(&usable);
        if !default
            && !list.iter().all(|one| apart(&std::fs::canonicalize(&one.path).unwrap_or_else(|_| one.path.clone())))
        {
            return Err(refused("overlaps"));
        }
        list.push(Chosen { name: name.to_owned(), path: usable });
        Ok(list)
    }
}

/// `list` without the source `name`: not the last one.
fn with_removed(mut list: Vec<Chosen>, name: &str) -> Result<Vec<Chosen>, Reject> {
    let Some(index) = list.iter().position(|one| one.name == name) else {
        return Err(Reject { code: Code::NotFound, reason: "source", extra: None });
    };
    if list.len() == 1 {
        return Err(refused("last-source"));
    }
    list.remove(index);
    Ok(list)
}

/// The person's file, written as theirs: in the home, atomically, 0600.
fn write(file: &Path, bytes: &[u8]) -> Result<(), Reject> {
    p_reserve_core::textfile::write_atomic(file, bytes, 0o600).map_err(|e| {
        log(&format!("the excludes file cannot be written: {}", p_reserve_core::text::for_log(&e.to_string())));
        Reject { code: Code::Failed, reason: "write", extra: None }
    })
}
