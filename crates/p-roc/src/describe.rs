//! One-line explanations and documentation links for thread names, IRQ names and kernel
//! parameters, so a report and a web page say the same.

use std::sync::LazyLock;

use regex::Regex;

/// What a name means, and where to read more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Description {
    /// One or two sentences.
    pub text: &'static str,
    /// A page of documentation.
    pub doc_url: Option<&'static str>,
}

struct PatternDesc {
    pattern: Regex,
    desc: Description,
}

macro_rules! descs {
    ($($pat:expr => $text:expr $(, $url:expr)?);+ $(;)?) => {
        vec![$(PatternDesc {
            pattern: Regex::new($pat).expect("a pattern of the table compiles"),
            desc: Description { text: $text, doc_url: descs!(@url $($url)?) },
        }),+]
    };
    (@url $url:expr) => { Some($url) };
    (@url) => { None };
}

static THREADS: LazyLock<Vec<PatternDesc>> = LazyLock::new(thread_descriptions);
static IRQS: LazyLock<Vec<PatternDesc>> = LazyLock::new(irq_descriptions);

/// What a thread named `comm` does; the first pattern that matches.
#[must_use]
pub fn thread(comm: &str) -> Option<Description> {
    THREADS.iter().find(|d| d.pattern.is_match(comm)).map(|d| d.desc)
}

/// What an IRQ is for, from its name, its chip and its device names.
#[must_use]
pub fn irq(name: &str, chip: &str, devices: &[String]) -> Option<Description> {
    let combined = format!("{name} {chip} {}", devices.join(" "));
    IRQS.iter().find(|d| d.pattern.is_match(&combined)).map(|d| d.desc)
}

/// What a kernel command line parameter does.
#[must_use]
pub fn kernel_param(param: &str) -> Option<Description> {
    KERNEL_PARAMS.iter().find(|(p, _, _)| *p == param).map(|&(_, text, doc_url)| Description { text, doc_url })
}

const DOC_RT_WIKI: &str = "https://wiki.linuxfoundation.org/realtime/start";
const DOC_ISOLCPUS: &str = "https://docs.kernel.org/admin-guide/kernel-parameters.html";
const DOC_RCU: &str = "https://docs.kernel.org/RCU/index.html";
const DOC_WORKQUEUE: &str = "https://docs.kernel.org/core-api/workqueue.html";
const DOC_CPUIDLE: &str = "https://docs.kernel.org/admin-guide/pm/cpuidle.html";
const DOC_SOFTIRQ: &str = "https://docs.kernel.org/core-api/genericirq.html";
const DOC_SCHED: &str = "https://docs.kernel.org/scheduler/index.html";
const DOC_CGROUPS: &str = "https://docs.kernel.org/admin-guide/cgroup-v2.html";
const DOC_BLOCK: &str = "https://docs.kernel.org/block/index.html";
const DOC_NET: &str = "https://docs.kernel.org/networking/napi.html";
const DOC_MEMORY: &str = "https://docs.kernel.org/admin-guide/mm/index.html";
const DOC_HUGEPAGE: &str = "https://docs.kernel.org/admin-guide/mm/transhuge.html";
const DOC_ETHERCAT: &str = "https://docs.etherlab.org/";
const DOC_TIMERS: &str = "https://docs.kernel.org/timers/index.html";
const DOC_USB: &str = "https://docs.kernel.org/usb/index.html";
const DOC_PCI: &str = "https://docs.kernel.org/PCI/index.html";
const DOC_IOMMU: &str = "https://docs.kernel.org/driver-api/iommu.html";
const DOC_CRYPTO: &str = "https://docs.kernel.org/crypto/index.html";
const DOC_AUDIT: &str = "https://docs.kernel.org/security/index.html";

fn thread_descriptions() -> Vec<PatternDesc> {
    descs![
        // IRQ threads
        r"^irq/\d+-.*ehci"       => "USB 2.0 (EHCI) interrupt handler. Processes USB device events for USB 2.0 ports.", DOC_USB;
        r"^irq/\d+-.*xhci"       => "USB 3.x (xHCI) interrupt handler. Processes USB device events for USB 3.x ports.", DOC_USB;
        r"^irq/\d+-.*ohci"       => "USB 1.1 (OHCI) interrupt handler. Processes low-speed USB device events.", DOC_USB;
        r"^irq/\d+-.*ahci"       => "SATA (AHCI) interrupt handler. Handles disk I/O completions for SATA drives.", DOC_BLOCK;
        r"^irq/\d+-.*nvme"       => "NVMe SSD interrupt handler. Handles I/O completions for NVMe storage devices.", DOC_BLOCK;
        r"^irq/\d+-.*enp"        => "Ethernet NIC interrupt handler. Processes network packet receive/transmit events.", DOC_NET;
        r"^irq/\d+-.*eth"        => "Ethernet NIC interrupt handler. Processes network packet receive/transmit events.", DOC_NET;
        r"^irq/\d+-.*iwl"        => "Intel WiFi interrupt handler. Processes wireless network events.";
        r"^irq/\d+-.*ath"        => "Atheros WiFi interrupt handler. Processes wireless network events.";
        r"^irq/\d+-.*rtc"        => "Real-time clock interrupt handler. Handles RTC alarm and periodic timer events.", DOC_TIMERS;
        r"^irq/\d+-.*i2c"        => "I2C bus interrupt handler. Handles I2C device communication events.";
        r"^irq/\d+-.*spi"        => "SPI bus interrupt handler. Handles SPI device communication events.";
        r"^irq/\d+-.*gpio"       => "GPIO interrupt handler. Handles GPIO pin state change events.";
        r"^irq/\d+-.*uart"       => "UART serial interrupt handler. Handles serial port data events.";
        r"^irq/\d+-.*serial"     => "Serial port interrupt handler. Handles serial communication events.";
        r"^irq/\d+-.*acpi"       => "ACPI interrupt handler. Handles power management and hardware events (button presses, thermal, lid).";
        r"^irq/\d+-.*hda"        => "HD Audio interrupt handler. Handles audio playback/capture events.";
        r"^irq/\d+-.*snd"        => "Sound device interrupt handler. Handles audio hardware events.";
        r"^irq/\d+-.*nvidia"     => "NVIDIA GPU interrupt handler. Handles GPU rendering and display events.";
        r"^irq/\d+-.*amdgpu"     => "AMD GPU interrupt handler. Handles GPU rendering and display events.";
        r"^irq/\d+-.*i915"       => "Intel GPU (i915) interrupt handler. Handles GPU rendering and display events.";
        r"^irq/\d+-.*ec_"        => "EtherCAT interrupt handler. Handles real-time fieldbus communication for industrial devices.", DOC_ETHERCAT;
        r"^irq/\d+-.*ethercat"   => "EtherCAT interrupt handler. Handles real-time fieldbus communication for industrial devices.", DOC_ETHERCAT;
        r"^irq/\d+-.*AMD-Vi"     => "AMD IOMMU (AMD-Vi) interrupt handler. Handles I/O memory mapping and device isolation.", DOC_IOMMU;
        r"^irq/\d+-.*dmar"       => "Intel IOMMU (DMAR) interrupt handler. Handles I/O memory mapping and device isolation.", DOC_IOMMU;
        r"^irq/\d+-.*mei"        => "Intel Management Engine interrupt handler. Handles ME firmware communication.";
        r"^irq/\d+-.*pcie"       => "PCIe interrupt handler. Handles PCI Express hotplug or error events.", DOC_PCI;
        r"^irq/\d+-.*can"        => "CAN bus interrupt handler. Handles Controller Area Network communication events.";
        r"^irq/\d+-.*ipmi"       => "IPMI interrupt handler. Handles Intelligent Platform Management Interface events for hardware monitoring.";
        r"^irq/\d+"              => "Threaded IRQ handler. Kernel interrupt handler running in thread context for lower latency jitter on PREEMPT_RT.", DOC_SOFTIRQ;

        // Per-CPU kernel threads
        r"^ksoftirqd/\d+"        => "Per-CPU soft IRQ daemon. Processes deferred interrupt work (network, timers, tasklets). High activity on RT cores causes latency; keep on housekeeping cores.", DOC_SOFTIRQ;
        r"^migration/\d+"        => "Per-CPU migration thread. Moves tasks between CPUs for load balancing. Runs at highest RT priority (SCHED_FIFO 99). Cannot be moved off its CPU.", DOC_SCHED;
        r"^ktimers/\d+"          => "Per-CPU high-resolution timer thread (PREEMPT_RT). Processes hrtimer callbacks in thread context. Critical for RT timer accuracy.", DOC_TIMERS;
        r"^posixcputmr/\d+"      => "Per-CPU POSIX CPU timer thread. Handles process/thread CPU time limit enforcement (RLIMIT_CPU, timer_create).";
        r"^idle_inject/\d+"      => "Per-CPU idle injection thread. Forces CPU idle time for thermal management or power saving.";
        r"^cpuhp/\d+"            => "Per-CPU hotplug thread. Manages CPU online/offline state transitions.";
        r"^watchdog/\d+"         => "Per-CPU watchdog thread. Detects hard and soft lockups by monitoring CPU responsiveness. Generates NMI on lockup.";
        r"^irq_work/\d+"         => "Per-CPU IRQ work thread. Executes work deferred from hard IRQ context to thread context on PREEMPT_RT.", DOC_SOFTIRQ;
        r"^backlog_napi/\d+"     => "Per-CPU network backlog NAPI thread. Processes incoming network packets queued for the CPU. Part of the kernel networking stack.", DOC_NET;

        // Kworkers (rescuer and regular)
        r"^kworker/R-acpi"       => "ACPI rescuer worker. Processes ACPI power management events that cannot be delayed.";
        r"^kworker/R-ata_s"      => "ATA/SATA rescuer worker. Handles critical SATA disk operations that cannot be deferred.";
        r"^kworker/R-blkcg"      => "Block cgroup rescuer worker. Handles critical block I/O cgroup operations.", DOC_CGROUPS;
        r"^kworker/R-cfg80"      => "WiFi (cfg80211) rescuer worker. Processes critical wireless configuration events.";
        r"^kworker/R-charg"      => "Charger rescuer worker. Handles critical power/charging events.";
        r"^kworker/R-crypt"      => "Crypto rescuer worker. Processes critical encryption/decryption operations (dm-crypt).", DOC_CRYPTO;
        r"^kworker/R-devfr"      => "Device freeing rescuer worker. Handles critical device cleanup when devices are removed.";
        r"^kworker/R-edac"       => "EDAC rescuer worker. Processes critical Error Detection and Correction memory events.";
        r"^kworker/R-ext4"       => "ext4 filesystem rescuer worker. Handles critical filesystem operations that cannot be deferred.";
        r"^kworker/R-inet_"      => "Network fragment rescuer worker. Processes critical IP packet fragment reassembly.";
        r"^kworker/R-ipmi"       => "IPMI rescuer worker. Handles critical hardware management interface events.";
        r"^kworker/R-ipv6"       => "IPv6 rescuer worker. Processes critical IPv6 address configuration events.";
        r"^kworker/R-kbloc"      => "Block device rescuer worker. Handles critical block I/O operations.", DOC_BLOCK;
        r"^kworker/R-kcryp"      => "Kernel crypto rescuer worker. Processes critical cryptographic operations.", DOC_CRYPTO;
        r"^kworker/R-kdmfl"      => "Device-mapper flush rescuer worker. Handles critical dm flush operations.";
        r"^kworker/R-kinte"      => "Kernel integrity rescuer worker. Processes critical integrity measurement/verification events.";
        r"^kworker/R-kstrp"      => "Kernel stream parser rescuer worker. Handles critical socket stream processing.";
        r"^kworker/R-kthro"      => "Kernel throttle rescuer worker. Processes critical I/O throttling events.";
        r"^kworker/R-md"         => "MD RAID rescuer worker. Handles critical software RAID operations.";
        r"^kworker/R-mld"        => "Multicast Listener Discovery rescuer worker. Processes critical IPv6 multicast events.";
        r"^kworker/R-mm_pe"      => "Memory management percpu rescuer worker. Handles critical per-CPU memory operations.", DOC_MEMORY;
        r"^kworker/R-netns"      => "Network namespace rescuer worker. Processes critical netns creation/deletion.";
        r"^kworker/R-rcu_g"      => "RCU grace period rescuer worker. Handles critical RCU synchronization.", DOC_RCU;
        r"^kworker/R-rcu_p"      => "RCU parallel rescuer worker. Assists with critical parallel RCU callback processing.", DOC_RCU;
        r"^kworker/R-scsi"       => "SCSI rescuer worker. Handles critical SCSI device operations.";
        r"^kworker/R-usb_h"      => "USB hub rescuer worker. Processes critical USB device connect/disconnect events.", DOC_USB;
        r"^kworker/R-write"      => "Writeback rescuer worker. Handles critical dirty page flushing to disk.";
        r"^kworker/R-xfs"        => "XFS filesystem rescuer worker. Handles critical XFS operations.";
        r"^kworker/R-"           => "Kernel rescuer worker. Guaranteed worker for a workqueue; executes critical deferred work when regular workers are all busy.", DOC_WORKQUEUE;
        r"^kworker/\d+:.*-events" => "Per-CPU general work queue worker. Processes deferred kernel work items (scheduled callbacks, cleanup tasks).", DOC_WORKQUEUE;
        r"^kworker/\d+:.*-mm_pe" => "Per-CPU memory management worker. Handles deferred memory operations (page cache, slab allocator).", DOC_MEMORY;
        r"^kworker/\d+:.*-cgroup" => "Per-CPU cgroup worker. Processes control group management tasks.", DOC_CGROUPS;
        r"^kworker/\d+:.*-inet"  => "Per-CPU network fragment worker. Handles IP packet fragment reassembly.";
        r"^kworker/\d+:.*-rcu"   => "RCU kworker. Processes Read-Copy-Update synchronization for lock-free data structures.", DOC_RCU;
        r"^kworker/u\d+"         => "Unbound kernel worker. Executes work items not pinned to a specific CPU; may migrate between cores.", DOC_WORKQUEUE;
        r"^kworker/\d+"          => "Per-CPU kernel worker thread. Executes deferred kernel work items from work queues bound to this CPU.", DOC_WORKQUEUE;

        // RCU threads
        r"^rcu_preempt$"         => "RCU preempt thread. Manages Read-Copy-Update grace periods for preemptible RCU (used by PREEMPT_RT).", DOC_RCU;
        r"^rcuog/\d+"            => "RCU offload grace-period kthread. Manages grace periods for offloaded RCU callbacks on this CPU group (rcu_nocbs).", DOC_RCU;
        r"^rcuop/\d+"            => "RCU offload callback kthread. Processes offloaded RCU callbacks for isolated CPUs (rcu_nocbs). Runs on housekeeping cores.", DOC_RCU;
        r"^rcuc/\d+"             => "Per-CPU RCU core thread. Processes RCU callbacks directly on this CPU. Present when rcu_nocbs is NOT set for this core.", DOC_RCU;
        r"^rcub/\d+"             => "RCU boost thread. Boosts priority of tasks blocking an RCU grace period to prevent priority inversion.", DOC_RCU;
        r"^rcu_"                 => "RCU subsystem thread. Part of the Read-Copy-Update mechanism for safe lock-free memory reclamation.", DOC_RCU;

        // Block / IO threads
        r"^kblockd"              => "Block device daemon. Processes deferred block I/O operations.", DOC_BLOCK;
        r"^blkcg_punt"           => "Block cgroup punt worker. Handles deferred block I/O cgroup accounting.", DOC_CGROUPS;
        r"^kswapd\d*"            => "Swap daemon. Reclaims memory pages when system memory is low. Can cause significant latency spikes on RT systems.", DOC_MEMORY;
        r"^khugepaged"           => "Huge page daemon. Scans and collapses regular pages into transparent huge pages. Can cause latency; consider disabling THP for RT.", DOC_HUGEPAGE;
        r"^kcompactd\d*"         => "Memory compaction daemon. Defragments physical memory for huge page allocation. Can cause latency spikes.", DOC_MEMORY;
        r"^writeback"            => "Writeback thread. Flushes dirty pages from page cache to disk.";
        r"^flush-"               => "Block device flush thread. Writes cached data to a specific block device.";
        r"^jbd2/"                => "ext4 journal thread. Manages journal commits for ext4 filesystem; writes metadata transactions to the journal.";
        r"^ext4-"                => "ext4 filesystem worker. Handles deferred filesystem operations (inode cleanup, orphan processing).";
        r"^dm-"                  => "Device-mapper thread. Handles LVM or dm-crypt I/O processing.";
        r"^dmcrypt_write"        => "dm-crypt write thread. Encrypts and writes data for LUKS/dm-crypt encrypted volumes.", DOC_CRYPTO;

        // Network threads
        r"^netns$"               => "Network namespace worker. Handles network namespace creation/deletion.";
        r"^napi/"                => "NAPI network poll thread. Processes network packets in threaded polling mode for better latency control.", DOC_NET;

        // System threads
        r"^kthreadd$"            => "Kernel thread daemon (PID 2). Parent of all kernel threads; spawns new kthreads on request from the kernel.";
        r"^init$"                => "Init process (PID 1). System initialization and service management (systemd).";
        r"^systemd"              => "systemd service manager. Manages system services, targets, and dependencies.";
        r"^kdevtmpfs$"           => "Device tmpfs manager. Automatically creates/removes device nodes in /dev when hardware is detected.";
        r"^oom_reaper$"          => "OOM reaper. Reclaims memory from processes killed by the Out-of-Memory killer.", DOC_MEMORY;
        r"^khungtaskd$"          => "Hung task detector. Warns about tasks stuck in uninterruptible sleep (D state) for too long.";
        r"^kauditd$"             => "Kernel audit daemon. Processes security audit log events from the kernel.", DOC_AUDIT;
        r"^card\d+-crtc"         => "DRM display CRTC thread. Handles display output timing and page flips for a GPU.";
        r"^ksmd$"                => "Kernel Same-page Merging daemon. Scans memory for identical pages and deduplicates them (KSM). Can cause latency; consider disabling for RT.", DOC_MEMORY;
        r"^pool_workqueue_rel"   => "Workqueue pool release thread. Cleans up unused worker pool resources.", DOC_WORKQUEUE;
        r"^psimon$"              => "Pressure Stall Information monitor. Tracks CPU, memory, and I/O pressure for resource management.";

        // Crypto
        r"^kcryptd"              => "Kernel crypto daemon. Processes disk encryption/decryption operations (dm-crypt/LUKS).", DOC_CRYPTO;
        r"^crypto$"              => "Crypto subsystem thread. Handles deferred cryptographic operations.", DOC_CRYPTO;

        // SCSI / Storage
        r"^scsi_"                => "SCSI subsystem thread. Handles SCSI device error recovery or scanning.";
        r"^usb-storage"          => "USB mass storage thread. Manages USB storage device I/O.", DOC_USB;
        r"^usbhid"               => "USB HID thread. Processes USB Human Interface Device events (keyboard, mouse).", DOC_USB;

        // IPMI
        r"^kipmi\d+"             => "IPMI kernel thread. Handles Intelligent Platform Management Interface communication for hardware monitoring/management.";

        // Filesystems
        r"^ecryptfs"             => "eCryptfs kernel thread. Handles encrypted filesystem operations.";
        r"^nfs"                  => "NFS client thread. Handles Network File System operations.";

        // Printk
        r"^pr/legacy"            => "Legacy printk thread. Handles kernel log output for legacy console drivers.";
        r"^pr/tty"               => "TTY printk thread. Handles kernel log output to serial/TTY consoles.";

        // EtherCAT / industrial
        r"^ec\d*_"               => "EtherCAT master thread. Handles real-time EtherCAT fieldbus communication cycle.", DOC_ETHERCAT;
        r"^ethercat"             => "EtherCAT thread. Part of the EtherCAT master stack for industrial real-time communication.", DOC_ETHERCAT;
        r"^ecat\."               => "EtherCAT application thread. User-space EtherCAT master process (e.g. mailbox handler, async I/O).", DOC_ETHERCAT;

        // Common user-space services
        r"^NetworkManager$"      => "NetworkManager daemon. Manages network connections (Ethernet, WiFi, VPN).";
        r"^chronyd$"             => "Chrony NTP daemon. Synchronizes system clock with network time servers. Important for distributed RT; clock sync affects coordinated motion.";
        r"^dbus-daemon$"         => "D-Bus message bus daemon. Provides inter-process communication for system services.";
        r"^sshd"                 => "OpenSSH server. Handles secure remote shell connections.";
        r"^cron$"                => "Cron daemon. Executes scheduled tasks.";
        r"^auditd$"              => "Linux audit daemon. Monitors and logs security-relevant events.", DOC_AUDIT;
        r"^automount$"           => "Autofs daemon. Automatically mounts filesystems on demand.";
        r"^agetty$"              => "Getty terminal handler. Manages virtual console login prompts.";
        r"^\(sd-pam\)$"          => "systemd PAM session scope. Manages user login session authentication.";
        r"^node_exporter$"       => "Prometheus node exporter. Exposes hardware and OS metrics for monitoring.";
        r"^prometheus$"          => "Prometheus monitoring server. Collects and stores time-series metrics.";
        r"^grafana"              => "Grafana dashboard server. Provides metric visualization and alerting.";
        r"^containerd"           => "Container runtime daemon. Manages container lifecycle for Docker/Kubernetes.";
        r"^dockerd"              => "Docker daemon. Manages Docker containers.";

        // RT application threads (common patterns)
        r"^cyclic_task$"         => "Cyclictest or cyclic RT task. Measures or performs periodic real-time scheduling; should run on isolated cores with SCHED_FIFO.", DOC_RT_WIKI;
        r"^ardx?-"               => "ARDX robot control thread. Part of the ARDX real-time robot control framework."
    ]
}

fn irq_descriptions() -> Vec<PatternDesc> {
    descs![
        r"(?i)xhci"              => "USB 3.x host controller. Handles all USB 3.0/3.1/3.2 device interrupts.", DOC_USB;
        r"(?i)ehci"              => "USB 2.0 host controller. Handles USB 2.0 device interrupts.", DOC_USB;
        r"(?i)ohci"              => "USB 1.1 host controller. Handles low-speed USB device interrupts.", DOC_USB;
        r"(?i)ahci"              => "SATA controller. Handles disk I/O completion interrupts for SATA drives.", DOC_BLOCK;
        r"(?i)nvme"              => "NVMe SSD controller. Handles I/O completion interrupts for NVMe storage.", DOC_BLOCK;
        r"(?i)enp\d+s\d+"        => "Ethernet NIC. Network packet receive/transmit interrupts.", DOC_NET;
        r"(?i)eth\d+"            => "Ethernet NIC. Network packet receive/transmit interrupts.", DOC_NET;
        r"(?i)iwl"               => "Intel WiFi adapter. Wireless network interrupts.";
        r"(?i)ath\d+"            => "Atheros WiFi adapter. Wireless network interrupts.";
        r"(?i)nvidia"            => "NVIDIA GPU. Rendering, display, and compute interrupts.";
        r"(?i)amdgpu"            => "AMD GPU. Rendering, display, and compute interrupts.";
        r"(?i)i915"              => "Intel integrated GPU. Rendering and display interrupts.";
        r"(?i)snd"               => "Sound device. Audio playback/capture interrupts.";
        r"(?i)hda"               => "HD Audio controller. Audio device interrupts.";
        r"(?i)rtc"               => "Real-time clock. Timer alarm and periodic interrupts.", DOC_TIMERS;
        r"(?i)acpi"              => "ACPI. Power management and hardware event interrupts (thermal, buttons, lid).";
        r"(?i)i2c"               => "I2C bus controller. I2C device communication interrupts.";
        r"(?i)spi"               => "SPI bus controller. SPI device communication interrupts.";
        r"(?i)gpio"              => "GPIO controller. Pin state change interrupts.";
        r"(?i)can"               => "CAN bus controller. CAN network communication interrupts.";
        r"(?i)uart|serial"       => "Serial port controller. UART data interrupts.";
        r"(?i)ethercat|ec_"      => "EtherCAT controller. Real-time fieldbus interrupts for industrial devices.", DOC_ETHERCAT;
        r"(?i)ipmi"              => "IPMI controller. Hardware management and monitoring interrupts.";
        r"(?i)AMD-Vi"            => "AMD IOMMU. I/O memory mapping and device isolation interrupts. Routes and remaps device interrupts.", DOC_IOMMU;
        r"(?i)dmar"              => "Intel IOMMU (VT-d). I/O memory mapping and device isolation interrupts.", DOC_IOMMU;
        r"(?i)mei"               => "Intel Management Engine. ME firmware communication interrupts.";
        r"(?i)pcie.*err"         => "PCIe error handler. PCI Express bus error interrupts.", DOC_PCI;
        r"(?i)IR-PCI-MSI"        => "PCI MSI via interrupt remapping. Hardware device interrupt routed through IOMMU for isolation.", DOC_PCI;
        r"(?i)PCI-MSI"           => "PCI Message Signaled Interrupt. Direct hardware device interrupt via PCI; more efficient than legacy pin-based interrupts.", DOC_PCI;
        r"(?i)IR-IO-APIC"        => "I/O APIC via interrupt remapping. Legacy interrupt routed through IOMMU.";
        r"(?i)IO-APIC"           => "I/O APIC interrupt. Legacy pin-based hardware interrupt routed through the I/O APIC.";
        r"^irq\d+$"              => "Unused or reserved IRQ line. No device currently registered for this interrupt number."
    ]
}

static KERNEL_PARAMS: &[(&str, &str, Option<&str>)] = &[
    (
        "isolcpus",
        "Isolates CPUs from the general scheduler. Isolated cores won't run any tasks unless explicitly pinned via taskset/cpuset. Essential for deterministic RT; keeps housekeeping work off your RT cores.",
        Some("https://docs.kernel.org/admin-guide/kernel-parameters.html"),
    ),
    (
        "nohz_full",
        "Enables adaptive-ticks (tickless) mode on listed CPUs. When only one task runs on an isolated core, the kernel stops the periodic timer tick, eliminating timer interrupt jitter. Requires isolcpus.",
        Some("https://docs.kernel.org/timers/no_hz.html"),
    ),
    (
        "rcu_nocbs",
        "Offloads RCU (Read-Copy-Update) callback processing from listed CPUs to dedicated kthreads on housekeeping cores. Without this, RCU callbacks can run on isolated cores and cause latency spikes.",
        Some(DOC_RCU),
    ),
    (
        "rcu_nocb_poll",
        "Makes RCU nocb kthreads poll for callbacks instead of being woken by IPIs. Eliminates inter-processor interrupts to isolated cores at the cost of slightly higher CPU usage on housekeeping cores.",
        Some(DOC_RCU),
    ),
    (
        "nosmt",
        "Disables Simultaneous Multi-Threading (HyperThreading). SMT siblings share L1 cache, execution units, and TLB; causing unpredictable latency on RT cores.",
        Some(DOC_ISOLCPUS),
    ),
    (
        "irqaffinity",
        "Sets the default CPU affinity for IRQs at boot. Use this to steer IRQs away from isolated cores by default (e.g. irqaffinity=0-3).",
        Some(DOC_ISOLCPUS),
    ),
    (
        "skew_tick",
        "Offsets the periodic timer tick on each CPU by a small random amount. Prevents all CPUs from ticking simultaneously, reducing lock contention on shared data structures.",
        Some(DOC_TIMERS),
    ),
    (
        "tsc",
        "Controls the Time Stamp Counter clocksource. 'tsc=reliable' skips TSC watchdog verification, avoiding periodic cross-CPU synchronization overhead on RT systems.",
        Some(DOC_TIMERS),
    ),
    (
        "idle",
        "Controls the CPU idle driver. 'idle=poll' keeps CPUs in a busy-polling loop instead of entering C-states, giving the fastest wake-up at the cost of power consumption.",
        Some(DOC_CPUIDLE),
    ),
    (
        "processor.max_cstate",
        "Limits the deepest CPU C-state (idle state). C0=active, C1=halt, C2+=deep sleep. Set to 0 or 1 for lowest wake-up latency on RT systems.",
        Some(DOC_CPUIDLE),
    ),
    (
        "intel_idle.max_cstate",
        "Limits the Intel idle driver's deepest C-state. Similar to processor.max_cstate but specific to the Intel idle driver.",
        Some(DOC_CPUIDLE),
    ),
    (
        "amd_pstate",
        "Controls the AMD P-state CPU frequency driver. 'passive' mode lets the kernel manage frequencies without hardware autonomous control; more predictable for RT.",
        Some(DOC_CPUIDLE),
    ),
    (
        "mce",
        "Machine Check Exception configuration. 'mce=off' disables MCE polling which can cause latency, but at the risk of missing hardware errors.",
        Some(DOC_ISOLCPUS),
    ),
    (
        "nowatchdog",
        "Disables the NMI watchdog. The watchdog uses Non-Maskable Interrupts that can interrupt even the highest priority RT tasks and add jitter.",
        Some(DOC_ISOLCPUS),
    ),
    (
        "nosoftlockup",
        "Disables the soft lockup detector. On isolated cores running long RT loops, the detector would falsely report lockups. Safe to disable when isolcpus is in use.",
        Some(DOC_ISOLCPUS),
    ),
    (
        "nmi_watchdog",
        "Controls the NMI watchdog. Set to 0 to disable. NMIs cannot be masked and will interrupt even the highest priority RT tasks.",
        Some(DOC_ISOLCPUS),
    ),
    (
        "hugepages",
        "Pre-allocates huge pages (2MB) at boot. Pre-allocation avoids runtime allocation latency. RT applications should use huge pages for deterministic memory access times.",
        Some(DOC_HUGEPAGE),
    ),
    (
        "transparent_hugepage",
        "Controls transparent huge pages. 'never' disables THP, avoiding khugepaged compaction latency spikes. Recommended for RT workloads.",
        Some(DOC_HUGEPAGE),
    ),
    (
        "rcupdate.rcu_cpu_stall_suppress",
        "Suppresses RCU CPU stall warnings. Set to 1 on isolated cores where long non-preemptible sections are expected.",
        Some(DOC_RCU),
    ),
    (
        "nomodeset",
        "Disables kernel modesetting for graphics. The kernel won't initialize GPU drivers; useful for headless RT servers to avoid GPU interrupt overhead.",
        None,
    ),
    ("quiet", "Suppresses most boot messages. Reduces console output during startup.", None),
    (
        "console",
        "Configures kernel console output device. 'ttyS0,115200n8' sends output to serial port for remote management.",
        None,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_compiles_and_known_names_resolve() {
        assert!(!THREADS.is_empty() && !IRQS.is_empty());
        assert!(thread("irq/125-enp4s0-TxRx-0").unwrap().text.starts_with("Ethernet NIC"));
        assert!(thread("ksoftirqd/3").unwrap().text.starts_with("Per-CPU soft IRQ"));
        assert_eq!(thread("my_app"), None);
        assert!(irq("xhci_hcd", "IR-PCI-MSI", &[]).unwrap().text.starts_with("USB 3.x"));
        assert!(kernel_param("isolcpus").unwrap().doc_url.is_some());
        assert_eq!(kernel_param("root"), None);
    }
}
