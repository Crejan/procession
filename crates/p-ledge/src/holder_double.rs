//! A key holder that asks, answered from a script, for tests: what a holder in hardware shows on the reader's
//! side (the plan's list of what the fake must model). Signatures are real, from software keys; each prompt is
//! one step of the script and is counted, so two signatures with a key that asks need two steps.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::error::{Error, Result};
use crate::holder::{
    Ask, Closed, Ending, FailReason, Failure, HeldKey, KeyHolder, KeyPurpose, KeyStore, KeyType, Protection, words_fit,
};
use crate::testing::TestDir;

/// What the person or the system does at one prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The person says yes.
    Yes,
    /// The person cancels the prompt.
    Cancel,
    /// Nobody answers: the prompt stays until it is stopped or its time is up.
    Hold,
    /// The screen is locked: no prompt, at once.
    Locked,
    /// Wrong fingers until the retry limit.
    NotRecognised,
    /// A pair of domain and code the holder's table does not know.
    Unknown,
    /// The hardware no longer signs with the key.
    KeyGone,
    /// The holder process dies in the middle of the call.
    Die,
}

/// What a test sees of the double after it was handed to pledge.
#[derive(Clone, Default)]
pub struct Script {
    steps: Arc<Mutex<VecDeque<Step>>>,
    prompts: Arc<Mutex<Vec<String>>>,
}

impl Script {
    /// Adds the answer to a prompt still to come.
    pub fn push(&self, step: Step) {
        self.steps.lock().expect("lock").push_back(step);
    }

    /// The words of every prompt raised, each from a fresh context, in order.
    pub fn prompts(&self) -> Vec<String> {
        self.prompts.lock().expect("lock").clone()
    }

    /// Takes away the answers no prompt came for; how many there were.
    pub fn take_unasked(&self) -> usize {
        self.steps.lock().expect("lock").drain(..).count()
    }
}

struct Key {
    blob: Vec<u8>,
    protection: Protection,
    purpose: KeyPurpose,
    ended: bool,
}

/// The double.
pub struct ScriptedHolder {
    store: KeyStore,
    keys: Vec<Key>,
    script: Script,
    dead: bool,
    _dir: TestDir,
}

impl ScriptedHolder {
    /// A double with no keys, and the script that drives it.
    pub fn new() -> (Self, Script) {
        let dir = TestDir::new("holder-double");
        let store = KeyStore::open(&dir.path().join("keys")).expect("store");
        let script = Script::default();
        (Self { store, keys: Vec::new(), script: script.clone(), dead: false, _dir: dir }, script)
    }

    /// One prompt: a fresh context, the words shown, the script's next step. `None` when the person said yes.
    fn prompt<T>(&mut self, ask: &Ask<'_>) -> std::result::Result<(), Ending<T>> {
        let step = self.script.steps.lock().expect("lock").pop_front();
        let Some(step) = step else { return Err(Ending::Failed(Failure::holder("no step left in the script"))) };
        if !matches!(step, Step::Locked | Step::Die) {
            self.script.prompts.lock().expect("lock").push(ask.words.to_owned());
        }
        let failed = |reason, domain: &str, code| {
            Err(Ending::Failed(Failure { reason, domain: domain.into(), code, text: String::new() }))
        };
        match step {
            Step::Yes => Ok(()),
            Step::Cancel => Err(Ending::Declined),
            // The person never lets go: the prompt ends when pledge stops it.
            Step::Hold => crate::testing::guard::until("pledge stops the prompt", || {
                (ask.wait.cancelled)().then_some(Err(Ending::Closed(Closed::Stopped)))
            }),
            Step::Locked => Err(Ending::CannotAskNow),
            Step::NotRecognised => failed(FailReason::NotRecognised, "com.apple.LocalAuthentication", -1),
            Step::Unknown => failed(FailReason::System, "com.apple.LocalAuthentication", -1004),
            Step::KeyGone => Err(Ending::KeyEnded),
            Step::Die => {
                self.dead = true;
                Err(Ending::Failed(Failure::holder("the key holder has gone")))
            }
        }
    }

    fn before<T>(&self, ask: &Ask<'_>) -> std::result::Result<(), Ending<T>> {
        if self.dead {
            return Err(Ending::Failed(Failure::holder("the key holder has gone")));
        }
        if !words_fit(ask.words) {
            return Err(Ending::Failed(Failure {
                reason: FailReason::Words,
                domain: String::new(),
                code: 0,
                text: String::new(),
            }));
        }
        Ok(())
    }

    fn index(&self, blob: &[u8]) -> Option<usize> {
        self.keys.iter().position(|key| key.blob == blob)
    }
}

impl KeyHolder for ScriptedHolder {
    fn asks(&self) -> bool {
        true
    }

    fn list(&mut self) -> Result<Vec<HeldKey>> {
        let metas = self.store.list();
        Ok(self
            .keys
            .iter()
            .map(|key| HeldKey {
                blob: key.blob.clone(),
                meta: metas
                    .iter()
                    .find(|(blob, _)| *blob == key.blob)
                    .map(|(_, meta)| meta.to_vec())
                    .unwrap_or_default(),
                protection: key.protection,
                purpose: key.purpose,
                ended: key.ended,
            })
            .collect())
    }

    fn sign(&mut self, blob: &[u8], data: &[u8], ask: &Ask<'_>) -> Ending<Vec<u8>> {
        if let Err(ending) = self.before(ask) {
            return ending;
        }
        let Some(index) = self.index(blob) else { return Ending::Failed(Failure::holder("no such key")) };
        if self.keys[index].ended {
            return Ending::KeyEnded;
        }
        if self.keys[index].protection == Protection::Presence {
            match self.prompt(ask) {
                Ok(()) => {}
                Err(Ending::KeyEnded) => {
                    self.keys[index].ended = true;
                    return Ending::KeyEnded;
                }
                Err(ending) => return ending,
            }
        }
        self.store.sign(blob, data).map_or_else(|e| Ending::Failed(Failure::holder(e.to_string())), Ending::Done)
    }

    fn check(&mut self, ask: &Ask<'_>) -> Ending<()> {
        if let Err(ending) = self.before(ask) {
            return ending;
        }
        self.prompt(ask).map_or_else(|ending| ending, Ending::Done)
    }

    fn create(
        &mut self,
        key_type: KeyType,
        meta: &[u8],
        protection: Protection,
        purpose: KeyPurpose,
    ) -> Result<Vec<u8>> {
        if self.dead {
            return Err(Error::Holder("the key holder has gone".into()));
        }
        if protection != purpose.fitting() {
            return Err(Error::Holder("the protection does not fit the purpose".into()));
        }
        let blob = self.store.create(key_type, meta)?;
        self.keys.push(Key { blob: blob.clone(), protection, purpose, ended: false });
        Ok(blob)
    }

    fn retire(&mut self, blob: &[u8], ask: &Ask<'_>) -> Ending<()> {
        if let Err(ending) = self.before(ask) {
            return ending;
        }
        let Some(index) = self.index(blob) else { return Ending::Failed(Failure::holder("no such key")) };
        let asks = self.keys[index].protection == Protection::Presence && !self.keys[index].ended;
        if let Err(ending) = if asks { self.prompt::<()>(ask) } else { Ok(()) } {
            return ending;
        }
        self.keys.remove(index);
        self.store.retire(blob).map_or_else(|e| Ending::Failed(Failure::holder(e.to_string())), Ending::Done)
    }
}

/// The caller against the double: a request in mode `ask` where the confirmed approval key asks.
mod tests {
    use p_act::exchange::{Outcome as Result_, PledgeReason};
    use p_act::sign::ApprovalKind;

    use std::sync::atomic::Ordering;

    use super::{Script, ScriptedHolder, Step};
    use crate::approvals_tests::{Agent, INTERNAL, Lab, approval, dialogs, hold, no, refusal};
    use crate::dialog::Outcome;

    /// A lab with the double, an agent issued with one touch of the delegation key, and `steps` to come.
    fn lab(steps: &[Step]) -> (Lab, Script, Agent) {
        let (holder, script) = ScriptedHolder::new();
        let mut lab = Lab::holding(Box::new(holder));
        script.push(Step::Yes);
        let agent = lab.default_agent();
        for step in steps {
            script.push(*step);
        }
        (lab, script, agent)
    }

    #[test]
    fn in_one_step_the_touch_is_the_yes_and_every_signature_asks_again() {
        let (mut lab, script, agent) = lab(&[Step::Yes, Step::Yes]);
        for params in [["a=1"], ["a=2"]] {
            lab.rig.dialogs.push(hold());
            let (request, sig) = lab.make(&agent, &params, INTERNAL);
            let answer = lab.connect().ask(&request, &sig);
            assert_eq!(lab.verifies(&request, approval(&answer)), ApprovalKind::Confirmed);
        }
        assert_eq!(dialogs(&lab), 2, "each request's dialog, and no second question");
        let prompts = script.prompts();
        assert_eq!(prompts.len(), 3, "the delegation's touch, then one per approval: {prompts:?}");
        assert_eq!(prompts[1], "approve rt procs of probe on a.example");
    }

    #[test]
    fn a_declined_presence_check_gives_no_approval() {
        let (mut lab, _, agent) = lab(&[Step::Cancel]);
        lab.rig.dialogs.push(hold());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert!(matches!(lab.connect().ask(&request, &sig).outcome, Result_::Declined));
        assert_eq!(lab.results(), [("declined".to_owned(), None)]);
    }

    #[test]
    fn a_no_in_the_dialog_stops_the_prompt_and_is_a_decline() {
        let (mut lab, script, agent) = lab(&[Step::Hold]);
        let raised = script.clone();
        lab.rig.dialogs.once_shown(move || {
            crate::testing::guard::holds("the prompt is raised with the dialog", || raised.prompts().len() == 2);
        });
        lab.rig.dialogs.push(no());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert!(matches!(lab.connect().ask(&request, &sig).outcome, Result_::Declined));
        assert_eq!(script.prompts().len(), 2, "the prompt was raised with the dialog");
        // A no before the prompt is up: no prompt at all.
        let (mut lab, script, agent) = self::lab(&[Step::Hold]);
        lab.rig.dialogs.push(no());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert!(matches!(lab.connect().ask(&request, &sig).outcome, Result_::Declined));
        assert_eq!(script.prompts().len(), 1, "only the delegation's");
    }

    /// The trap of one step: a touch must not approve what pledge's dialog did not show.
    #[test]
    fn a_dialog_that_cannot_be_shown_or_breaks_stops_the_prompt_and_nothing_is_approved() {
        // Never shown: the prompt is not raised at all, although the holder would say yes.
        let (mut lab, script, agent) = lab(&[Step::Yes]);
        lab.rig.dialogs.push(Outcome::Unavailable);
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert_eq!(refusal(&lab.connect().ask(&request, &sig)), PledgeReason::Unavailable);
        assert_eq!(script.prompts().len(), 1, "only the delegation's: no prompt without the dialog");
        let entry = &lab.entries()[0];
        assert!(entry["why"].as_str().is_some_and(|why| why.contains("dialog")), "{entry}");
        assert!(entry["key"].is_null(), "nothing was signed: {entry}");
        // Not the person's no: not stored, and the same bytes are asked again.
        lab.rig.dialogs.push(hold());
        let answer = lab.connect().ask(&request, &sig);
        assert_eq!(lab.verifies(&request, approval(&answer)), ApprovalKind::Confirmed);
    }

    #[test]
    fn a_locked_screen_is_asked_again_and_never_refused() {
        let (mut lab, script, agent) = lab(&[Step::Locked, Step::Yes]);
        lab.rig.dialogs.push(hold());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        let mut svc = lab.connect();
        svc.submit(&request, &sig);
        // The screen is locked: pledge waits a little, then asks again.
        let paused = &lab.rig.shared.approvals.stops.paused;
        crate::testing::guard::holds("pledge waits before it asks again", || paused.load(Ordering::SeqCst) == 1);
        lab.rig.dialogs.hand.advance(std::time::Duration::from_secs(5));
        let answer = svc.answer();
        assert_eq!(lab.verifies(&request, approval(&answer)), ApprovalKind::Confirmed);
        assert_eq!(script.prompts().len(), 2, "no prompt while locked, one after");
    }

    #[test]
    fn wrong_fingers_twice_are_refused_not_declined() {
        let (mut lab, script, agent) = lab(&[Step::NotRecognised, Step::NotRecognised]);
        lab.rig.dialogs.push(hold());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert_eq!(refusal(&lab.connect().ask(&request, &sig)), PledgeReason::PresenceFailed);
        assert_eq!(script.prompts().len(), 3, "asked once more after the first failure");
    }

    #[test]
    fn a_failed_presence_check_is_presence_failed_and_may_be_sent_again() {
        // An ending the holder's table does not know.
        let (mut lab, _, agent) = lab(&[Step::Unknown, Step::Yes]);
        lab.rig.dialogs.push(hold());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert_eq!(refusal(&lab.connect().ask(&request, &sig)), PledgeReason::PresenceFailed);
        let failed = &lab.entries()[0];
        assert_eq!((failed["result"].as_str(), failed["reason"].as_str()), (Some("refused"), Some("presence-failed")));
        assert_eq!(failed["holder"], serde_json::json!({"domain": "com.apple.LocalAuthentication", "code": -1004}));
        // Not stored: the same bytes are asked again, and the touch is the yes.
        lab.rig.dialogs.push(hold());
        let answer = lab.connect().ask(&request, &sig);
        assert_eq!(lab.verifies(&request, approval(&answer)), ApprovalKind::Confirmed);
    }

    #[test]
    fn a_holder_that_dies_mid_prompt_gives_no_approval() {
        let (mut lab, _, agent) = lab(&[Step::Die]);
        lab.rig.dialogs.push(hold());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert_eq!(refusal(&lab.connect().ask(&request, &sig)), PledgeReason::Unavailable);
    }

    #[test]
    fn a_key_that_ended_is_refused_and_listed_as_ended() {
        let (mut lab, _, agent) = lab(&[Step::KeyGone]);
        lab.rig.dialogs.push(hold());
        let (request, sig) = lab.make(&agent, &[], INTERNAL);
        assert_eq!(refusal(&lab.connect().ask(&request, &sig)), PledgeReason::Unavailable);
        lab.rig.shared.reload_keys().expect("list");
        assert!(lab.rig.shared.key_with_purpose("confirmed").expect("key").ended);
    }
}
