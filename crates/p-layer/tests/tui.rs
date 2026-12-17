//! `player tui`: a change leaves the screen's state only through the confirmation (T1).

use p_layer::tui::term::{apply_keys, parse_keys};
use p_layer::tui::{App, Effect, Key, Method, Stage, Tab};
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

    // A change a Change can undo: nothing but Enter sends. Esc leaves; any other key does nothing and stays.
    for key in every_key().into_iter().filter(|k| *k != Key::Enter) {
        let mut tried = app_at_confirmation();
        assert!(!matches!(tried.key(key), Effect::Send(_)), "{key:?} sent a change");
        let screen = tried.render(100, 30).join("\n");
        assert_eq!(screen.contains(shown), key != Key::Esc, "{key:?}: Esc leaves, every other key stays: {screen}");
    }

    // Enter sends exactly the request that was shown, once; a second Enter while it waits sends nothing.
    let effects = vec![app.key(Key::Enter), app.key(Key::Enter)];
    assert_eq!(sends(&effects), 1);
    let Effect::Send(act) = &effects[0] else { panic!("y did not send") };
    assert_eq!(act.request_line(), shown);
    assert_eq!(act.method, Method::Post);

    // What a Change cannot undo (a unit's start): Enter alone does not send it; the second key, `y`, does, once;
    // nothing else after Enter sends, Enter and Esc included.
    for key in every_key().into_iter().filter(|k| *k != Key::Char('y')) {
        let mut unit = app_at_unit_start();
        assert_eq!(unit.key(Key::Enter), Effect::None, "Enter alone sent an act a Change cannot undo");
        assert!(!matches!(unit.key(key), Effect::Send(_)), "{key:?} sent after Enter");
    }
    let mut unit = app_at_unit_start();
    let effects = vec![unit.key(Key::Enter), unit.key(Key::Char('y')), unit.key(Key::Char('y'))];
    assert_eq!(sends(&effects), 1);
    let Effect::Send(act) = &effects[1] else { panic!("y after Enter did not send") };
    assert_eq!(act.request_line(), "POST /api/units/ws/a.service/start");

    // From the views, from a form and from an answer: two keys send nothing, for a change takes a form or an act's key,
    // then Enter (and, for what a Change cannot undo, the second key).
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
                a.key(Key::Enter);
                a.answered(vec!["done".into()]);
                a
            }),
        ),
    ];
    for (name, start) in &starts {
        for first in every_key() {
            for second in every_key() {
                let mut a = start();
                let effects = [a.key(first), a.key(second)];
                // Two keys send only for what a Change can undo or that T1 does not name: the undo of the person's last
                // change (`u`), and on the units a plain enable or disable (`e`, `d`), each with Enter.
                let plain = match *name {
                    "threads" => first == Key::Char('u'),
                    "units" => matches!(first, Key::Char('u' | 'e' | 'd')),
                    _ => false,
                };
                let direct = plain && second == Key::Enter;
                assert_eq!(sends(&effects), usize::from(direct), "{name}: {first:?} then {second:?}");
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

/// The Units tab with `s` pressed: the confirmation of a start, which a Change cannot undo.
fn app_at_unit_start() -> App {
    let mut app = fixture();
    app.key(Key::Char('5'));
    app.key(Key::Char('s'));
    app
}

#[test]
fn a_confirming_key_is_read_only_after_its_confirmation_was_drawn() {
    // What one read of the terminal brings: typed during a slow fetch, or pasted. The key that opens the confirmation
    // is applied, the keys behind it are not, so the `Enter` that applies meets no screen the person has not seen.
    let mut app = fixture();
    assert_eq!(app.key(Key::Char('5')), Effect::Refresh);
    let (effect, dropped) = apply_keys(&mut app, parse_keys(b"e\ry"));
    assert_eq!(
        (effect, dropped),
        (Effect::None, true),
        "the keys after the one that opens the confirmation are dropped"
    );
    assert_eq!(app.stage(), Stage::Confirm(false), "stopped at the confirmation, which nothing has confirmed");

    // What cannot be undone: `Enter` then `y` in one read stops after the `Enter`, at the screen that names `y`.
    let mut app = fixture();
    assert_eq!(app.key(Key::Char('5')), Effect::Refresh);
    assert_eq!(apply_keys(&mut app, parse_keys(b"s")).0, Effect::None);
    assert_eq!(app.stage(), Stage::Confirm(false));
    let (effect, dropped) = apply_keys(&mut app, parse_keys(b"\ry"));
    assert_eq!((effect, dropped), (Effect::None, true), "the `y` of the same read is not applied");
    assert_eq!(app.stage(), Stage::Confirm(true));

    // Read after it was drawn, as separate reads, the keys send.
    let (effect, _) = apply_keys(&mut app, parse_keys(b"y"));
    assert!(matches!(effect, Effect::Send(_)));

    // Moving about a list is no change of screen: every key of the read is applied.
    let mut app = fixture();
    assert_eq!(app.key(Key::Char('2')), Effect::Refresh);
    assert_eq!(apply_keys(&mut app, parse_keys(b"jkjk")), (Effect::None, false));
}
