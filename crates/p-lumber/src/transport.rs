//! The middleware seam. The views (`list`, `nodes`, `inspect`, `echo`, `stat`) see only these types; iceoryx2 is
//! one implementation, not built yet. Strings here come from other processes and are put out only through
//! `p_ermit::text`.

use std::time::Duration;

use serde::Serialize;

/// Messaging pattern of a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessagingPattern {
    /// Publish/subscribe: listed and measured.
    PublishSubscribe,
    /// Events: listed only.
    Event,
    /// Request/response: listed only.
    RequestResponse,
    /// Anything the transport does not name.
    Unknown,
}

/// Whether a type has a fixed size or is a slice of elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeVariant {
    /// One value of `size` bytes.
    FixedSize,
    /// A slice; `size` is one element's.
    Dynamic,
}

/// A payload or user header type as the service's static configuration records it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TypeDetail {
    /// Fixed or slice.
    pub variant: TypeVariant,
    /// The type name the publisher recorded.
    pub type_name: String,
    /// Size in bytes.
    pub size: usize,
    /// Alignment in bytes.
    pub alignment: usize,
}

/// One service, as `list` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ServiceInfo {
    /// The service name.
    pub name: String,
    /// Its messaging pattern.
    pub pattern: MessagingPattern,
    /// Payload type; publish/subscribe only.
    pub payload: Option<TypeDetail>,
    /// User header type; publish/subscribe only.
    pub user_header: Option<TypeDetail>,
    /// Connected publishers.
    pub publishers: u32,
    /// Connected subscribers.
    pub subscribers: u32,
    /// Nodes attached to the service whose process is gone.
    pub dead_nodes: u32,
}

/// The static configuration of one service, as `inspect` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ServiceConfig {
    /// What `list` shows.
    pub info: ServiceInfo,
    /// Samples a late subscriber receives.
    pub history_size: Option<usize>,
    /// Samples a subscriber can hold before it loses some.
    pub subscriber_max_buffer_size: Option<usize>,
    /// Upper bound of publishers.
    pub max_publishers: Option<usize>,
    /// Upper bound of subscribers.
    pub max_subscribers: Option<usize>,
    /// Upper bound of nodes.
    pub max_nodes: Option<usize>,
    /// Key/value attributes of the service.
    pub attributes: Vec<(String, String)>,
}

/// State of a node's process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    /// Running.
    Alive,
    /// Gone, with resources left behind.
    Dead,
    /// Not readable by this user.
    Inaccessible,
}

/// One node, as `nodes` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NodeInfo {
    /// The node name, if it has one and is readable.
    pub name: Option<String>,
    /// The process.
    pub pid: u32,
    /// The process's comm, if readable.
    pub comm: Option<String>,
    /// Its state.
    pub state: NodeState,
}

/// One received sample, borrowed from the transport for the duration of a callback.
#[derive(Clone, Copy, Debug)]
pub struct SampleView<'a> {
    /// Receive time, `CLOCK_MONOTONIC` nanoseconds.
    pub arrival_ns: u64,
    /// The payload bytes.
    pub payload: &'a [u8],
    /// The user header bytes; empty without one.
    pub user_header: &'a [u8],
}

/// How a subscription notices samples; the output names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "method")]
pub enum Wakeup {
    /// Waits on the event service of the same name.
    Notifier,
    /// Polls; the result is no finer than `resolution_ns`.
    Poll {
        /// Time between two polls.
        resolution_ns: u64,
    },
}

/// Why a transport call failed.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// No such service.
    #[error("no such service")]
    NoService,
    /// The service is not publish/subscribe.
    #[error("the service is not publish/subscribe")]
    NotPublishSubscribe,
    /// The middleware failed; the text is the transport's, already escaped.
    #[error("{0}")]
    Middleware(String),
}

/// A subscription to one publish/subscribe service, opened without the publisher's type.
pub trait Subscription {
    /// The payload type from the service's static configuration.
    fn payload(&self) -> &TypeDetail;
    /// The user header type.
    fn user_header(&self) -> &TypeDetail;
    /// How samples are noticed.
    fn wakeup(&self) -> Wakeup;
    /// Waits up to `timeout` and hands every sample available to `on_sample`; returns how many.
    ///
    /// # Errors
    /// When the middleware fails.
    fn receive(
        &mut self,
        timeout: Duration,
        on_sample: &mut dyn FnMut(SampleView<'_>),
    ) -> Result<usize, TransportError>;
}

/// A middleware.
pub trait Transport {
    /// Every service of the host.
    ///
    /// # Errors
    /// When the middleware fails.
    fn services(&self) -> Result<Vec<ServiceInfo>, TransportError>;
    /// Every node of the host.
    ///
    /// # Errors
    /// When the middleware fails.
    fn nodes(&self) -> Result<Vec<NodeInfo>, TransportError>;
    /// The static configuration of `service`.
    ///
    /// # Errors
    /// When the service does not exist or the middleware fails.
    fn inspect(&self, service: &str) -> Result<ServiceConfig, TransportError>;
    /// A subscription to `service`.
    ///
    /// # Errors
    /// When the service does not exist, is not publish/subscribe, or the middleware fails.
    fn subscribe(&self, service: &str) -> Result<Box<dyn Subscription>, TransportError>;
}
