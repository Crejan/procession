//! What `events.subscribe` on `control.sock` delivers: every entry of the record as it is written, and the state of
//! jobs as it changes.
//!
//! No event is the only carrier of a fact (ADR `mac-apps-from-atticus-behind-the-sockets`, point 2): an entry of the
//! record is also read by the command `record`, with the `seq` the event carries, and a job's state by `jobs.list`. A
//! subscriber that does not keep up is dropped with the event `lost`, never waited for: it reads the state again and
//! subscribes again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::control::SCHEMA_VERSION;

/// How many events one subscriber may have waiting.
pub const QUEUE: usize = 256;

struct Subscriber {
    queue: SyncSender<Arc<Value>>,
    lost: Arc<AtomicBool>,
}

/// What a subscriber reads from.
pub struct Subscription {
    /// The events, in the order they happened.
    pub events: Receiver<Arc<Value>>,
    /// Set when the subscriber was dropped for not keeping up: the events that are left are all it will get.
    pub lost: Arc<AtomicBool>,
}

/// All who are subscribed.
#[derive(Default)]
pub struct Bus {
    subscribers: Mutex<Vec<Subscriber>>,
}

/// The message of an event of the record: `seq` is the entry's, `data` the entry.
#[must_use]
pub fn of_entry(entry: Value) -> Value {
    let name = entry
        .get(if entry["type"] == "event" { "event" } else { "type" })
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    json!({"schema_version": SCHEMA_VERSION, "type": "event", "name": name, "seq": entry["seq"].clone(), "data": entry})
}

/// The message of an event that is not an entry of the record.
#[must_use]
pub fn of_state(name: &str, data: Value) -> Value {
    json!({"schema_version": SCHEMA_VERSION, "type": "event", "name": name, "data": data})
}

impl Bus {
    /// Starts a subscription: it gets every event published from now on.
    ///
    /// # Panics
    ///
    /// If the list of subscribers was poisoned.
    pub fn subscribe(&self) -> Subscription {
        let (queue, events) = sync_channel(QUEUE);
        let lost = Arc::new(AtomicBool::new(false));
        self.subscribers.lock().expect("subscribers").push(Subscriber { queue, lost: Arc::clone(&lost) });
        Subscription { events, lost }
    }

    /// Whether anybody is subscribed; the entry is parsed only if so.
    ///
    /// # Panics
    ///
    /// If the list of subscribers was poisoned.
    pub fn active(&self) -> bool {
        !self.subscribers.lock().expect("subscribers").is_empty()
    }

    /// Hands `message` to everybody. Never waits: a subscriber with [`QUEUE`] events waiting is dropped, and one
    /// whose reader has gone is forgotten.
    ///
    /// # Panics
    ///
    /// If the list of subscribers was poisoned.
    pub fn publish(&self, message: &Value) {
        let message = Arc::new(message.clone());
        self.subscribers.lock().expect("subscribers").retain(|subscriber| {
            match subscriber.queue.try_send(Arc::clone(&message)) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) => {
                    subscriber.lost.store(true, Ordering::SeqCst);
                    false
                }
                Err(TrySendError::Disconnected(_)) => false,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_an_event_named_by_its_event_or_its_type_and_carries_its_seq() {
        let event = of_entry(json!({"type": "event", "event": "key-created", "seq": 7}));
        assert_eq!(
            (event["name"].as_str(), event["seq"].as_u64(), event["type"].as_str()),
            (Some("key-created"), Some(7), Some("event"))
        );
        assert_eq!(event["data"]["event"], "key-created");
        let request = of_entry(json!({"type": "signing-request", "seq": 8, "result": "approved"}));
        assert_eq!(request["name"], "signing-request");
    }

    #[test]
    fn events_reach_every_subscriber_in_order_and_one_that_does_not_keep_up_is_dropped_and_told_so() {
        let bus = Bus::default();
        assert!(!bus.active());
        let quick = bus.subscribe();
        let slow = bus.subscribe();
        assert!(bus.active());
        for n in 0..=QUEUE {
            bus.publish(&json!({"n": n}));
            // The quick one reads as it goes.
            assert_eq!(quick.events.try_recv().expect("an event")["n"], n);
        }
        assert!(slow.lost.load(Ordering::SeqCst), "{QUEUE} waiting and one more");
        assert!(!quick.lost.load(Ordering::SeqCst));
        assert_eq!(slow.events.try_iter().count(), QUEUE, "what was queued is still read");
        // Only the quick one is left.
        bus.publish(&json!({"n": "after"}));
        assert_eq!(quick.events.try_recv().expect("an event")["n"], "after");
        assert!(slow.events.try_recv().is_err());
        drop(quick);
        bus.publish(&json!({"n": "none left"}));
        assert!(!bus.active(), "a reader that has gone is forgotten");
    }
}
