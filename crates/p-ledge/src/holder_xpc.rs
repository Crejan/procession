//! The Mac's libxpc for the key holder's service (`holder_service.rs`) and for pledge's bound key service
//! (`bound_service.rs`): the bindings are `p_ermit::xpc`, shared with preserve's helper; this adapts them to what each
//! of the two needs of a Mac. It builds for macOS only.

use std::sync::Arc;

use p_ermit::xpc::{Accept, Connection, OwnTeam};

use crate::bound_service;
use crate::code_identity::Direct;
use crate::holder_service::{Inbox, System};

/// The Mac pledge runs on.
pub(crate) struct Mac;

impl System for Mac {
    fn own_team(&self) -> OwnTeam {
        p_ermit::xpc::own_team()
    }

    fn connect(&self, name: &str, requirement: &str, inbox: Inbox) -> std::result::Result<Arc<dyn Connection>, String> {
        p_ermit::xpc::connect(name, requirement, Box::new(move |event| inbox.take(event)))
    }
}

impl bound_service::System for Mac {
    fn listen(
        &self,
        name: &str,
        requirement: &str,
        accept: Accept,
        ended: Box<dyn Fn() + Send + Sync>,
    ) -> std::result::Result<(), String> {
        p_ermit::xpc::listen(name, requirement, accept, ended)
    }

    fn signature(&self, process: i32) -> Option<Direct> {
        crate::code_identity::connecting_is(Some(process), None)
    }
}
