//! `reprovision` of a target: its repository, and the instances of the dump sources paired with it
//! (`p_reserve_core::instance`; SPEC, "On a host: the contract with fundament").
//!
//! "Could not tell" is never empty. A fresh instance is restored from a repository whose snapshots were listed, or
//! bootstraps on one that is proven absent (and made here) or was listed and holds none of its source; anything else
//! fails and makes no guard. Where every declared pair of the target is established (a dump source by its guard, a
//! tree by a success in the ledger), a repository that cannot be looked at changes nothing and does not fail: nothing
//! is decided on an unknown state, and a provider that is not reachable does not stop the converge of a running
//! service. A pair without that evidence fails it, so that no host goes live without its repository.

use std::io::Write;

use p_reserve_core::engine::Snapshot;
use p_reserve_core::instance::{self, InstanceError, Restore};
use p_reserve_core::{Ledger, Outcome, Pair};
use serde::Serialize;

use crate::config::{Config, DumpConfig, SourceConfig, TargetConfig};
use crate::repo::{Failure, OpenedEngine, engine, plain};

/// What became of one dump source's instance.
#[derive(Serialize)]
pub(crate) struct DumpRecord<'a> {
    pub(crate) source: &'a str,
    /// `restored`, `bootstrapped` or `kept`.
    pub(crate) state: &'static str,
    /// The instance had its guard and the repository holds no snapshot of the source: it is backed up now.
    pub(crate) seed: bool,
}

pub(crate) struct Provisioned<'a> {
    /// `initialised`, `exists`, `absent` (proven absent and not made: this machine is not the target's writer), or
    /// `unknown` where it could not be looked at and nothing was to be decided.
    pub(crate) repository: &'static str,
    pub(crate) dumps: Vec<DumpRecord<'a>>,
}

struct Instance<'a> {
    source: &'a SourceConfig,
    dump: &'a DumpConfig,
    fresh: bool,
}

fn failed(source: &str, why: &InstanceError) -> Failure {
    let detail = p_reserve_core::text::for_log(&format!("{source}: {why}"));
    Failure { outcome: why.outcome(), detail, cause: None }
}

/// The declared pairs of `target` that nothing on this host shows to have backed up, each with what is missing: a dump
/// source is shown by its guard, a tree by a success the ledger holds.
fn unestablished(config: &Config, target: &TargetConfig, instances: &[Instance], ledger: &Ledger) -> Vec<String> {
    config
        .pair
        .iter()
        .filter(|p| p.target == target.name)
        .filter_map(|p| match instances.iter().find(|i| i.source.name == p.source) {
            Some(instance) => instance.fresh.then(|| format!("{}: no guard", p.source)),
            None => {
                let stored = ledger.entry(&Pair::new(&p.source, &p.target)).and_then(|e| e.last_success);
                stored.is_none().then(|| format!("{}: no success in the ledger", p.source))
            }
        })
        .collect()
}

/// The record of a target whose pairs are all established, over a repository nothing could be learned of.
fn left_alone<'a>(repository: &'static str, instances: &[Instance<'a>]) -> Provisioned<'a> {
    let dumps = instances.iter().map(|i| DumpRecord { source: &i.source.name, state: "kept", seed: false }).collect();
    Provisioned { repository, dumps }
}

fn warn(err: &mut impl Write, failure: &Failure) {
    let _ = writeln!(
        err,
        "preserve reprovision: the repository could not be looked at; every pair of the target has backed up before \
         and nothing is changed: {}: {}",
        failure.outcome.name(),
        failure.detail
    );
}

/// The failure of a repository that could not be looked at, where `missing` keeps it from passing: said on `err`.
fn refused(err: &mut impl Write, missing: &[String], failure: Failure) -> Failure {
    if !missing.is_empty() {
        let _ = writeln!(
            err,
            "preserve reprovision: the repository could not be looked at, and not every pair of the target has \
             backed up before: {}",
            missing.join(", ")
        );
    }
    failure
}

/// Make the target's repository where it is proven absent, and bring each of its dump sources' instances to hold its
/// data. `ledger` is what shows a tree to have backed up. The caller holds the target's lock.
pub(crate) fn provision<'a>(
    config: &'a Config,
    target: &TargetConfig,
    password: &str,
    ledger: &Ledger,
    err: &mut impl Write,
) -> Result<Provisioned<'a>, Failure> {
    let mut instances = Vec::new();
    for source in &config.source {
        let Some(dump) = &source.dump else { continue };
        if config.pair.iter().any(|p| p.source == source.name && p.target == target.name) {
            let fresh = instance::is_fresh(&dump.guard).map_err(|why| failed(&source.name, &why))?;
            instances.push(Instance { source, dump, fresh });
        }
    }
    let missing = unestablished(config, target, &instances, ledger);
    // A target without a declared pair has nothing that shows this host ever used it.
    let established = missing.is_empty() && config.pair.iter().any(|p| p.target == target.name);

    let repository = match crate::write::look(&config.locate(target)?, password) {
        Ok(repository) => repository,
        Err((failure, true)) if established => {
            warn(err, &failure);
            return Ok(left_alone("unknown", &instances));
        }
        Err((failure, true)) => return Err(refused(err, &missing, failure)),
        Err((failure, false)) => return Err(failure),
    };

    if repository == "absent" {
        let _ = writeln!(
            err,
            "preserve reprovision: {}: the repository is not made: this instance is not its writer",
            p_reserve_core::text::shown(&target.name)
        );
    }
    // What the repository holds. One just made holds nothing, and without a dump source nothing is asked of it: its
    // password is not tried.
    let mut opened: Option<Box<OpenedEngine>> = None;
    let mut snapshots: Vec<Snapshot> = Vec::new();
    if repository == "exists" && !instances.is_empty() {
        let at = config.locate(target)?;
        let listed = engine(&at, password).and_then(|engine| {
            let snapshots = engine.snapshots()?;
            Ok((engine, snapshots))
        });
        match listed {
            Ok((engine, listed)) => (opened, snapshots) = (Some(engine), listed),
            Err(failure) if established => {
                warn(err, &failure);
                return Ok(left_alone(repository, &instances));
            }
            Err(failure) => return Err(refused(err, &missing, failure)),
        }
    }

    // Before anything is stopped or made: every restore that is due must be able to end in a load.
    for i in instances.iter().filter(|i| i.fresh) {
        if instance::latest_of(&snapshots, &i.source.name).is_some()
            && (i.dump.load.is_none() || i.dump.staging.is_none())
        {
            return Err(plain(format!(
                "{}: the repository holds a snapshot to restore, and the source declares no dump.load and \
                 dump.staging: nothing is bootstrapped over it",
                i.source.name
            )));
        }
    }

    let mut dumps = Vec::new();
    for i in &instances {
        let name = i.source.name.as_str();
        let latest = instance::latest_of(&snapshots, name);
        let state = match (i.fresh, latest, &i.dump.load, &i.dump.staging) {
            (false, ..) => "kept",
            (true, None, ..) => {
                instance::make_guard(&i.dump.guard).map_err(|why| failed(name, &why))?;
                "bootstrapped"
            }
            (true, Some(snapshot), Some(load), Some(staging)) => {
                // A load may outlast a connection, so each restore has one of its own.
                let engine = match opened.take() {
                    Some(engine) => engine,
                    None => engine(&config.locate(target)?, password)?,
                };
                let how = Restore { staging, stop: i.dump.stop.as_deref(), load, guard: &i.dump.guard };
                let note = instance::restore(engine, snapshot, &how).map_err(|why| failed(name, &why))?;
                if let Some(note) = note {
                    let _ = writeln!(err, "preserve reprovision: {name}: {note}");
                }
                "restored"
            }
            // refused above
            (true, Some(_), ..) => {
                return Err(Failure { outcome: Outcome::NotRun, detail: name.to_owned(), cause: None });
            }
        };
        // the seed is the writer's: it is the one that backs it up
        dumps.push(DumpRecord { source: name, state, seed: target.writer && !i.fresh && latest.is_none() });
    }
    Ok(Provisioned { repository, dumps })
}
