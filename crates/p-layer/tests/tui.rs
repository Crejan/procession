//! `player tui`: a change leaves the screen's state only through the confirmation (T1).

use p_layer::tui::{App, Effect, Key, Method, Tab};
use serde_json::json;

/// An app that has read a thread, a unit and a change of the person's.
fn fixture() -> App {
    let mut app = App::new();
    app.feed(
        Tab::Threads,
        Ok(json!({ "threads": [{ "pid": 4700, "tid": 4711, "uid": 1000, "comm": "rt-loop", "policy": "other",
                                  "priority": 0, "nice": 0, "allowed": "0-23" }] })),
    );
    app.feed(Tab::Irqs, Ok(json!({ "irqs": [{ "irq": 33, "name": "eth0", "affinity": "0-23" }] })));
    app.feed_units(Ok(vec![json!({ "workspace": "ws", "units": [{ "name": "a.service", "link": "enabled",
                                  "linked": true, "active_state": "active", "sub_state": "running", "tuning": {} }] })]));
    app.feed_changes(Ok(json!({ "changes": [{ "id": "c0ffee00-1", "tid": 4711, "comm": "rt-loop", "knob": "nice",
                                  "from": 0, "to": 5, "effective": 5 }] })));
    app
}

fn keys(app: &mut App, text: &str) -> Vec<Effect> {
    text.chars().map(|c| app.key(Key::Char(c))).collect()
}

fn sends(effects: &[Effect]) -> usize {
    effects.iter().filter(|e| matches!(e, Effect::Send(_))).count()
}

/// Every key a person can press, once.
fn every_key() -> Vec<Key> {
    let mut all: Vec<Key> = (0x20u8..0x7f).map(|b| Key::Char(char::from(b))).collect();
    all.extend([
        Key::Enter,
        Key::Esc,
        Key::Tab,
        Key::Backspace,
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::PageUp,
        Key::PageDown,
        Key::Home,
        Key::End,
    ]);
    all
}

#[test]
fn a_change_is_sent_only_after_the_confirmation() {
    // The thread's tune: the form, then the confirmation, which shows the request that `y` sends.
    let mut app = fixture();
    assert_eq!(app.key(Key::Char('2')), Effect::Refresh);
    assert_eq!(sends(&keys(&mut app, "t")), 0);
    for key in [Key::Tab, Key::Tab, Key::Tab] {
        assert_eq!(app.key(key), Effect::None);
    }
    assert_eq!(sends(&keys(&mut app, "5")), 0);
    assert_eq!(app.key(Key::Enter), Effect::None, "the form's Enter goes to the confirmation, it does not send");
    let screen = app.render(100, 30).join("\n");
    let shown = r#"POST /api/threads/4711/tuning {"nice":5}"#;
    assert!(screen.contains(shown), "the confirmation shows the request: {screen}");
    assert!(screen.contains("nice 0 -> 5"), "and the live value beside the new one: {screen}");

    // Nothing but `y` confirms: not Enter, not `Y`, not a key that confirms elsewhere. Each cancels and sends nothing.
    for key in every_key().into_iter().filter(|k| *k != Key::Char('y')) {
        let mut tried = app_at_confirmation();
        assert!(!matches!(tried.key(key), Effect::Send(_)), "{key:?} sent a change");
        assert!(tried.live(), "{key:?} did not leave the confirmation");
    }

    // `y` sends exactly the request that was shown, once; a second `y` while it waits sends nothing.
    let effects = vec![app.key(Key::Char('y')), app.key(Key::Char('y'))];
    assert_eq!(sends(&effects), 1);
    let Effect::Send(act) = &effects[0] else { panic!("y did not send") };
    assert_eq!(act.request_line(), shown);
    assert_eq!(act.method, Method::Post);

    // From the views, from a form and from an answer: any one key, then any second one that is not `y`, sends nothing.
    type Start = Box<dyn Fn() -> App>;
    let starts: Vec<(&str, Start)> = vec![
        (
            "threads",
            Box::new(|| {
                let mut a = fixture();
                a.key(Key::Char('2'));
                a
            }),
        ),
        (
            "a thread's form",
            Box::new(|| {
                let mut a = fixture();
                a.key(Key::Char('2'));
                a.key(Key::Char('t'));
                a
            }),
        ),
        (
            "an irq's form",
            Box::new(|| {
                let mut a = fixture();
                a.key(Key::Char('3'));
                a.key(Key::Char('t'));
                a
            }),
        ),
        (
            "units",
            Box::new(|| {
                let mut a = fixture();
                a.key(Key::Char('5'));
                a
            }),
        ),
        (
            "a unit's debug form",
            Box::new(|| {
                let mut a = fixture();
                a.key(Key::Char('5'));
                a.key(Key::Char('b'));
                a
            }),
        ),
        (
            "an answer",
            Box::new(|| {
                let mut a = app_at_confirmation();
                a.key(Key::Char('y'));
                a.answered(vec!["done".into()]);
                a
            }),
        ),
    ];
    for (name, start) in &starts {
        for first in every_key() {
            for second in every_key().into_iter().filter(|k| *k != Key::Char('y')) {
                let mut a = start();
                let effects = [a.key(first), a.key(second)];
                assert_eq!(sends(&effects), 0, "{name}: {first:?} then {second:?} sent a change");
            }
        }
    }
}

fn app_at_confirmation() -> App {
    let mut app = fixture();
    for key in [Key::Char('2'), Key::Char('t'), Key::Tab, Key::Tab, Key::Tab, Key::Char('5'), Key::Enter] {
        app.key(key);
    }
    app
}
