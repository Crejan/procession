//! The HTTP transport of `probe serve` is `p_act::service::http`'s (`hyper`, HTTP/1, one request per connection, around the MCP
//! layer): the same for every service.

pub use p_act::service::http::{
    ChannelBody, HEADER_TIMEOUT, HttpSettings, Incoming, Limits, MAX_CONNECTIONS, accept_loop, serve, serve_connection,
};
