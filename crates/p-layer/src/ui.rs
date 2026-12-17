//! The pages: the records of [`crate::view`] written as HTML (`askama`, `templates/`), and the embedded
//! assets (`rust-embed`, `assets/`). A page is its `*_live.html` part in the frame of `base.html`; the
//! WebSocket sends that same part with `hx-swap-oob`, so a page and its live update are one template.
//!
//! Every string of the host was escaped by the rule of p-ermit when the record was built and is escaped
//! for HTML by askama when it is written. No template marks a value safe.

use std::borrow::Cow;
use std::collections::BTreeMap;

use askama::Template;
use rust_embed::RustEmbed;

use crate::view::{HostCpu, HostView, IrqsView, KINDS, KernelView, POLICIES, Role, ThreadFilter, ThreadsView};

/// What the pages load, compiled into the binary; `vendor/` holds the files that are not ours.
#[derive(RustEmbed)]
#[folder = "assets/"]
pub struct Assets;

/// The Content-Security-Policy of every page and asset: this origin only, no inline script or style, no framing.
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

const PAGES: [(&str, &str); 6] = [
    ("/", "Host"),
    ("/units", "Units"),
    ("/threads", "Threads"),
    ("/irqs", "IRQs"),
    ("/kernel", "Kernel"),
    ("/changes", "Changes"),
];

/// Which part of a view to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The whole page.
    Page,
    /// The whole page of a browser session (`player web`): as [`Part::Page`], with the script that keeps the session's
    /// secret and, on each thread, the control that opens its form.
    Session,
    /// The live part alone, marked for an out-of-band swap by its id.
    Fragment,
}

/// An embedded file the pages may load: a stylesheet or a script.
pub struct Asset {
    pub content_type: &'static str,
    pub body: Cow<'static, [u8]>,
}

/// The asset `name` (the path below `/assets/`), if it is a stylesheet or a script that is embedded.
#[must_use]
pub fn asset(name: &str) -> Option<Asset> {
    let content_type = match name.rsplit_once('.')?.1 {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        _ => return None,
    };
    Some(Asset { content_type, body: Assets::get(name)?.data })
}

/// `/assets/NAME?v=HASH`, so that a changed file is a new URL; `None` for a file that is not embedded.
fn asset_url(name: &str) -> Option<String> {
    let hash: String = Assets::get(name)?.metadata.sha256_hash().iter().take(6).map(|b| format!("{b:02x}")).collect();
    Some(format!("/assets/{name}?v={hash}"))
}

/// What the frame of every page needs.
struct Site {
    /// The name of this page in [`PAGES`].
    here: &'static str,
    css: String,
    htmx: Option<String>,
    /// htmx's WebSocket extension: loaded, and the page connected, once the file is vendored.
    ws: Option<String>,
    /// Where the page connects; `None` without the extension, and for a topic the server would refuse.
    connect: Option<String>,
    /// The script of a browser session; `None` on the daemon's own pages.
    session: Option<String>,
}

impl Site {
    fn new(here: &'static str, topic: &str, part: Part) -> Self {
        let ws = asset_url("vendor/ws.js");
        Self {
            here,
            session: (part == Part::Session).then(|| asset_url("session.js")).flatten(),
            css: asset_url("style.css").unwrap_or_default(),
            htmx: asset_url("vendor/htmx.min.js"),
            connect: ws.as_ref().and_then(|_| crate::ws::page_url(topic)),
            ws,
        }
    }
}

mod filters {
    use p_roc::CpuSet;

    type Out = askama::Result<String>;

    /// A rate or a share, one decimal.
    pub fn rate(v: &f64, _: &dyn askama::Values) -> Out {
        Ok(format!("{v:.1}"))
    }

    /// A load average, as `/proc/loadavg` writes it.
    pub fn load(v: &f64, _: &dyn askama::Values) -> Out {
        Ok(format!("{v:.2}"))
    }

    /// As `rate`; a dash before there are two readings.
    pub fn orate(v: &Option<f64>, _: &dyn askama::Values) -> Out {
        Ok(v.map_or_else(|| "-".into(), |v| format!("{v:.1}")))
    }

    /// A CPU list; a dash for the empty set.
    pub fn set(v: &CpuSet, _: &dyn askama::Values) -> Out {
        Ok(if v.is_empty() { "-".into() } else { v.to_string() })
    }
}

const CELL_W: u32 = 58;
const CELL_H: u32 = 60;
const CPU_GAP: u32 = 2;
const CORE_PAD: u32 = 4;
const CORE_H: u32 = CELL_H + 2 * CORE_PAD;
const CORE_GAP: u32 = 8;
const GROUP_PAD: u32 = 10;
const GROUP_GAP: u32 = 10;
const LABEL_H: u32 = 26;
/// Cores wrap into a new row beyond this width.
const ROW_W: u32 = 900;
const GROUP_MIN_W: u32 = 240;

struct CpuCell {
    cpu: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    /// `isolated` or `housekeeping`: a class of the stylesheet.
    role: &'static str,
    tag: &'static str,
    /// The height of the load bar.
    bar: u32,
    load: String,
    title: String,
}

struct CoreBox {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    cpus: Vec<CpuCell>,
}

struct Group {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    label: String,
    cores: Vec<CoreBox>,
}

/// The topology map laid out: a frame per package and NUMA node, in it a frame per core, in it the
/// core's CPUs (its SMT siblings) side by side.
struct Map {
    width: u32,
    height: u32,
    groups: Vec<Group>,
    isolated: usize,
}

fn cell(c: &HostCpu, x: u32, y: u32) -> CpuCell {
    let isolated = c.role == Role::Isolated;
    let mut title = format!("CPU {}: {}", c.cpu, if isolated { "isolated" } else { "housekeeping" });
    if !c.isolated_by.is_empty() {
        title.push_str(&format!(" (named by {})", c.isolated_by.join(", ")));
    }
    if let Some(core) = c.core {
        title.push_str(&format!(", core {core}"));
    }
    title.push_str(&format!(", siblings {}", c.siblings));
    if let Some(busy) = c.busy_percent {
        title.push_str(&format!(", busy {busy:.1} %"));
    }
    CpuCell {
        cpu: c.cpu,
        x,
        y,
        w: CELL_W,
        h: CELL_H,
        role: if isolated { "isolated" } else { "housekeeping" },
        tag: if isolated { "ISO" } else { "HK" },
        bar: c.busy_percent.map_or(0, |b| (b.clamp(0.0, 100.0) / 100.0 * f64::from(CELL_H)).round() as u32),
        load: c.busy_percent.map_or_else(|| "-".into(), |b| format!("{b:.0} %")),
        title,
    }
}

impl Map {
    fn of(cpus: &[HostCpu]) -> Self {
        type Cores<'a> = BTreeMap<(Option<u32>, u32), Vec<&'a HostCpu>>;
        let mut by_group: BTreeMap<(Option<u32>, Option<u32>), Cores> = BTreeMap::new();
        for c in cpus {
            // a CPU whose core is unknown is a core of its own
            let core = (c.core, if c.core.is_some() { 0 } else { c.cpu });
            by_group.entry((c.package, c.node)).or_default().entry(core).or_default().push(c);
        }
        let (mut groups, mut width, mut top) = (Vec::new(), 0, 1);
        for ((package, node), members) in by_group {
            let (mut x, mut y, mut right) = (1 + GROUP_PAD, top + LABEL_H, 0);
            let mut cores = Vec::new();
            for cpus in members.into_values() {
                let n = cpus.len() as u32;
                let w = n * CELL_W + n.saturating_sub(1) * CPU_GAP + 2 * CORE_PAD;
                if x > 1 + GROUP_PAD && x + w > ROW_W {
                    (x, y) = (1 + GROUP_PAD, y + CORE_H + CORE_GAP);
                }
                let cells =
                    cpus.iter().zip(0..).map(|(c, i)| cell(c, x + CORE_PAD + i * (CELL_W + CPU_GAP), y + CORE_PAD));
                cores.push(CoreBox { x, y, w, h: CORE_H, cpus: cells.collect() });
                right = right.max(x + w);
                x += w + CORE_GAP;
            }
            let mut label = package.map_or_else(|| "Package unknown".to_owned(), |p| format!("Package {p}"));
            if let Some(node) = node {
                label.push_str(&format!(", NUMA node {node}"));
            }
            let (w, h) = ((right + GROUP_PAD - 1).max(GROUP_MIN_W), y + CORE_H + GROUP_PAD - top);
            groups.push(Group { x: 1, y: top, w, h, label, cores });
            (width, top) = (width.max(w), top + h + GROUP_GAP);
        }
        let isolated = cpus.iter().filter(|c| c.role == Role::Isolated).count();
        Self { width: width + 2, height: top.saturating_sub(GROUP_GAP) + 1, groups, isolated }
    }
}

#[derive(Template)]
#[template(path = "host.html")]
struct HostPage<'a> {
    site: Site,
    v: &'a HostView,
    map: Map,
    oob: bool,
}

#[derive(Template)]
#[template(path = "host_live.html")]
struct HostLive<'a> {
    v: &'a HostView,
    map: Map,
    oob: bool,
}

#[derive(Template)]
#[template(path = "threads.html")]
struct ThreadsPage<'a> {
    site: Site,
    v: &'a ThreadsView,
    oob: bool,
    controls: bool,
    text: &'a str,
    kind: &'a str,
    policy: &'a str,
    cpu: String,
}

#[derive(Template)]
#[template(path = "threads_live.html")]
struct ThreadsLive<'a> {
    v: &'a ThreadsView,
    oob: bool,
    controls: bool,
}

#[derive(Template)]
#[template(path = "irqs.html")]
struct IrqsPage<'a> {
    site: Site,
    v: &'a IrqsView,
    oob: bool,
}

#[derive(Template)]
#[template(path = "irqs_live.html")]
struct IrqsLive<'a> {
    v: &'a IrqsView,
    oob: bool,
}

#[derive(Template)]
#[template(path = "kernel.html")]
struct KernelPage<'a> {
    site: Site,
    v: &'a KernelView,
    oob: bool,
}

#[derive(Template)]
#[template(path = "kernel_live.html")]
struct KernelLive<'a> {
    v: &'a KernelView,
    oob: bool,
}

#[derive(Template)]
#[template(path = "unreadable_live.html")]
struct UnreadableLive<'a> {
    id: &'a str,
    why: &'a str,
}

/// What stands in the place of the live part `id` when its view cannot be read.
///
/// # Errors
/// As [`host`].
pub(crate) fn unreadable(id: &str, why: &str) -> askama::Result<String> {
    UnreadableLive { id, why }.render()
}

/// The host view as HTML.
///
/// # Errors
/// What askama reports; the templates give it no cause.
pub fn host(v: &HostView, part: Part) -> askama::Result<String> {
    let map = Map::of(&v.cpus);
    match part {
        Part::Page | Part::Session => HostPage { site: Site::new("Host", "host", part), v, map, oob: false }.render(),
        Part::Fragment => HostLive { v, map, oob: true }.render(),
    }
}

/// The threads `filter` admitted, as HTML; the page shows the filter in its form.
///
/// # Errors
/// As [`host`].
pub fn threads(v: &ThreadsView, filter: &ThreadFilter, part: Part) -> askama::Result<String> {
    match part {
        Part::Page | Part::Session => ThreadsPage {
            site: Site::new("Threads", &filter.topic(), part),
            v,
            oob: false,
            controls: part == Part::Session,
            text: filter.text.as_deref().unwrap_or_default(),
            kind: filter.kind.as_deref().unwrap_or_default(),
            policy: filter.policy.as_deref().unwrap_or_default(),
            cpu: filter.cpu.map(|c| c.to_string()).unwrap_or_default(),
        }
        .render(),
        Part::Fragment => ThreadsLive { v, oob: true, controls: false }.render(),
    }
}

/// The IRQs view as HTML.
///
/// # Errors
/// As [`host`].
pub fn irqs(v: &IrqsView, part: Part) -> askama::Result<String> {
    match part {
        Part::Page | Part::Session => IrqsPage { site: Site::new("IRQs", "irqs", part), v, oob: false }.render(),
        Part::Fragment => IrqsLive { v, oob: true }.render(),
    }
}

/// The kernel view as HTML.
///
/// # Errors
/// As [`host`].
pub fn kernel(v: &KernelView, part: Part) -> askama::Result<String> {
    match part {
        Part::Page | Part::Session => KernelPage { site: Site::new("Kernel", "kernel", part), v, oob: false }.render(),
        Part::Fragment => KernelLive { v, oob: true }.render(),
    }
}

/// One unit of a workspace, as the Units page shows it. Every string was escaped by p-ermit's rule.
pub struct UnitRow {
    pub ws: String,
    pub name: String,
    pub link: String,
    pub state: String,
    pub pid: String,
    pub restarts: String,
    pub since: String,
    pub tuning: String,
    /// The debug wrapper in front of the unit's command, if there is one.
    pub debug: Option<String>,
    /// Whether another file of the unit's name is linked: the act that replaces the link is offered.
    pub conflict: bool,
}

/// One workspace and its units; `error` says what could not be read.
pub struct WsRow {
    pub name: String,
    pub dir: String,
    pub units: Vec<UnitRow>,
    pub error: Option<String>,
}

/// What the Units page is made of.
#[derive(Default)]
pub struct UnitsView {
    pub workspaces: Vec<WsRow>,
    /// Whether lingering is on for the person.
    pub lingering: Option<bool>,
    /// The ids of the debug wrappers the daemon offers: the presets, then the site's.
    pub presets: Vec<String>,
    /// Why nothing could be listed.
    pub error: Option<String>,
}

/// One change of the person's record, as the Changes page shows it.
pub struct ChangeRow {
    pub id: String,
    pub subject: String,
    pub knob: String,
    pub from: String,
    pub to: String,
    pub effective: String,
    pub time: String,
}

#[derive(Template)]
#[template(path = "units.html")]
struct UnitsPage<'a> {
    site: Site,
    v: &'a UnitsView,
    controls: bool,
}

#[derive(Template)]
#[template(path = "changes.html")]
struct ChangesPage<'a> {
    site: Site,
    rows: &'a [ChangeRow],
    controls: bool,
}

/// The Units page: the person's workspaces and units.
///
/// # Errors
/// As [`host`].
pub fn units(v: &UnitsView, part: Part) -> askama::Result<String> {
    UnitsPage { site: Site::new("Units", "units", part), v, controls: part == Part::Session }.render()
}

/// The Changes page: the person's changes, newest first.
///
/// # Errors
/// As [`host`].
pub fn changes(rows: &[ChangeRow], part: Part) -> askama::Result<String> {
    ChangesPage { site: Site::new("Changes", "changes", part), rows, controls: part == Part::Session }.render()
}
