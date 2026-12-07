//! The Mac's libxpc for the key holder's service (`holder_service.rs`): the bindings are `p_ermit::xpc`, shared with
//! preserve's helper; this adapts them to the [`System`] that the service starts with. It builds for macOS only.

use std::sync::Arc;

use p_ermit::xpc::Connection;

use crate::holder_service::{Inbox, System};

/// The Mac pledge runs on.
pub(crate) struct Mac;

impl System for Mac {
    fn own_team(&self) -> Option<String> {
        p_ermit::xpc::own_team()
    }

    fn connect(&self, name: &str, requirement: &str, inbox: Inbox) -> std::result::Result<Arc<dyn Connection>, String> {
        p_ermit::xpc::connect(name, requirement, Box::new(move |event| inbox.take(event)))
    }
}
