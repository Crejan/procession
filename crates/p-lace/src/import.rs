//! Import from provisioning (SPEC 4): one JSON file per source, declarative, all or nothing.
//!
//! The file is read with `p_ermit::json` (a repeated key is refused at every depth, so `attributes` and capability
//! settings are covered too) into typed structs that refuse unknown fields. [`Core::import`] checks the whole file,
//! then plans (read only) and applies in one transaction; with `check_only` it stops after the plan and writes
//! nothing.
//!
//! Link templates (SPEC 3.4) are checked for syntax when the resource is defined (refused, naming the resource) and
//! rendered here: a link that does not render to an `http(s)` URL is listed in [`Plan::dropped_links`]. A capability's
//! settings are checked against the adapter's JSON Schema (`acts`, `check_settings`).

use std::collections::BTreeSet;

use p_ermit::text;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Refusal, Result};
use crate::model::{Actor, EventKind, Resource, ResourceDef};
use crate::ops::{Core, Ev, log};
use crate::store::{Store, Tx};
use crate::validate;

/// Largest import file, in bytes. ASSUMED (the SPEC names no limit; README demands one).
pub const MAX_IMPORT_BYTES: usize = 4 * 1024 * 1024;
/// Most resources in one import file. ASSUMED.
pub const MAX_IMPORT_RESOURCES: usize = 10_000;
/// The one schema version this reads.
pub const SCHEMA_VERSION: u32 = 1;

/// The file: the whole set of resources of one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportFile {
    /// Must be [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The import source's name (a word, not `ui`).
    pub source: String,
    /// The resources.
    pub resources: Vec<ResourceDef>,
}

/// Read and check the shape of an import file: size, strict JSON, unknown fields, version, source, count.
///
/// # Errors
/// `invalid`, with the JSON path or line and column where the file is wrong, never a value from it.
pub fn parse(bytes: &[u8]) -> Result<ImportFile> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(Refusal::invalid("import", "file is too large").into());
    }
    let file: ImportFile = p_ermit::json::from_slice(bytes).map_err(|e| Error::RefusedAt {
        at: e.to_string(),
        refusal: Refusal::invalid("import", "is not valid JSON of the form expected"),
    })?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(Refusal::invalid("schema_version", "is not 1").into());
    }
    validate::import_source(&file.source)?;
    if file.resources.len() > MAX_IMPORT_RESOURCES {
        return Err(Refusal::invalid("resources", "has too many entries").into());
    }
    Ok(file)
}

/// One changed resource of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    /// The resource.
    pub id: String,
    /// The members of its definition that differ (`note` is never one: it is not part of the import).
    pub fields: Vec<String>,
}

/// What an import does (or, with `check_only`, would do).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Plan {
    /// Resources not in the register.
    pub created: Vec<String>,
    /// Resources whose definition differs.
    pub changed: Vec<Changed>,
    /// Retired resources that are in the file again.
    pub unretired: Vec<String>,
    /// Resources of this source that are not in the file.
    pub retired: Vec<String>,
    /// Resources in the file that are as they were.
    pub unchanged: usize,
    /// Links that parse but cannot be shown (an unknown name, a result that is not an `http(s)` URL). They stay in the
    /// definition as given and are listed every time, until the file or the server's templates change.
    pub dropped_links: Vec<DroppedInPlan>,
}

/// A dropped link of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroppedInPlan {
    /// The resource.
    pub resource: String,
    /// The link's title, escaped and cut.
    pub title: String,
    /// Why (a fixed phrase).
    pub why: String,
}

enum Step {
    Create(ResourceDef),
    Update { def: ResourceDef, fields: Vec<&'static str>, unretire: bool },
    Retire(String),
}

fn at(index: usize, id: &str) -> String {
    format!("resources[{index}] id={}", text::escape_clipped(id, 64).text)
}

fn changed_fields(old: &ResourceDef, new: &ResourceDef) -> Vec<&'static str> {
    let mut out = Vec::new();
    macro_rules! field {
        ($($f:ident),*) => { $( if old.$f != new.$f { out.push(stringify!($f)); } )* };
    }
    field!(kind, name, labels, attributes, links, status, reserve_groups, admin_groups, capacity, capabilities);
    out
}

fn plan_steps(tx: &dyn Tx, file: &ImportFile) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for (i, def) in file.resources.iter().enumerate() {
        match tx.resource(&def.id)? {
            None => steps.push(Step::Create(def.clone())),
            Some(old) if old.source != file.source => {
                return Err(Error::RefusedAt {
                    at: at(i, &def.id),
                    refusal: Refusal::invalid("id", "belongs to another source"),
                });
            }
            Some(old) => {
                let fields = changed_fields(&old.def, def);
                let unretire = old.retired.is_some();
                if !fields.is_empty() || unretire {
                    steps.push(Step::Update { def: def.clone(), fields, unretire });
                }
            }
        }
    }
    let in_file: BTreeSet<&str> = file.resources.iter().map(|d| d.id.as_str()).collect();
    for r in tx.resources()? {
        if r.source == file.source && r.retired.is_none() && !in_file.contains(r.def.id.as_str()) {
            steps.push(Step::Retire(r.def.id));
        }
    }
    Ok(steps)
}

fn summarize(steps: &[Step], in_file: usize) -> Plan {
    let mut plan = Plan::default();
    let mut touched = 0;
    for s in steps {
        match s {
            Step::Create(d) => {
                touched += 1;
                plan.created.push(d.id.clone());
            }
            Step::Update { def, fields, unretire } => {
                touched += 1;
                if !fields.is_empty() {
                    plan.changed
                        .push(Changed { id: def.id.clone(), fields: fields.iter().map(|f| (*f).to_owned()).collect() });
                }
                if *unretire {
                    plan.unretired.push(def.id.clone());
                }
            }
            Step::Retire(id) => plan.retired.push(id.clone()),
        }
    }
    plan.unchanged = in_file - touched;
    plan
}

impl<S: Store> Core<S> {
    /// Import `file`: create and update the resources in it, retire the resources of its source that are not, un-retire
    /// those that came back. Resources of other sources and of `ui` are not touched; an id that belongs to another
    /// source refuses the whole import. All or nothing. With `check_only`, returns the plan and writes nothing.
    /// Only a server administrator may import (assumed: the SPEC does not say who imports).
    ///
    /// # Errors
    /// `not-allowed`; `invalid`, with `at` naming the resource (its index and escaped id) and the member.
    pub fn import(&self, actor: &Actor, file: &ImportFile, check_only: bool, now: jiff::Timestamp) -> Result<Plan> {
        self.require_server_admin(actor)?;
        validate::import_source(&file.source)?;
        let mut seen = BTreeSet::new();
        for (i, def) in file.resources.iter().enumerate() {
            let place = |refusal| Error::RefusedAt { at: at(i, &def.id), refusal };
            validate::resource_def(def, &|n| self.adapters().configured(n)).map_err(place)?;
            if !seen.insert(def.id.as_str()) {
                return Err(place(Refusal::invalid("id", "appears twice in the file")));
            }
        }
        self.store.transaction(|tx| {
            let steps = plan_steps(tx, file)?;
            for (i, def) in file.resources.iter().enumerate() {
                self.check_settings(tx, def).map_err(|e| match e {
                    Error::RefusedAt { at: what, refusal } => {
                        Error::RefusedAt { at: format!("{} {what}", at(i, &def.id)), refusal }
                    }
                    other => other,
                })?;
            }
            let mut plan = summarize(&steps, file.resources.len());
            for def in &file.resources {
                for d in crate::links::render_links(def, &self.policy.kind_links).dropped {
                    plan.dropped_links.push(DroppedInPlan { resource: def.id.clone(), title: d.title, why: d.why });
                }
            }
            if !check_only {
                for step in steps {
                    Self::apply(tx, actor, &file.source, step, now)?;
                }
            }
            Ok(plan)
        })
    }

    fn apply(tx: &mut dyn Tx, actor: &Actor, source: &str, step: Step, now: jiff::Timestamp) -> Result<()> {
        match step {
            Step::Create(def) => {
                let id = def.id.clone();
                tx.put_resource(Resource { def, note: String::new(), source: source.to_owned(), retired: None })?;
                log(tx, actor, now, Ev::new(EventKind::ResourceCreated, &id))
            }
            Step::Update { def, fields, unretire } => {
                let id = def.id.clone();
                let Some(mut res) = tx.resource(&id)? else {
                    return Err(
                        Refusal::new(crate::Code::UnknownResource, "resource", "vanished during the import").into()
                    );
                };
                res.def = def;
                if unretire {
                    res.retired = None;
                }
                crate::acts::drop_lost_rows(tx, &res.def)?;
                tx.put_resource(res)?;
                if !fields.is_empty() {
                    log(tx, actor, now, Ev::new(EventKind::ResourceEdited, &id).detail(fields.join(" ")))?;
                }
                if unretire {
                    log(tx, actor, now, Ev::new(EventKind::ResourceUnretired, &id))?;
                }
                Ok(())
            }
            Step::Retire(id) => {
                let Some(mut res) = tx.resource(&id)? else {
                    return Err(
                        Refusal::new(crate::Code::UnknownResource, "resource", "vanished during the import").into()
                    );
                };
                res.retired = Some(now);
                tx.put_resource(res)?;
                log(tx, actor, now, Ev::new(EventKind::ResourceRetired, &id))
            }
        }
    }
}
