//! The engine on `rustic_core`: one opened repository, answering many
//! questions from the index it loaded once.
//!
//! Opening takes the repository's location (a local path, or a `rustic_backend` scheme with its options) and
//! the password, which the caller reads from a 0600 file or the key store; this module never sees where it
//! came from. What writes: [`Engine::backup`] stores a snapshot of a tree, [`reprovision`] initialises
//! a repository that is proven absent, and [`Engine::prune`] forgets snapshots by a policy and prunes. Nothing else
//! here writes to a repository.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::panic::AssertUnwindSafe;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use rustic_backend::BackendOptions;
use rustic_core::jiff::civil::Date;
use rustic_core::jiff::{Span, Zoned};
use rustic_core::repofile::{IndexId, KeyId, Node as RepoNode, NodeType, SnapshotFile, SnapshotId};
use rustic_core::{
    BackupOptions, CheckOptions, ConfigOptions, Credentials, FileType, ForgetGroups, Grouped, IndexedFullStatus,
    KeepOptions, KeyOptions, LimitOption, LocalDestination, LsOptions, OpenStatus, PathList, PruneOptions, ReadBackend,
    ReadSubsetOption, Repository, RepositoryBackends, RepositoryOptions, RestoreOptions, RusticError,
    SnapshotGroupCriterion, SnapshotOptions,
};

use crate::engine::{
    BackupSummary, BrowseError, CheckSummary, Engine, EngineError, Keep, Node, NodeKind, PruneLimits, PruneSummary,
    RestoreStep, RestoreSummary, Retention, Slice, Snapshot, Within, check_destination,
};
use crate::leave_out;
use crate::outcome::Outcome;
use crate::sftp::{SftpBackend, SftpFailure, SftpOptions};

/// Where a repository is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// A local path, or `opendal:sftp`, `rest:https://...` and so on.
    pub repository: String,
    /// The backend's options (for `opendal:sftp`: `endpoint`, `root`, `user`,
    /// `key`, `known_hosts_strategy`).
    pub options: BTreeMap<String, String>,
}

impl Location {
    pub fn local(path: impl Into<String>) -> Location {
        Location { repository: path.into(), options: BTreeMap::new() }
    }
}

/// Set by the test helpers of this crate: no cache is made. rustic keeps one in the user's cache directory, which on a
/// Mac is `~/Library/Caches/rustic` of the person who runs the tests, and a test does not write there.
static NO_CACHE: AtomicBool = AtomicBool::new(false);

/// From here on this process makes no cache for a repository it opens.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn without_a_cache() {
    NO_CACHE.store(true, Ordering::Relaxed);
}

/// The options with which a repository is opened: rustic's own, but for the cache of a test.
fn repository_options() -> RepositoryOptions {
    RepositoryOptions::default().no_cache(cfg!(test) || NO_CACHE.load(Ordering::Relaxed))
}

/// An open repository with its index in memory.
pub struct RusticEngine {
    repo: Repository<IndexedFullStatus>,
    /// The repository's index files as they were just before the index was loaded, sorted.
    index_files: Vec<IndexId>,
    /// A backup was made through this engine: its index predates that backup's blobs and trees.
    backed_up: AtomicBool,
}

impl std::fmt::Debug for RusticEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RusticEngine").finish_non_exhaustive()
    }
}

fn fail(outcome: Outcome, detail: impl AsRef<str>) -> EngineError {
    EngineError { outcome, detail: crate::text::for_log(detail.as_ref()) }
}

/// The connection of [`RusticEngine::open_sftp`] and [`reprovision_sftp`], its refusals named.
fn connect(options: &SftpOptions) -> Result<SftpBackend, EngineError> {
    SftpBackend::connect(options).map_err(|e| {
        let outcome = match e.failure {
            SftpFailure::Options | SftpFailure::Spawn => Outcome::NotRun,
            _ => Outcome::Failed,
        };
        fail(outcome, e.to_string())
    })
}

/// What a rustic error is called. Only the kinds that mean something to a
/// front end get their own name; the rest is `failed`, with rustic's words.
fn named(error: &RusticError) -> EngineError {
    let outcome = if error.is_incorrect_password() { Outcome::WrongPassword } else { Outcome::Failed };
    fail(outcome, error.to_string())
}

impl RusticEngine {
    /// Open the repository at `location` with `password` and load its index.
    /// A location with no repository is `no-repository`; a refused password
    /// is `wrong-password`.
    pub fn open(location: &Location, password: &str) -> Result<RusticEngine, EngineError> {
        let mut options = BackendOptions::default().repository(location.repository.as_str());
        options.options = location.options.clone();
        let backends = options.to_backends().map_err(|e| named(&e))?;
        Self::open_backends(&backends, password)
    }

    /// Open the repository on an SFTP server through [`crate::sftp::SftpBackend`]: the host key is the
    /// pinned one or the connection does not come up. A connection that does not come up is `not-run` where
    /// an option was refused or `ssh` could not be started, and `failed` otherwise, with ssh's words.
    pub fn open_sftp(options: &SftpOptions, password: &str) -> Result<RusticEngine, EngineError> {
        let backends = RepositoryBackends::new(Arc::new(connect(options)?), None);
        Self::open_backends(&backends, password)
    }

    fn open_backends(backends: &RepositoryBackends, password: &str) -> Result<RusticEngine, EngineError> {
        let repo = Repository::new(&repository_options(), backends).map_err(|e| named(&e))?;
        match repo.config_id() {
            Ok(Some(_)) => {}
            Ok(None) => return Err(fail(Outcome::NoRepository, "the location holds no repository")),
            Err(e) => return Err(named(&e)),
        }
        let repo = repo.open(&Credentials::password(password)).map_err(|e| named(&e))?;
        // Listed before the index is loaded: a file written in between makes the engine look stale, never fresh.
        let mut index_files: Vec<IndexId> = repo.list::<IndexId>().map_err(|e| named(&e))?.collect();
        index_files.sort_unstable();
        let repo = repo.to_indexed().map_err(|e| named(&e))?;
        Ok(RusticEngine { repo, index_files, backed_up: AtomicBool::new(false) })
    }

    /// The snapshot file of the full id `id`; one that the repository does not list is `NotFound`.
    fn snapshot_file(&self, id: &str) -> Result<SnapshotFile, BrowseError> {
        self.repo.get_snapshot_from_str(id, |_| true).map_err(|e| match self.snapshot_ids() {
            Ok(ids) if !ids.iter().any(|known| known == id) => BrowseError::NotFound,
            Ok(_) => BrowseError::Failed(named(&e)),
            Err(listing) => BrowseError::Failed(listing),
        })
    }

    fn snapshot_ids(&self) -> Result<Vec<String>, EngineError> {
        Ok(self.repo.list::<SnapshotId>().map_err(|e| named(&e))?.map(|id| id.to_hex().to_string()).collect())
    }

    fn tree_nodes(&self, id: &rustic_core::TreeId) -> Result<Vec<RepoNode>, BrowseError> {
        Ok(self.repo.get_tree(id).map_err(|e| BrowseError::Failed(named(&e)))?.nodes)
    }

    /// The node at `path` of the snapshot `id`, `None` for the root. Walked here, name by name as bytes, so that a
    /// name that is not there is told apart from a tree that cannot be read.
    fn walk(&self, id: &str, path: &[u8]) -> Result<(SnapshotFile, Option<RepoNode>), BrowseError> {
        let snapshot = self.snapshot_file(id)?;
        let mut found: Option<RepoNode> = None;
        for name in path.split(|b| *b == b'/').filter(|n| !n.is_empty() && *n != b".") {
            let tree = match &found {
                None => snapshot.tree,
                Some(node) => node.subtree.filter(|_| node.is_dir()).ok_or(BrowseError::NotFound)?,
            };
            let next = self.tree_nodes(&tree)?.into_iter().find(|n| n.name().as_bytes() == name);
            found = Some(next.ok_or(BrowseError::NotFound)?);
        }
        Ok((snapshot, found))
    }

    /// `snapshot` and `path` as rustic's `id:path`, with `path` made relative
    /// to the snapshot root.
    fn spec(snapshot: &str, path: &str) -> Result<String, EngineError> {
        if snapshot.is_empty() || snapshot.contains(':') {
            return Err(fail(Outcome::Failed, "a snapshot is `latest`, an id or a prefix of one"));
        }
        let relative: PathBuf = Path::new(path).components().filter(|c| matches!(c, Component::Normal(_))).collect();
        if Path::new(path).components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(fail(Outcome::Failed, "a path inside a snapshot has no `..`"));
        }
        Ok(format!("{snapshot}:{}", relative.display()))
    }

    fn node(&self, snapshot: &str, path: &str) -> Result<RepoNode, EngineError> {
        self.repo.node_from_snapshot_path(&Self::spec(snapshot, path)?, |_| true).map_err(|e| named(&e))
    }

    /// Write `node` to `destination`, which the caller has checked. `None` where `go_on` gave it up.
    fn write_out(
        &self,
        node: &RepoNode,
        destination: &Path,
        go_on: &dyn Fn(RestoreStep) -> bool,
    ) -> Result<Option<RestoreSummary>, EngineError> {
        let dest = destination.to_str().ok_or_else(|| fail(Outcome::Failed, "the destination is not UTF-8"))?;
        if !go_on(RestoreStep::Planning) {
            return Ok(None);
        }
        let ls = self.repo.ls(node, &LsOptions::default()).map_err(|e| named(&e))?;
        let local = LocalDestination::new(dest, true, !node.is_dir()).map_err(|e| named(&e))?;
        let options = RestoreOptions::default();
        // A plan cut short is never written: the same no is heard again below.
        let planned = ls.clone().take_while(|_| go_on(RestoreStep::Planning));
        let plan = self.repo.prepare_restore(&options, planned, &local, false).map_err(|e| named(&e))?;
        if !go_on(RestoreStep::Writing) {
            return Ok(None);
        }
        let summary = RestoreSummary { files: plan.stats.files.restore, bytes: plan.restore_size };
        // rustic_core unwraps in the threads that read the data and write the files: a damaged pack, a connection that
        // broke or a full disk is a panic there, re-raised here once they have all ended. It is an error like any other.
        std::panic::catch_unwind(AssertUnwindSafe(|| self.repo.restore(plan, &options, ls, &local)))
            .map_err(|_| {
                fail(
                    Outcome::Failed,
                    "the restore broke off: data could not be read from the repository or written to the destination",
                )
            })?
            .map_err(|e| named(&e))?;
        Ok(Some(summary))
    }
}

fn system_time(ts: rustic_core::jiff::Timestamp) -> SystemTime {
    SystemTime::from(ts)
}

fn entry(node: &RepoNode) -> Node {
    Node {
        name: node.name().as_bytes().to_vec(),
        kind: kind(node),
        size: node.meta.size,
        mtime: node.meta.mtime.map(system_time),
    }
}

fn kind(node: &RepoNode) -> NodeKind {
    match node.node_type {
        NodeType::File => NodeKind::File,
        NodeType::Dir => NodeKind::Dir,
        NodeType::Symlink { .. } => NodeKind::Symlink,
        _ => NodeKind::Other,
    }
}

/// What [`RusticEngine::store`] is given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Tree,
    File,
}

impl RusticEngine {
    fn store(
        &self,
        tree: &Path,
        kind: Kind,
        recorded_as: &Path,
        tags: &[String],
        leave_out: &[String],
    ) -> Result<BackupSummary, EngineError> {
        if self.backed_up.load(Ordering::Relaxed) {
            return Err(fail(
                Outcome::Failed,
                "this engine has made a backup and its index does not hold what that stored: open the repository again",
            ));
        }
        if !tree.is_absolute() || tree.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(fail(Outcome::Failed, "the tree must be an absolute path without `..`"));
        }
        if !recorded_as.is_absolute()
            || recorded_as.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return Err(fail(Outcome::Failed, "the path to record must be absolute, without `..` and `.`"));
        }
        match std::fs::metadata(tree) {
            Ok(meta) if kind == Kind::Tree && meta.is_dir() => {}
            Ok(meta) if kind == Kind::File && meta.is_file() => {}
            Ok(_) if kind == Kind::Tree => return Err(fail(Outcome::Failed, "the tree is not a directory")),
            Ok(_) => return Err(fail(Outcome::Failed, "the file to store is not a regular file")),
            Err(e) => return Err(fail(Outcome::Failed, format!("cannot look at the tree: {e}"))),
        }
        let text = tree.to_str().ok_or_else(|| fail(Outcome::Failed, "the tree is not UTF-8"))?;
        // Before anything is stored, and without the pattern in the words: it is the person's.
        let globs = leave_out::globs(tree, leave_out).map_err(|number| {
            fail(Outcome::Failed, format!("pattern {number} of what the backup leaves out cannot be read"))
        })?;
        let paths = PathList::from_string(text)
            .map_err(|e| named(&e))?
            .sanitize()
            .map_err(|e| fail(Outcome::Failed, e.to_string()))?;
        let mut options = SnapshotOptions::default();
        for tag in tags {
            options = options.add_tags(tag).map_err(|e| named(&e))?;
        }
        let snapshot = options.to_snapshot().map_err(|e| named(&e))?;
        // set before the backup, not after: one that fails half-way has stored blobs this index lacks as well
        self.backed_up.store(true, Ordering::Relaxed);
        let mut backup_options = BackupOptions::default();
        backup_options.excludes.globs = globs;
        if recorded_as != tree {
            backup_options.as_path = Some(recorded_as.to_path_buf());
        }
        let stored = self.repo.backup(&backup_options, &paths, snapshot).map_err(|e| named(&e))?;
        let summary =
            stored.summary.as_ref().ok_or_else(|| fail(Outcome::Failed, "the stored snapshot has no summary"))?;
        Ok(BackupSummary {
            snapshot: stored.id.to_hex().to_string(),
            added_bytes: summary.data_added,
            unreadable: summary.error_count,
            files: summary.total_files_processed,
            bytes: summary.total_bytes_processed,
        })
    }
}

impl Engine for RusticEngine {
    fn snapshots(&self) -> Result<Vec<Snapshot>, EngineError> {
        let mut all = self.repo.get_all_snapshots().map_err(|e| named(&e))?;
        all.sort_by_key(|s| s.time.timestamp());
        Ok(all
            .into_iter()
            .map(|s| Snapshot {
                id: s.id.to_hex().to_string(),
                time: SystemTime::from(s.time.timestamp()),
                host: s.hostname.clone(),
                paths: s.paths.iter().map(ToString::to_string).collect(),
                tags: s.tags.iter().map(ToString::to_string).collect(),
                unreadable: s.summary.as_ref().map(|sum| sum.error_count).filter(|n| *n > 0),
                files: s.summary.as_ref().map(|sum| sum.total_files_processed),
                bytes: s.summary.as_ref().map(|sum| sum.total_bytes_processed),
            })
            .collect())
    }

    fn list(&self, snapshot: &str, dir: &str) -> Result<Vec<Node>, EngineError> {
        let node = self.node(snapshot, dir)?;
        let Some(tree_id) = node.subtree else {
            return Err(fail(Outcome::Failed, "not a directory"));
        };
        let tree = self.repo.get_tree(&tree_id).map_err(|e| named(&e))?;
        Ok(tree.nodes.iter().map(entry).collect())
    }

    fn resolve(&self, snapshot: &str) -> Result<String, BrowseError> {
        if snapshot == "latest" {
            return match self.repo.get_snapshot_from_str(snapshot, |_| true) {
                Ok(found) => Ok(found.id.to_hex().to_string()),
                Err(e) => match self.snapshot_ids() {
                    Ok(ids) if ids.is_empty() => Err(BrowseError::NotFound),
                    Ok(_) => Err(BrowseError::Failed(named(&e))),
                    Err(listing) => Err(BrowseError::Failed(listing)),
                },
            };
        }
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        if snapshot.is_empty() || snapshot.len() > 64 || !snapshot.bytes().all(hex) {
            return Err(BrowseError::NotFound);
        }
        // A full id names itself: its file is looked for when it is read.
        if snapshot.len() == 64 {
            return Ok(snapshot.to_owned());
        }
        let ids = self.snapshot_ids().map_err(BrowseError::Failed)?;
        let mut matching = ids.into_iter().filter(|id| id.starts_with(snapshot));
        match (matching.next(), matching.next()) {
            (Some(one), None) => Ok(one),
            _ => Err(BrowseError::NotFound),
        }
    }

    fn directory(&self, id: &str, path: &[u8]) -> Result<Vec<Node>, BrowseError> {
        let (snapshot, node) = self.walk(id, path)?;
        let tree = match node {
            None => snapshot.tree,
            Some(node) => node.subtree.filter(|_| node.is_dir()).ok_or(BrowseError::NotFound)?,
        };
        Ok(self.tree_nodes(&tree)?.iter().map(entry).collect())
    }

    fn read_at(&self, id: &str, path: &[u8], offset: u64, length: usize) -> Result<Slice, BrowseError> {
        let (_, node) = self.walk(id, path)?;
        let node = node.filter(RepoNode::is_file).ok_or(BrowseError::NotFound)?;
        let size = node.meta.size;
        let failed = |e: Box<RusticError>| BrowseError::Failed(named(&e));
        let bytes = match usize::try_from(offset) {
            Ok(start) if offset < size => {
                let file = self.repo.open_file(&node).map_err(failed)?;
                self.repo.read_file_at(&file, start, length).map_err(failed)?.to_vec()
            }
            _ => Vec::new(),
        };
        Ok(Slice { bytes, size })
    }

    fn stale(&self) -> bool {
        let Ok(now) = self.repo.list::<IndexId>() else { return true };
        let mut now: Vec<IndexId> = now.collect();
        now.sort_unstable();
        now != self.index_files
    }

    fn dump(&self, snapshot: &str, path: &str, out: &mut dyn Write) -> Result<u64, EngineError> {
        let node = self.node(snapshot, path)?;
        if !node.is_file() {
            return Err(fail(Outcome::Failed, "not a regular file"));
        }
        let mut counted = Counting { inner: out, bytes: 0 };
        self.repo.dump(&node, &mut counted).map_err(|e| named(&e))?;
        Ok(counted.bytes)
    }

    fn restore(&self, snapshot: &str, path: &str, destination: &Path) -> Result<RestoreSummary, EngineError> {
        check_destination(destination).map_err(|e| fail(Outcome::Failed, e.to_string()))?;
        let node = self.node(snapshot, path)?;
        // nothing gives it up
        self.write_out(&node, destination, &|_| true)?.ok_or_else(|| fail(Outcome::Failed, "the restore was given up"))
    }

    fn restore_while(
        &self,
        id: &str,
        path: &[u8],
        destination: &Path,
        go_on: &dyn Fn(RestoreStep) -> bool,
    ) -> Result<Option<RestoreSummary>, EngineError> {
        check_destination(destination).map_err(|e| fail(Outcome::Failed, e.to_string()))?;
        let node = match self.walk(id, path) {
            Ok((_, Some(node))) => node,
            // the root has no node of its own in the walk
            Ok((_, None)) => self.node(id, "")?,
            Err(BrowseError::NotFound) => {
                return Err(fail(Outcome::Failed, "the snapshot has nothing at that path"));
            }
            Err(BrowseError::Failed(e)) => return Err(e),
        };
        self.write_out(&node, destination, go_on)
    }

    fn backup_as(
        &self,
        tree: &Path,
        recorded_as: &Path,
        tags: &[String],
        leave_out: &[String],
    ) -> Result<BackupSummary, EngineError> {
        self.store(tree, Kind::Tree, recorded_as, tags, leave_out)
    }

    fn backup_file(&self, file: &Path, tags: &[String]) -> Result<BackupSummary, EngineError> {
        self.store(file, Kind::File, file, tags, &[])
    }

    fn prune(&self, retention: &Retention, limits: &PruneLimits, dry_run: bool) -> Result<PruneSummary, EngineError> {
        if retention.is_empty() {
            return Err(fail(Outcome::Failed, "no retention policy is set: nothing is forgotten without one"));
        }
        if retention.has_zero() {
            return Err(fail(Outcome::Failed, "a retention rule of 0 would keep nothing of what it governs"));
        }
        if retention.has_two_withins() {
            return Err(fail(Outcome::Failed, "keep_within and keep_within_days are one rule written twice: set one"));
        }
        let mut keep = keep_options(retention)?;
        let snapshots = self.repo.get_all_snapshots().map_err(|e| named(&e))?;
        // by host and path (not by label or tag): the snapshots of one tree are one history
        let criterion = SnapshotGroupCriterion::default();
        let grouped = Grouped::from_items(snapshots, criterion);
        if let Some(within) = retention.keep_within {
            keep = keep.keep_ids(kept_within(&grouped, within));
        }
        let groups = ForgetGroups::from_grouped_snapshots_with_retention(grouped, &keep, &Zoned::now())
            .map_err(|e| named(&e))?;
        let mut forgotten = Vec::new();
        let mut kept = 0;
        for group in groups.0 {
            for item in group.items {
                if item.keep {
                    kept += 1;
                } else {
                    forgotten.push((item.snapshot.time.timestamp(), item.snapshot.id));
                }
            }
        }
        forgotten.sort_by_key(|(time, _)| *time);
        let ids: Vec<_> = forgotten.into_iter().map(|(_, id)| id).collect();
        let listed: Vec<String> = ids.iter().map(|id| id.to_hex().to_string()).collect();
        if dry_run {
            return Ok(PruneSummary { forgotten: listed, kept, reclaimable_bytes: 0, dry_run: true });
        }
        if !ids.is_empty() {
            self.repo.delete_snapshots(&ids).map_err(|e| named(&e))?;
        }
        // rustic's own default: what no snapshot uses is marked first and removed by a later prune, a day on
        let mut options = PruneOptions::default().keep_marked(Span::new().hours(23));
        if let Some(bytes) = limits.max_repack {
            // by size in bytes: without one the engine's own bound stands
            options = options.max_repack(LimitOption::from_str(&format!("{bytes}b")).map_err(|e| named(&e))?);
        }
        let plan = self.repo.prune_plan(&options).map_err(|e| named(&e))?;
        let reclaimable_bytes = plan.stats.size_sum().unused;
        self.repo.prune(&options, plan).map_err(|e| named(&e))?;
        Ok(PruneSummary { forgotten: listed, kept, reclaimable_bytes, dry_run: false })
    }

    fn check(&self, read_subset: Option<(u32, u32)>) -> Result<CheckSummary, EngineError> {
        let mut options = CheckOptions::default();
        if let Some((n, m)) = read_subset {
            if m == 0 || n == 0 || n > m {
                return Err(fail(Outcome::Failed, "a read subset is n of m with 1 <= n <= m"));
            }
            // rustic counts its parts from 0
            options = options.read_data(true).read_data_subset(ReadSubsetOption::IdSubSet((n - 1, m)));
        }
        let results = self.repo.check(options).map_err(|e| named(&e))?;
        let (mut errors, mut warnings) = (Vec::new(), Vec::new());
        for (level, finding) in results.0 {
            let text = crate::text::for_log(&finding.to_string());
            // the level's type is not exported by rustic_core: its name is
            if format!("{level:?}") == "Error" { errors.push(text) } else { warnings.push(text) }
        }
        Ok(CheckSummary { errors, warnings, read_subset })
    }
}

/// The ids of the snapshots a duration keeps, as restic decides it and not as the engine's own `keep_within` does: in
/// each group the newest snapshot's time is counted back by the years and months (a day the shorter month does not have
/// falls into the next month, as in Go, so 1 month before 31 March is 2 March) and then by the days and hours, and a
/// snapshot is kept if it is after that. The engine adds the span to each snapshot instead and clamps to the end of a
/// shorter month, which forgets a snapshot 29 days old for a `1m` counted from 29 February.
fn kept_within(grouped: &Grouped<SnapshotFile>, within: Within) -> Vec<String> {
    let mut kept = Vec::new();
    for group in &grouped.groups {
        let Some(newest) = group.items.iter().map(|sn| &sn.time).max() else { continue };
        let cutoff = before(newest, within);
        kept.extend(
            group
                .items
                .iter()
                .filter(|sn| cutoff.as_ref().is_none_or(|cutoff| sn.time > *cutoff))
                .map(|sn| sn.id.to_hex().to_string()),
        );
    }
    kept
}

/// `newest` counted back by `within`; `None` where that is before the calendar begins: every snapshot is within.
fn before(newest: &Zoned, within: Within) -> Option<Zoned> {
    let date = newest.date();
    let months = i64::from(date.year()) * 12 + i64::from(date.month())
        - 1
        - i64::from(within.years) * 12
        - i64::from(within.months);
    let first =
        Date::new(i16::try_from(months.div_euclid(12)).ok()?, i8::try_from(months.rem_euclid(12) + 1).ok()?, 1).ok()?;
    let day = first.checked_add(Span::new().try_days(i64::from(date.day()) - 1 - i64::from(within.days)).ok()?).ok()?;
    let back = day.to_datetime(newest.time()).to_zoned(newest.time_zone().clone()).ok()?;
    back.checked_sub(Span::new().try_hours(i64::from(within.hours)).ok()?).ok()
}

/// The rules of a policy as rustic's `KeepOptions`.
fn keep_options(retention: &Retention) -> Result<KeepOptions, EngineError> {
    let count = |n: Option<Keep>| {
        n.map(|keep| match keep {
            Keep::Count(n) => i32::try_from(n).unwrap_or(i32::MAX),
            Keep::Unlimited => -1,
        })
    };
    let mut keep = KeepOptions::default()
        .keep_last(count(retention.keep_last))
        .keep_hourly(count(retention.keep_hourly))
        .keep_daily(count(retention.keep_daily))
        .keep_weekly(count(retention.keep_weekly))
        .keep_monthly(count(retention.keep_monthly))
        .keep_yearly(count(retention.keep_yearly));
    match retention.keep_within_days {
        Some(Keep::Count(days)) => {
            let span = Span::new().try_days(i64::from(days)).map_err(|e| fail(Outcome::Failed, e.to_string()))?;
            keep = keep.keep_within(Some(span));
        }
        // every snapshot made within no limit of the newest is every snapshot
        Some(Keep::Unlimited) => keep = keep.keep_last(Some(-1)),
        None => {}
    }
    Ok(keep)
}

/// What [`reprovision`] found and did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reprovisioned {
    /// The location held nothing: a repository was made.
    Initialised,
    /// The location holds a repository's config already: nothing was written, and the password was not tried.
    Exists,
    /// The location held nothing and none was made: [`find`] and [`find_sftp`] only look.
    Absent,
}

/// Why [`reprovision`] has no answer: the outcome and the words, as an [`EngineError`] has them, and what is known of
/// the location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReprovisionError {
    pub outcome: Outcome,
    pub detail: String,
    /// The location could not be looked at (unreachable, a refused host key or key, a directory that cannot be read):
    /// nothing is known of what it holds. `false` is a location that was looked at and is neither a repository nor
    /// empty, an initialisation that failed, or an option that was refused before anything was tried.
    pub unseen: bool,
}

impl std::fmt::Display for ReprovisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.outcome, self.detail)
    }
}

impl std::error::Error for ReprovisionError {}

fn seen(error: EngineError) -> ReprovisionError {
    ReprovisionError { outcome: error.outcome, detail: error.detail, unseen: false }
}

fn unseen(error: EngineError) -> ReprovisionError {
    ReprovisionError { outcome: error.outcome, detail: error.detail, unseen: true }
}

/// How many entries a directory holds; `None` if it is not there. A directory that cannot be looked at is an
/// error, never an empty one.
fn entries_in(dir: &Path) -> Result<Option<usize>, EngineError> {
    let listing = match std::fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(Outcome::Failed, format!("cannot look at the repository's directory: {e}"))),
    };
    let mut count = 0;
    for entry in listing {
        entry.map_err(|e| fail(Outcome::Failed, format!("cannot look at the repository's directory: {e}")))?;
        count += 1;
    }
    Ok(Some(count))
}

/// Initialise the repository at `location` with `password`, only if it is proven absent: its `config` is not
/// there, and neither is anything else of a repository (keys, snapshots, index, data), and its directory
/// holds nothing at all or is not there. A location that cannot be looked at (unreachable, refused, not a
/// directory) is not proven absent: it is `failed` (and [`ReprovisionError::unseen`]), and nothing is written. Where a
/// repository is there, nothing is written either ([`Reprovisioned::Exists`]).
pub fn reprovision(location: &Location, password: &str) -> Result<Reprovisioned, ReprovisionError> {
    reprovision_or_find(location, password, true)
}

/// [`reprovision`] that never makes the repository: where it is proven absent the answer is [`Reprovisioned::Absent`].
/// For a machine that is not the repository's writer.
pub fn find(location: &Location, password: &str) -> Result<Reprovisioned, ReprovisionError> {
    reprovision_or_find(location, password, false)
}

fn reprovision_or_find(location: &Location, password: &str, make: bool) -> Result<Reprovisioned, ReprovisionError> {
    let mut options = BackendOptions::default().repository(location.repository.as_str());
    options.options = location.options.clone();
    let backends = options.to_backends().map_err(|e| seen(named(&e)))?;
    // A plain path is a directory this process can look at itself; other schemes only through the backend.
    let local = location.repository.starts_with('/').then(|| PathBuf::from(&location.repository));
    let entries = local.map(|dir| move || entries_in(&dir));
    reprovision_backends(&backends, password, entries.as_ref().map(|f| f as &dyn Fn() -> _), make)
}

/// [`reprovision`] on an SFTP server, through [`SftpBackend`]; the connection's refusals are named as
/// [`RusticEngine::open_sftp`] names them.
pub fn reprovision_sftp(options: &SftpOptions, password: &str) -> Result<Reprovisioned, ReprovisionError> {
    reprovision_sftp_or_find(options, password, true)
}

/// [`find`] on an SFTP server.
pub fn find_sftp(options: &SftpOptions, password: &str) -> Result<Reprovisioned, ReprovisionError> {
    reprovision_sftp_or_find(options, password, false)
}

fn reprovision_sftp_or_find(
    options: &SftpOptions,
    password: &str,
    make: bool,
) -> Result<Reprovisioned, ReprovisionError> {
    // `not-run` is an option that was refused, or `ssh` that did not start: the server was never asked.
    let connected = connect(options).map_err(|e| if e.outcome == Outcome::NotRun { seen(e) } else { unseen(e) });
    let backend = Arc::new(connected?);
    let probe = backend.clone();
    let entries = move || probe.entries_in_root().map_err(|e| named(&e));
    reprovision_backends(&RepositoryBackends::new(backend, None), password, Some(&entries), make)
}

fn reprovision_backends(
    backends: &RepositoryBackends,
    password: &str,
    entries: Option<&dyn Fn() -> Result<Option<usize>, EngineError>>,
    make: bool,
) -> Result<Reprovisioned, ReprovisionError> {
    let repo = Repository::new(&repository_options(), backends).map_err(|e| seen(named(&e)))?;
    match repo.config_id() {
        Ok(Some(_)) => return Ok(Reprovisioned::Exists),
        Ok(None) => {}
        Err(e) => return Err(unseen(named(&e))),
    }
    let refuse = |what: &str, count: usize| {
        fail(
            Outcome::Failed,
            format!(
                "no repository config, but {count} {what}: a lost config beside surviving files, or the wrong \
                 place. Nothing is initialised over it"
            ),
        )
    };
    let backend = backends.repository();
    for (tpe, what) in [
        (FileType::Key, "keys"),
        (FileType::Snapshot, "snapshot files"),
        (FileType::Index, "index files"),
        (FileType::Pack, "pack files"),
    ] {
        let held = backend.list(tpe).map_err(|e| unseen(named(&e)))?.len();
        if held > 0 {
            return Err(seen(refuse(what, held)));
        }
    }
    if let Some(entries) = entries
        && let Some(held) = entries().map_err(unseen)?
        && held > 0
    {
        return Err(seen(refuse("entries in its directory", held)));
    }
    if !make {
        return Ok(Reprovisioned::Absent);
    }
    repo.init(&Credentials::password(password), &KeyOptions::default(), &ConfigOptions::default())
        .map_err(|e| seen(named(&e)))?;
    Ok(Reprovisioned::Initialised)
}

/// The newest snapshot of a repository that was taken over, as it is recorded. Another program's snapshot has what that
/// program wrote: `program_version` is empty where it wrote none (restic records it since 0.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newest {
    pub id: String,
    pub time: SystemTime,
    pub host: String,
    pub paths: Vec<String>,
    pub tags: Vec<String>,
    pub program_version: String,
}

/// What [`adopt`] found and did. No value of a key or of a password: a key is named by its id, the hash of its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adopted {
    /// The repository's id and format version.
    pub repository: String,
    pub version: u32,
    /// The ids of the keys before and after, sorted.
    pub keys_before: Vec<String>,
    pub keys_after: Vec<String>,
    /// The key the old password opened.
    pub old_key: String,
    /// The key preserve's password opens.
    pub own_key: String,
    /// The key this run added, where preserve's password did not open the repository yet.
    pub added: Option<String>,
    /// The key this run deleted: the old key, with `retire`, where it is not preserve's own.
    pub deleted: Option<String>,
    /// How many snapshots the repository holds, and the newest.
    pub snapshots: u64,
    pub newest: Option<Newest>,
    /// The snapshot the next backup of the path asked for would take as its parent (same host, same path), where a path
    /// was asked for.
    pub parent: Option<String>,
}

/// Take over the repository at `location`, which `old` opens, for the password `own`. Never initialises. Where `own` opens
/// no key yet, it adds one (`rustic_core`'s `add_key`), and goes on only once `own` alone opens the repository. With
/// `retire`, and only then, it deletes the key `old` opened, unless that is the key `own` opens, and finds that `old`
/// opens nothing any more. No other key is touched. A second run adds nothing.
///
/// `next` is the path whose next backup the answer is about (its `parent`).
///
/// # Errors
///
/// `no-repository` where the location holds none, `wrong-password` where `old` opens no key (nothing was changed), else
/// the engine's own outcome. Where a step after the first write fails, the words say what was done.
pub fn adopt(
    location: &Location,
    old: &str,
    own: &str,
    retire: bool,
    next: Option<&Path>,
) -> Result<Adopted, EngineError> {
    let mut options = BackendOptions::default().repository(location.repository.as_str());
    options.options = location.options.clone();
    let backends = options.to_backends().map_err(|e| named(&e))?;
    adopt_backends(&backends, old, own, retire, next)
}

/// [`adopt`] on an SFTP server, through [`SftpBackend`].
pub fn adopt_sftp(
    options: &SftpOptions,
    old: &str,
    own: &str,
    retire: bool,
    next: Option<&Path>,
) -> Result<Adopted, EngineError> {
    let backends = RepositoryBackends::new(Arc::new(connect(options)?), None);
    adopt_backends(&backends, old, own, retire, next)
}

fn adopt_backends(
    backends: &RepositoryBackends,
    old: &str,
    own: &str,
    retire: bool,
    next: Option<&Path>,
) -> Result<Adopted, EngineError> {
    let open = |password: &str| -> Result<Repository<OpenStatus>, EngineError> {
        let repo = Repository::new(&repository_options(), backends).map_err(|e| named(&e))?;
        match repo.config_id() {
            Ok(Some(_)) => {}
            Ok(None) => return Err(fail(Outcome::NoRepository, "the location holds no repository")),
            Err(e) => return Err(named(&e)),
        }
        repo.open(&Credentials::password(password)).map_err(|e| named(&e))
    };
    let keys = |repo: &Repository<OpenStatus>| -> Result<Vec<String>, EngineError> {
        let mut ids: Vec<String> =
            repo.list::<KeyId>().map_err(|e| named(&e))?.map(|id| id.to_hex().to_string()).collect();
        ids.sort_unstable();
        Ok(ids)
    };
    let key_of = |repo: &Repository<OpenStatus>| {
        (*repo.key_id()).ok_or_else(|| fail(Outcome::Failed, "the repository was opened without a key id"))
    };

    // Nothing is changed before the old password has opened a key.
    let by_old = open(old)?;
    let old_key = key_of(&by_old)?;
    let keys_before = keys(&by_old)?;

    let (by_own, added) = match open(own) {
        Ok(repo) => (repo, None),
        Err(e) if e.outcome == Outcome::WrongPassword => {
            let id = by_old.add_key(own, &KeyOptions::default()).map_err(|e| named(&e))?;
            let repo = open(own).map_err(|e| {
                fail(
                    Outcome::Failed,
                    format!(
                        "preserve's key {} was added and preserve's password does not open the repository with it: {}",
                        id.to_hex().as_str(),
                        e.detail
                    ),
                )
            })?;
            (repo, Some(id))
        }
        Err(e) => return Err(e),
    };
    let own_key = key_of(&by_own)?;
    if let Some(id) = added
        && id != own_key
    {
        return Err(fail(Outcome::Failed, "preserve's password opens another key than the one that was added"));
    }

    // The old key goes only through a repository opened with preserve's key: no program deletes the key it is using.
    let deleted = if retire && old_key != own_key {
        by_own.delete_key(&old_key).map_err(|e| named(&e))?;
        let done =
            |what: &str| fail(Outcome::Failed, format!("key {} was deleted, and {what}", old_key.to_hex().as_str()));
        match open(old) {
            Err(e) if e.outcome == Outcome::WrongPassword => {}
            Ok(_) => return Err(done("the old password still opens the repository")),
            Err(e) => return Err(done(&format!("the old password could not be tried: {}", e.detail))),
        }
        if key_of(&open(own).map_err(|e| done(&format!("preserve's password no longer opens it: {}", e.detail)))?)?
            != own_key
        {
            return Err(done("preserve's password opens another key"));
        }
        Some(old_key)
    } else {
        None
    };

    let mut snapshots = by_own.get_all_snapshots().map_err(|e| named(&e))?;
    snapshots.sort_by_key(|s| s.time.timestamp());
    let hex = |id: KeyId| id.to_hex().to_string();
    let parent = match next {
        None => None,
        Some(path) => {
            let host = SnapshotOptions::default().to_snapshot().map_err(|e| named(&e))?.hostname;
            let wanted = path.to_str().map(str::to_owned);
            snapshots
                .iter()
                .rev()
                .find(|s| {
                    s.hostname == host
                        && s.label.is_empty()
                        && wanted.as_deref().is_some_and(|w| s.paths.iter().map(ToString::to_string).eq([w.to_owned()]))
                })
                .map(|s| s.id.to_hex().to_string())
        }
    };
    let newest = snapshots.last().map(|s| Newest {
        id: s.id.to_hex().to_string(),
        time: SystemTime::from(s.time.timestamp()),
        host: s.hostname.clone(),
        paths: s.paths.iter().map(ToString::to_string).collect(),
        tags: s.tags.iter().map(ToString::to_string).collect(),
        program_version: s.program_version.clone(),
    });
    Ok(Adopted {
        repository: by_own.config().id.to_hex().to_string(),
        version: by_own.config().version,
        keys_before,
        keys_after: keys(&by_own)?,
        old_key: hex(old_key),
        own_key: hex(own_key),
        added: added.map(hex),
        deleted: deleted.map(hex),
        snapshots: snapshots.len() as u64,
        newest,
        parent,
    })
}

struct Counting<'a> {
    inner: &'a mut dyn Write,
    bytes: u64,
}

impl Write for Counting<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::make_repository;

    /// Files and directories of a test get their modes explicitly, never from the umask.
    fn put(path: impl AsRef<std::path::Path>, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path.as_ref(), bytes)?;
        fs::set_permissions(path.as_ref(), fs::Permissions::from_mode(0o644))
    }

    fn mkdir(path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir(path.as_ref())?;
        fs::set_permissions(path.as_ref(), fs::Permissions::from_mode(0o755))
    }

    fn mkdir_all(path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let mut missing = Vec::new();
        let mut at = Some(path.as_ref());
        while let Some(p) = at.filter(|p| !p.exists()) {
            missing.push(p.to_path_buf());
            at = p.parent();
        }
        missing.into_iter().rev().try_for_each(mkdir)
    }

    const PASSWORD: &str = "test-password";

    /// The fixture is made and opened once for all read-only tests: in a debug build, deriving the key
    /// and building the index costs seconds each time. Tests write only to their own scratch directory.
    struct Fixture {
        repo: PathBuf,
        source: PathBuf,
        big: Vec<u8>,
        engine: RusticEngine,
        scratch_root: PathBuf,
        /// The clock before and after the one backup.
        backed_up: (SystemTime, SystemTime),
    }

    impl Fixture {
        /// A fresh empty directory of this test's own.
        fn scratch(&self, name: &str) -> PathBuf {
            let dir = self.scratch_root.join(name);
            mkdir(&dir).unwrap();
            dir
        }
    }

    /// A tree of three files (one of a few chunks) in a throwaway repository.
    fn fixture() -> &'static Fixture {
        static FIXTURE: std::sync::OnceLock<Fixture> = std::sync::OnceLock::new();
        FIXTURE.get_or_init(|| {
            let root = crate::testing::process_dir().canonicalize().unwrap();
            let source = root.join("src");
            mkdir_all(source.join("d/e")).unwrap();
            put(source.join("a.txt"), "hello\n").unwrap();
            put(source.join("d/b.txt"), "b").unwrap();
            // not compressible, several chunks: a simple xorshift stream
            let mut x: u64 = 0x2545_f491_4f6c_dd1d;
            let big: Vec<u8> = (0..2 * 1024 * 1024)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    (x >> 24) as u8
                })
                .collect();
            put(source.join("d/e/big.bin"), &big).unwrap();
            let repo = root.join("repo");
            let before = SystemTime::now();
            make_repository(&repo, PASSWORD, &source);
            let backed_up = (before, SystemTime::now());
            let scratch_root = root.join("scratch");
            mkdir(&scratch_root).unwrap();
            let engine = RusticEngine::open(&Location::local(repo.to_str().unwrap()), PASSWORD).unwrap();
            Fixture { repo, source, big, engine, scratch_root, backed_up }
        })
    }

    fn inside(f: &Fixture, rel: &str) -> String {
        f.source.join(rel).to_str().unwrap().to_owned()
    }

    #[test]
    fn snapshots_lists_the_one_snapshot_with_its_paths_and_a_recent_time() {
        let f = fixture();
        let snapshots = f.engine.snapshots().unwrap();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].paths, vec![f.source.to_str().unwrap().to_owned()]);
        assert_eq!(snapshots[0].id.len(), 64);
        // the time of the backup, however long ago another test made the fixture
        let (before, after) = f.backed_up;
        assert!((before..=after).contains(&snapshots[0].time), "{:?} not in {before:?}..{after:?}", snapshots[0].time);
    }

    #[test]
    fn list_gives_the_direct_children_with_kind_size_and_mtime() {
        let f = fixture();
        let engine = &f.engine;
        let mut top = engine.list("latest", &inside(f, "")).unwrap();
        top.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = top.iter().map(|n| (std::str::from_utf8(&n.name).unwrap(), n.kind)).collect();
        assert_eq!(names, vec![("a.txt", NodeKind::File), ("d", NodeKind::Dir)]);
        assert_eq!(top[0].size, 6);
        assert!(top[0].mtime.is_some());
        let sub = engine.list("latest", &inside(f, "d")).unwrap();
        assert_eq!(sub.len(), 2);
        assert!(sub.iter().any(|n| n.name == b"e" && n.kind == NodeKind::Dir));
        // a snapshot's id (and a prefix of it) names it as well as `latest`
        let id = engine.snapshots().unwrap().remove(0).id;
        assert_eq!(engine.list(&id, &inside(f, "")).unwrap().len(), 2);
        assert_eq!(engine.list(&id[..8], &inside(f, "")).unwrap().len(), 2);
    }

    #[test]
    fn dump_writes_the_file_and_counts_the_bytes() {
        let f = fixture();
        let engine = &f.engine;
        let mut out = Vec::new();
        assert_eq!(engine.dump("latest", &inside(f, "a.txt"), &mut out).unwrap(), 6);
        assert_eq!(out, b"hello\n");
        let mut big = Vec::new();
        engine.dump("latest", &inside(f, "d/e/big.bin"), &mut big).unwrap();
        assert!(big == f.big, "a file of several chunks comes back byte for byte");
    }

    #[test]
    fn a_missing_path_a_directory_a_bad_snapshot_and_dotdot_are_failures_not_panics() {
        let f = fixture();
        let engine = &f.engine;
        let mut out = Vec::new();
        for (snapshot, path) in [
            ("latest", inside(f, "nope")),
            ("latest", inside(f, "d")),
            ("zzzzzzzz", inside(f, "")),
            ("la:test", inside(f, "")),
            ("latest", format!("{}/../x", f.source.display())),
        ] {
            let err = engine.dump(snapshot, &path, &mut out).unwrap_err();
            assert_eq!(err.outcome, Outcome::Failed, "{snapshot} {path}");
        }
        assert!(out.is_empty());
        assert_eq!(engine.list("latest", &inside(f, "a.txt")).unwrap_err().outcome, Outcome::Failed);
    }

    #[test]
    fn restore_of_a_directory_gives_back_the_tree_and_a_file_the_file() {
        let f = fixture();
        let scratch = f.scratch("restore_of_a_directory_gives_back_the_tr");
        let engine = &f.engine;
        let dest = scratch.join("tree");
        let summary = engine.restore("latest", &inside(f, ""), &dest).unwrap();
        assert_eq!(summary.files, 3);
        assert_eq!(summary.bytes, 6 + 1 + f.big.len() as u64);
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"hello\n");
        assert_eq!(fs::read(dest.join("d/b.txt")).unwrap(), b"b");
        assert!(fs::read(dest.join("d/e/big.bin")).unwrap() == f.big);

        let file = scratch.join("one.txt");
        let summary = engine.restore("latest", &inside(f, "a.txt"), &file).unwrap();
        assert_eq!(summary.files, 1);
        assert_eq!(fs::read(&file).unwrap(), b"hello\n");
    }

    #[test]
    fn restore_never_overwrites_and_wants_an_absolute_destination() {
        let f = fixture();
        let scratch = f.scratch("restore_never_overwrites_and_wants_an_ab");
        let engine = &f.engine;
        let existing = scratch.join("exists.txt");
        put(&existing, "mine").unwrap();
        assert_eq!(engine.restore("latest", &inside(f, "a.txt"), &existing).unwrap_err().outcome, Outcome::Failed);
        assert_eq!(fs::read(&existing).unwrap(), b"mine");
        let full = scratch.join("full");
        mkdir(&full).unwrap();
        put(full.join("x"), "mine").unwrap();
        assert!(engine.restore("latest", &inside(f, ""), &full).is_err());
        assert_eq!(fs::read(full.join("x")).unwrap(), b"mine");
        assert!(!full.join("a.txt").exists());
        for bad in ["rel/dir", "/tmp/../etc/x"] {
            assert!(engine.restore("latest", &inside(f, ""), Path::new(bad)).is_err(), "{bad}");
        }
        // an empty directory is fine
        let empty = scratch.join("empty");
        mkdir(&empty).unwrap();
        engine.restore("latest", &inside(f, ""), &empty).unwrap();
        assert!(empty.join("a.txt").exists());
    }

    #[test]
    fn a_restore_given_up_before_the_writing_leaves_no_file_and_the_root_of_a_snapshot_is_a_path_too() {
        let f = fixture();
        let scratch = f.scratch("a_restore_given_up_before_the_writing_le");
        let engine = &f.engine;
        let id = engine.resolve("latest").unwrap();
        let tree = inside(f, "");
        for (name, no_at) in [("planning", RestoreStep::Planning), ("writing", RestoreStep::Writing)] {
            let dest = scratch.join(name);
            let given_up = engine.restore_while(&id, tree.as_bytes(), &dest, &|step| step != no_at).unwrap();
            assert_eq!(given_up, None, "{name}");
            for file in ["a.txt", "d/b.txt", "d/e/big.bin"] {
                assert!(!dest.join(file).exists(), "{name}: {file}");
            }
        }
        let whole = scratch.join("whole");
        let summary = engine.restore_while(&id, b"", &whole, &|_| true).unwrap().unwrap();
        assert_eq!(summary.files, 3);
        assert_eq!(fs::read(whole.join(tree.trim_start_matches('/')).join("a.txt")).unwrap(), b"hello\n");
        // what is there stays
        let err = engine.restore_while(&id, b"", &whole, &|_| true).unwrap_err();
        assert_eq!(err.outcome, Outcome::Failed, "{err}");
    }

    #[test]
    fn a_wrong_password_and_a_location_without_a_repository_have_their_own_names() {
        let f = fixture();
        let scratch = f.scratch("a_wrong_password_and_a_location_without_");
        let err = RusticEngine::open(&Location::local(f.repo.to_str().unwrap()), "not the password").unwrap_err();
        assert_eq!(err.outcome, Outcome::WrongPassword, "{err}");
        let empty = scratch.join("empty-dir");
        mkdir(&empty).unwrap();
        let err = RusticEngine::open(&Location::local(empty.to_str().unwrap()), PASSWORD).unwrap_err();
        assert_eq!(err.outcome, Outcome::NoRepository, "{err}");
        let err =
            RusticEngine::open(&Location::local(scratch.join("missing").to_str().unwrap()), PASSWORD).unwrap_err();
        assert!(matches!(err.outcome, Outcome::NoRepository | Outcome::Failed), "{err}");
    }

    #[test]
    fn opening_reads_only_the_repository_is_byte_for_byte_unchanged() {
        let f = fixture();
        let scratch = f.scratch("opening_reads_only_the_repository_is_byt");
        let before = tree_listing(&f.repo);
        let engine = RusticEngine::open(&Location::local(f.repo.to_str().unwrap()), PASSWORD).unwrap();
        let _ = engine.snapshots().unwrap();
        let _ = engine.list("latest", &inside(f, "")).unwrap();
        engine.dump("latest", &inside(f, "a.txt"), &mut Vec::new()).unwrap();
        engine.restore("latest", &inside(f, ""), &scratch.join("r")).unwrap();
        drop(engine);
        assert_eq!(tree_listing(&f.repo), before);
    }

    fn is_root() -> bool {
        // SAFETY: `geteuid` has no arguments and cannot fail.
        unsafe { libc::geteuid() == 0 }
    }

    /// A throwaway repository made through `reprovision`, opened for writing.
    fn made(dir: &Path) -> (PathBuf, RusticEngine) {
        let repo = dir.join("repo");
        let location = Location::local(repo.to_str().unwrap());
        assert_eq!(reprovision(&location, PASSWORD).unwrap(), Reprovisioned::Initialised);
        (repo, RusticEngine::open(&location, PASSWORD).unwrap())
    }

    #[test]
    fn reprovision_makes_a_repository_where_there_is_none_and_leaves_one_that_is_there_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        // not there, and an empty directory: both are proven absent
        let empty = root.join("empty");
        mkdir(&empty).unwrap();
        for repo in [root.join("not-there-yet"), empty] {
            let location = Location::local(repo.to_str().unwrap());
            assert_eq!(reprovision(&location, PASSWORD).unwrap(), Reprovisioned::Initialised);
            assert!(RusticEngine::open(&location, PASSWORD).unwrap().snapshots().unwrap().is_empty());
        }
        // a repository that is there is not written to, and its password is not asked for
        let repo = root.join("not-there-yet");
        let before = tree_listing(&repo);
        let location = Location::local(repo.to_str().unwrap());
        assert_eq!(reprovision(&location, "not the password").unwrap(), Reprovisioned::Exists);
        assert_eq!(tree_listing(&repo), before);
    }

    #[test]
    fn reprovision_writes_nothing_where_absence_is_not_proven() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut cases: Vec<(&str, PathBuf)> = Vec::new();
        // a config lost beside what survives of a repository
        let lost = root.join("lost-config");
        mkdir_all(lost.join("keys")).unwrap();
        put(lost.join("keys").join("a".repeat(64)), "x").unwrap();
        cases.push(("keys beside no config", lost));
        // a directory that holds something else: the wrong place
        let wrong = root.join("wrong-place");
        mkdir(&wrong).unwrap();
        put(wrong.join("notes.txt"), "mine").unwrap();
        cases.push(("a stray file", wrong));
        // not a directory at all
        let file = root.join("a-file");
        put(&file, "mine").unwrap();
        cases.push(("a regular file", file));
        // a directory that cannot be looked at is not an empty one
        let closed = root.join("closed");
        mkdir(&closed).unwrap();
        let closed_at_all = !is_root();
        if closed_at_all {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
            cases.push(("a directory nobody may read", closed.clone()));
        } else {
            eprintln!("SKIPPED the unreadable directory case: running as root reads any directory");
        }
        for (what, path) in &cases {
            let err = reprovision(&Location::local(path.to_str().unwrap()), PASSWORD).unwrap_err();
            assert_eq!(err.outcome, Outcome::Failed, "{what}: {err}");
            // what a running instance may pass over: a place nothing is known of, never one found to be wrong
            let looked_at = ["keys beside no config", "a stray file"].contains(what);
            assert_eq!(err.unseen, !looked_at, "{what}: {err}");
        }
        if closed_at_all {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(fs::read(root.join("wrong-place/notes.txt")).unwrap(), b"mine");
        assert_eq!(fs::read(root.join("a-file")).unwrap(), b"mine");
        assert!(!root.join("wrong-place/config").exists() && !root.join("lost-config/config").exists());
        assert_eq!(fs::read_dir(&closed).unwrap().count(), 0, "nothing was made in the closed directory");
    }

    #[test]
    fn a_backup_stores_a_snapshot_that_restores_byte_for_byte_and_the_next_one_adds_only_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, engine) = made(&root);
        let source = root.join("tree");
        mkdir_all(source.join("d")).unwrap();
        put(source.join("small.txt"), "small\n").unwrap();
        // several chunks that do not compress away
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let big: Vec<u8> = (0..2 * 1024 * 1024)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect();
        put(source.join("d/big.bin"), &big).unwrap();

        let first = engine.backup(&source, &["home".to_owned()]).unwrap();
        assert_eq!((first.files, first.unreadable), (2, 0));
        assert!(first.added_bytes >= big.len() as u64, "{first:?}");
        assert_eq!(first.run().outcome, Outcome::Ok);
        assert_eq!(first.snapshot.len(), 64);
        let after_first = tree_listing(&repo);
        let snapshots = engine.snapshots().unwrap();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].id, first.snapshot);
        assert_eq!(snapshots[0].tags, vec!["home".to_owned()]);
        assert_eq!(snapshots[0].paths, vec![source.to_str().unwrap().to_owned()]);

        // the index of this engine predates the backup: a second one through it would store everything again, so it
        // is refused
        assert_eq!(engine.backup(&source, &[]).unwrap_err().outcome, Outcome::Failed);
        assert_eq!(tree_listing(&repo), after_first, "the refused backup wrote nothing");

        let open = || RusticEngine::open(&Location::local(repo.to_str().unwrap()), PASSWORD).unwrap();
        // nothing changed: the parent is the first snapshot, and nothing is uploaded again
        let again = open().backup(&source, &[]).unwrap();
        assert!(again.added_bytes < 50_000, "{again:?}");
        // one small file changed: the big one is not stored again
        put(source.join("small.txt"), "changed\n").unwrap();
        let third = open().backup(&source, &[]).unwrap();
        assert!(third.added_bytes < 50_000, "{third:?}");

        // what a person gets back, through an engine opened afresh
        let reopened = open();
        assert_eq!(reopened.snapshots().unwrap().len(), 3);
        let into = root.join("restored");
        reopened.restore("latest", source.to_str().unwrap(), &into).unwrap();
        assert_eq!(fs::read(into.join("small.txt")).unwrap(), b"changed\n");
        assert!(fs::read(into.join("d/big.bin")).unwrap() == big);
    }

    #[test]
    fn a_tree_read_from_one_place_is_recorded_under_another_and_the_next_backup_of_that_path_has_the_first_as_parent() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, engine) = made(&root);
        // A mount of a snapshot and the path its files have on the volume.
        let mount = root.join("mount/Users/a");
        let recorded = Path::new("/Users/a");
        mkdir_all(&mount).unwrap();
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let big: Vec<u8> = (0..1024 * 1024)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect();
        put(mount.join("big.bin"), &big).unwrap();

        let first = engine.backup_as(&mount, recorded, &["home".to_owned()], &[]).unwrap();
        assert_eq!(first.files, 1);
        let snapshots = engine.snapshots().unwrap();
        assert_eq!(snapshots[0].paths, vec!["/Users/a".to_owned()], "never the mount's path");
        let open = || RusticEngine::open(&Location::local(repo.to_str().unwrap()), PASSWORD).unwrap();
        // The mount is another one on the next run, as a new snapshot's is; the recorded path is the same.
        let mount2 = root.join("mount2/Users/a");
        mkdir_all(&mount2).unwrap();
        put(mount2.join("big.bin"), &big).unwrap();
        let again = open().backup_as(&mount2, recorded, &[], &[]).unwrap();
        assert!(again.added_bytes < 50_000, "the first snapshot is the parent: {again:?}");

        let reopened = open();
        let into = root.join("restored");
        reopened.restore("latest", "/Users/a", &into).unwrap();
        assert!(fs::read(into.join("big.bin")).unwrap() == big);
        for bad in ["relative", "/Users/../etc"] {
            assert_eq!(
                open().backup_as(&mount, Path::new(bad), &[], &[]).unwrap_err().outcome,
                Outcome::Failed,
                "{bad}"
            );
        }
    }

    #[test]
    fn what_a_backup_is_told_to_leave_out_is_left_out_as_restics_exclude_would_and_a_pattern_it_cannot_read_stores_nothing()
     {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, _) = made(&root);
        // a tree whose path holds what a glob reads specially
        let tree = root.join("mount [1] {x}/Users/a");
        for file in [
            "a.txt",
            "only-top.txt",
            "sub/only-top.txt",
            "sub/keep.txt",
            "Downloads/x",
            "sub/Downloads/y",
            "movie.iso",
            "deep/er/movie.iso",
            "Library/Caches/c",
            "sub/Library/Caches/c2",
            "Library/other",
            "Application Support/pledge/key",
        ] {
            mkdir_all(tree.join(file).parent().unwrap()).unwrap();
            put(tree.join(file), file).unwrap();
        }
        let patterns: Vec<String> =
            ["Downloads", "*.iso", "Library/Caches", "/only-top.txt", "/Application Support/pledge"]
                .map(str::to_owned)
                .into();
        let open = || RusticEngine::open(&Location::local(repo.to_str().unwrap()), PASSWORD).unwrap();
        for bad in ["[a", "a**b", "{a"] {
            let err = open().backup_as(&tree, Path::new("/Users/a"), &[], &[bad.to_owned()]).unwrap_err();
            assert_eq!(err.outcome, Outcome::Failed, "{bad}");
            assert!(!err.detail.contains(bad), "the person's pattern is not in the words");
        }
        assert!(open().snapshots().unwrap().is_empty(), "nothing was stored");

        let stored = open().backup_as(&tree, Path::new("/Users/a"), &[], &patterns).unwrap();
        let reopened = open();
        let mut found = Vec::new();
        let mut walk = vec![String::new()];
        while let Some(at) = walk.pop() {
            for node in reopened.list("latest", &format!("/Users/a/{at}")).unwrap() {
                let name = format!("{at}{}", String::from_utf8(node.name).unwrap());
                match node.kind {
                    NodeKind::Dir => walk.push(format!("{name}/")),
                    _ => found.push(name),
                }
            }
        }
        found.sort();
        assert_eq!(found, ["Library/other", "a.txt", "sub/keep.txt", "sub/only-top.txt"]);
        assert_eq!(stored.files, 4);
    }

    #[test]
    fn the_last_snapshots_count_and_size_come_from_the_engines_summary() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, _) = made(&root);
        let tree = root.join("tree");
        mkdir_all(tree.join("sub")).unwrap();
        put(tree.join("a.txt"), "12345").unwrap();
        put(tree.join("sub/b.txt"), "1234567").unwrap();
        put(tree.join("left-out.iso"), "123456789012").unwrap();
        let open = || RusticEngine::open(&Location::local(repo.to_str().unwrap()), PASSWORD).unwrap();
        let stored = open().backup_as(&tree, &tree, &[], &["*.iso".to_owned()]).unwrap();
        // what the snapshot holds, not what was left out and not what was added to the repository
        assert_eq!((stored.files, stored.bytes), (2, 12));
        let run = stored.run();
        assert_eq!(run.snapshot, Some(crate::ledger::Counts { files: 2, bytes: 12 }));
        let snapshots = open().snapshots().unwrap();
        assert_eq!((snapshots[0].files, snapshots[0].bytes), (Some(2), Some(12)));
        // a person's excludes that leave everything out still store a snapshot, and it holds nothing
        let nothing = open().backup_as(&tree, &tree, &[], &["*".to_owned()]).unwrap();
        assert_eq!((nothing.files, nothing.bytes), (0, 0));
        assert_eq!(nothing.run().snapshot, Some(crate::ledger::Counts { files: 0, bytes: 0 }));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_counted_and_left_out_and_the_snapshot_is_stored_as_incomplete() {
        if is_root() {
            eprintln!("SKIPPED the unreadable file case: running as root reads any file");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, engine) = made(&root);
        let source = root.join("tree");
        mkdir(&source).unwrap();
        put(source.join("fine.txt"), "fine").unwrap();
        put(source.join("secret.txt"), "secret").unwrap();
        fs::set_permissions(source.join("secret.txt"), fs::Permissions::from_mode(0o000)).unwrap();
        let summary = engine.backup(&source, &[]).unwrap();
        assert_eq!((summary.files, summary.unreadable), (1, 1), "{summary:?}");
        assert_eq!(summary.run().outcome, Outcome::Incomplete);
        let reopened = RusticEngine::open(&Location::local(repo.to_str().unwrap()), PASSWORD).unwrap();
        let names: Vec<_> = reopened
            .list("latest", source.to_str().unwrap())
            .unwrap()
            .into_iter()
            .map(|n| String::from_utf8(n.name).unwrap())
            .collect();
        assert_eq!(names, vec!["fine.txt".to_owned()]);
        fs::set_permissions(source.join("secret.txt"), fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_backup_of_what_is_no_tree_is_a_failure_and_the_repository_is_not_touched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, engine) = made(&root);
        let file = root.join("file.txt");
        put(&file, "x").unwrap();
        let before = tree_listing(&repo);
        for bad in [Path::new("relative/dir"), &root.join("missing"), &file, &root.join("tree/../x")] {
            let err = engine.backup(bad, &[]).unwrap_err();
            assert_eq!(err.outcome, Outcome::Failed, "{}", bad.display());
        }
        assert_eq!(tree_listing(&repo), before);
        assert!(engine.snapshots().unwrap().is_empty());
    }

    /// Every file under `dir` with its length and content, sorted.
    fn tree_listing(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(path) = stack.pop() {
            for entry in fs::read_dir(&path).unwrap() {
                let p = entry.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push((p.clone(), fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// Bytes that do not compress and differ per `salt`.
    fn noise(len: usize, salt: u64) -> Vec<u8> {
        let mut x: u64 = 0x2545_f491_4f6c_dd1d ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    fn reopen(repo: &Path) -> RusticEngine {
        RusticEngine::open(&Location::local(repo.to_str().unwrap()), PASSWORD).unwrap()
    }

    /// `n` snapshots of one tree, oldest first. The first holds a file of its own (`old.bin`) that the rest do not.
    fn history(root: &Path, n: usize) -> (PathBuf, PathBuf, Vec<String>) {
        let (repo, _) = made(root);
        let source = root.join("tree");
        mkdir(&source).unwrap();
        let mut ids = Vec::new();
        for i in 0..n {
            if i == 0 {
                put(source.join("old.bin"), noise(1 << 20, 1)).unwrap();
            } else if i == 1 {
                fs::remove_file(source.join("old.bin")).unwrap();
                put(source.join("kept.bin"), noise(1 << 20, 2)).unwrap();
            }
            put(source.join("note.txt"), format!("revision {i}\n")).unwrap();
            ids.push(reopen(&repo).backup(&source, &["home".to_owned()]).unwrap().snapshot);
        }
        (repo, source, ids)
    }

    #[test]
    fn a_prune_forgets_by_the_policy_keeps_the_newest_and_what_stays_restores_and_checks_sound() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, source, ids) = history(&root, 4);
        let policy = Retention { keep_last: Some(Keep::Count(2)), ..Retention::default() };

        // a policy that is none, or keeps nothing of a rule, changes nothing
        let before = tree_listing(&repo);
        for refused in [Retention::default(), Retention { keep_daily: Some(Keep::Count(0)), ..policy }] {
            assert_eq!(
                reopen(&repo).prune(&refused, &PruneLimits::default(), false).unwrap_err().outcome,
                Outcome::Failed
            );
        }
        // and a dry run says what it would do and changes nothing
        let dry = reopen(&repo).prune(&policy, &PruneLimits::default(), true).unwrap();
        assert_eq!((dry.forgotten.clone(), dry.kept, dry.dry_run), (ids[..2].to_vec(), 2, true));
        assert_eq!(tree_listing(&repo), before);
        // "unlimited" keeps every snapshot, whichever rule says it
        for keeps in [
            Retention { keep_last: Some(Keep::Unlimited), ..Retention::default() },
            Retention { keep_within_days: Some(Keep::Unlimited), ..Retention::default() },
        ] {
            let all = reopen(&repo).prune(&keeps, &PruneLimits::default(), true).unwrap();
            assert_eq!((all.forgotten.len(), all.kept), (0, 4), "{keeps:?}");
        }

        let done = reopen(&repo).prune(&policy, &PruneLimits::default(), false).unwrap();
        assert_eq!(done.forgotten, ids[..2].to_vec());
        assert_eq!(done.kept, 2);
        assert!(done.reclaimable_bytes >= 1 << 20, "the file only the first snapshots held: {done:?}");

        let engine = reopen(&repo);
        let left: Vec<String> = engine.snapshots().unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(left, ids[2..].to_vec(), "the newest are what is kept");
        let into = root.join("restored");
        engine.restore("latest", source.to_str().unwrap(), &into).unwrap();
        assert_eq!(fs::read(into.join("note.txt")).unwrap(), b"revision 3\n");
        assert!(fs::read(into.join("kept.bin")).unwrap() == noise(1 << 20, 2));
        let checked = engine.check(Some((1, 1))).unwrap();
        assert!(checked.sound(), "{checked:?}");

        // the same policy again has nothing more to forget
        let again = reopen(&repo).prune(&policy, &PruneLimits::default(), false).unwrap();
        assert_eq!((again.forgotten.len(), again.kept), (0, 2));
    }

    #[test]
    fn a_policy_is_applied_to_each_tree_on_its_own_so_one_tree_cannot_use_up_anothers_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, _) = made(&root);
        let mut newest = Vec::new();
        for name in ["one", "two"] {
            let tree = root.join(name);
            mkdir(&tree).unwrap();
            for i in 0..3 {
                put(tree.join("f.txt"), format!("{name} {i}")).unwrap();
                newest.push(reopen(&repo).backup(&tree, &[name.to_owned()]).unwrap().snapshot);
            }
        }
        let done = reopen(&repo)
            .prune(
                &Retention { keep_last: Some(Keep::Count(1)), ..Retention::default() },
                &PruneLimits::default(),
                false,
            )
            .unwrap();
        assert_eq!((done.forgotten.len(), done.kept), (4, 2));
        let left: Vec<String> = reopen(&repo).snapshots().unwrap().into_iter().map(|s| s.id).collect();
        assert!(left.contains(&newest[2]) && left.contains(&newest[5]) && left.len() == 2, "{left:?}");
    }

    /// The data packs of a repository, as files.
    fn packs(repo: &Path) -> Vec<PathBuf> {
        tree_listing(&repo.join("data")).into_iter().map(|(path, _)| path).collect()
    }

    #[test]
    fn a_check_that_reads_the_data_finds_a_pack_damaged_in_place_and_the_parts_together_cover_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, _, _) = history(&root, 3);
        let engine = reopen(&repo);
        for subset in [None, Some((1, 1)), Some((1, 3)), Some((2, 3)), Some((3, 3))] {
            let summary = engine.check(subset).unwrap();
            assert!(summary.sound(), "{subset:?}: {summary:?}");
            assert_eq!(summary.read_subset, subset);
        }
        assert_eq!(engine.check(Some((0, 3))).unwrap_err().outcome, Outcome::Failed);
        assert_eq!(engine.check(Some((4, 3))).unwrap_err().outcome, Outcome::Failed);

        // a byte flipped in the middle of the largest pack, which holds file data and no tree: same size, and the
        // trees that the structure check reads are whole
        let largest = packs(&repo).into_iter().max_by_key(|p| fs::metadata(p).unwrap().len()).unwrap();
        let mut bytes = fs::read(&largest).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        fs::write(&largest, bytes).unwrap();
        let engine = reopen(&repo);
        assert!(engine.check(None).unwrap().sound(), "a check of the structure does not read the data");
        let whole = engine.check(Some((1, 1))).unwrap();
        assert!(!whole.sound() && !whole.errors.is_empty(), "{whole:?}");
        let found_by_parts = (1..=3).filter(|n| !engine.check(Some((*n, 3))).unwrap().sound()).count();
        assert!(found_by_parts >= 1, "at least one of the parts reads a damaged pack");
    }

    #[test]
    fn the_restore_test_compares_a_file_by_hash_skips_what_changed_since_and_fails_what_differs() {
        use crate::verify::{Verdict, verify_source};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, _) = made(&root);
        let source = root.join("tree");
        mkdir_all(source.join("d")).unwrap();
        put(source.join("a.txt"), "hello\n").unwrap();
        put(source.join("d/b.bin"), noise(300_000, 7)).unwrap();
        reopen(&repo).backup(&source, &["home".to_owned()]).unwrap();
        let engine = reopen(&repo);

        // no snapshot of another source, and none of another path
        let missing = verify_source(&engine, "other", &source, 0).unwrap();
        assert!(matches!(missing, Verdict::Failed(..)), "{missing:?}");
        // every seed lands on a file, and the file is the source's
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..4 {
            match verify_source(&engine, "home", &source, seed).unwrap() {
                Verdict::Verified { path, bytes, .. } => {
                    assert_eq!(bytes, fs::metadata(source.join(&path)).unwrap().len());
                    seen.insert(path);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(seen.len(), 2, "the seed moves the sample over the files: {seen:?}");

        // a file edited since the backup proves nothing: with every file edited, the answer is skipped, never verified
        put(source.join("a.txt"), "edited\n").unwrap();
        put(source.join("d/b.bin"), noise(300_001, 8)).unwrap();
        assert!(matches!(verify_source(&engine, "home", &source, 0).unwrap(), Verdict::Skipped(..)));

        // a file whose size and time are those of the snapshot but whose content is not is the fault the test is for
        let (repo, _) = made(&root.join("second"));
        let source = root.join("second/tree");
        mkdir_all(&source).unwrap();
        put(source.join("only.bin"), noise(4096, 9)).unwrap();
        reopen(&repo).backup(&source, &["home".to_owned()]).unwrap();
        let modified = fs::metadata(source.join("only.bin")).unwrap().modified().unwrap();
        let mut rotten = noise(4096, 9);
        rotten[100] ^= 1;
        put(source.join("only.bin"), rotten).unwrap();
        fs::File::options().write(true).open(source.join("only.bin")).unwrap().set_modified(modified).unwrap();
        let verdict = verify_source(&reopen(&repo), "home", &source, 0).unwrap();
        assert!(matches!(&verdict, Verdict::Failed(_, why) if why.contains("checksum")), "{verdict:?}");
    }

    #[test]
    fn the_restore_test_fails_when_the_snapshot_cannot_be_read_back() {
        use crate::verify::{Verdict, verify_source};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, _) = made(&root);
        let source = root.join("tree");
        mkdir(&source).unwrap();
        put(source.join("only.bin"), noise(4096, 3)).unwrap();
        reopen(&repo).backup(&source, &["home".to_owned()]).unwrap();
        for pack in packs(&repo) {
            let mut bytes = fs::read(&pack).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 0xff;
            fs::write(&pack, bytes).unwrap();
        }
        let verdict = verify_source(&reopen(&repo), "home", &source, 0).unwrap();
        assert!(matches!(verdict, Verdict::Failed(..)), "{verdict:?}");
    }
}
