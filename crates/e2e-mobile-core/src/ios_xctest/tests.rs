//! The client and the session against a runner that a test scripts.

use super::client::{Client, Effect, Link, Route};
use super::protocol::{prove, reply_frame};
use super::session::{Host, Session};
use super::*;
use crate::call::CancelToken;
use crate::driver::MobileSession;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOKEN: &str = "0123456789abcdef";

enum Answer {
    Json(Value),
    Bytes(Vec<u8>),
    Refuse(&'static str, bool),
    /// Fails in the runner's words, with nothing done.
    Fail(&'static str),
    /// Closes the connection with no answer.
    Hang,
    /// Leaves the request without an answer, and the connection open.
    Silence,
}

struct Runner {
    port: u16,
    seen: Receiver<Value>,
}

impl Runner {
    /// Serves one client after another. `answer` gets each request and how many came before it.
    fn start(mut answer: impl FnMut(&Value, usize) -> Answer + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, seen) = channel();
        std::thread::spawn(move || {
            let mut count = 0;
            for stream in listener.incoming().flatten() {
                serve(stream, &sender, &mut count, &mut answer);
            }
        });
        Self { port, seen }
    }

    fn link(&self) -> Link {
        Link { route: Route::Tcp { host: "127.0.0.1".into(), port: self.port }, token: TOKEN.into() }
    }

    fn client(&self) -> Client {
        Client::new(self.link(), None)
    }

    fn session(&self) -> Session {
        Session::new(self.link(), 3.0, Arc::new(Mac::default()), |_: &Call| Err(DriverFailure::engine("it stays gone").retryable()))
    }

    /// The requests so far, without their token.
    fn requests(&self) -> Vec<Value> {
        self.seen.try_iter().collect()
    }

    fn ops(&self) -> Vec<String> {
        self.requests().iter().map(|request| request["op"].as_str().unwrap_or_default().to_owned()).collect()
    }
}

fn serve(mut stream: TcpStream, seen: &Sender<Value>, count: &mut usize, answer: &mut impl FnMut(&Value, usize) -> Answer) {
    let mut first = [0; 4];
    while stream.read_exact(&mut first).is_ok() {
        let mut body = vec![0; u32::from_be_bytes(first) as usize];
        stream.read_exact(&mut body).unwrap();
        let mut request: Value = serde_json::from_slice(&body).unwrap();
        let token = request.as_object_mut().unwrap().remove("token");
        if request["op"] == "hello" {
            assert_eq!(token, None);
            let proof = json!({ "proof": prove(TOKEN, request["nonce"].as_str().unwrap()) });
            stream.write_all(&reply_frame(true, &proof.to_string(), b"")).unwrap();
            continue;
        }
        assert_eq!(token, Some(TOKEN.into()));
        let _ = seen.send(request.clone());
        let frame = match answer(&request, *count) {
            Answer::Json(value) => reply_frame(true, &value.to_string(), b""),
            Answer::Bytes(bytes) => reply_frame(true, "null", &bytes),
            Answer::Refuse(code, delivered) => reply_frame(false, &json!({ "code": code, "message": "no", "delivered": delivered }).to_string(), b""),
            Answer::Fail(message) => reply_frame(false, &json!({ "code": "ENGINE_FAILURE", "message": message, "delivered": false }).to_string(), b""),
            Answer::Hang => {
                *count += 1;
                return;
            }
            Answer::Silence => {
                *count += 1;
                continue;
            }
        };
        *count += 1;
        stream.write_all(&frame).unwrap();
    }
}

fn call(timeout: u64) -> Call {
    Call::new("tap", Duration::from_millis(timeout), CancelToken::default())
}

fn tap() -> Value {
    json!({ "op": "tap", "x": 1, "y": 2 })
}

#[test]
fn a_read_whose_answer_was_lost_is_asked_again() {
    let runner = Runner::start(|_, count| if count == 0 { Answer::Hang } else { Answer::Json(json!(true)) });
    assert!(runner.client().send(Effect::Read, json!({ "op": "ping" }), &call(5000)).unwrap().read::<bool>().unwrap());
    assert_eq!(runner.ops(), ["ping", "ping"]);
}

#[test]
fn input_whose_answer_was_lost_is_delivered_and_never_sent_twice() {
    let runner = Runner::start(|_, _| Answer::Hang);
    let failure = runner.client().send(Effect::Act, tap(), &call(5000)).err().unwrap();
    assert_eq!((failure.code, failure.delivered, failure.retryable), (DriverErrorCode::EngineFailure, true, false));
    assert_eq!(runner.ops(), ["tap"]);
}

#[test]
fn input_still_out_when_the_time_ends_is_delivered_and_a_read_is_not() {
    let runner = Runner::start(|_, _| Answer::Silence);
    let failure = |effect| runner.client().send(effect, tap(), &call(120)).err().unwrap();
    let (act, read) = (failure(Effect::Act), failure(Effect::Read));
    assert_eq!((act.code, act.delivered), (DriverErrorCode::Timeout, true));
    assert_eq!((read.code, read.delivered), (DriverErrorCode::Timeout, false));
}

#[test]
fn a_cancel_ends_a_request_that_is_still_out() {
    let runner = Runner::start(|_, _| Answer::Silence);
    let token = CancelToken::default();
    let cancelled = Call::new("tap", Duration::from_secs(60), token.clone());
    let mut client = runner.client();
    let started = Instant::now();
    let sending = std::thread::spawn(move || client.send(Effect::Act, tap(), &cancelled).err().unwrap());
    runner.seen.recv().unwrap();
    token.cancel();
    let failure = sending.join().unwrap();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::Cancelled, true));
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[test]
fn a_busy_runner_is_waited_for_and_then_gets_the_input_once() {
    let runner = Runner::start(|_, count| if count < 3 { Answer::Refuse("BUSY", false) } else { Answer::Json(Value::Null) });
    runner.client().send(Effect::Act, tap(), &call(5000)).unwrap();
    assert_eq!(runner.ops().len(), 4);

    // The first request finds it busy, and from then on nothing answers, so the time ends before the input is sent again.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let link = Link { route: Route::Tcp { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port() }, token: TOKEN.into() };
    let (sender, seen) = channel();
    let taken = std::thread::spawn(move || {
        serve(listener.accept().unwrap().0, &sender, &mut 0, &mut |_, _| Answer::Refuse("BUSY", false));
        listener
    });
    let failure = Client::new(link, None).send(Effect::Act, tap(), &call(1500)).err().unwrap();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::Timeout, false));
    assert!(failure.message.contains("another client"));
    assert_eq!(seen.iter().count(), 1);
    drop(taken.join().unwrap());
}

#[test]
fn a_runner_that_is_gone_is_started_again_before_the_input() {
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let runner = Runner::start(|_, _| Answer::Json(Value::Null));
    let link = Link { route: Route::Tcp { host: "127.0.0.1".into(), port: gone }, token: TOKEN.into() };
    let failure = Client::new(link.clone(), None).send(Effect::Act, tap(), &call(5000)).err().unwrap();
    assert_eq!((failure.delivered, failure.retryable), (false, true));
    let started = runner.link();
    Client::new(link, Some(Box::new(move |_, _| Ok(started.clone())))).send(Effect::Act, tap(), &call(5000)).unwrap();
    assert_eq!(runner.ops(), ["tap"]);
}

#[test]
fn input_is_not_out_when_the_app_does_not_come_back_with_its_runner() {
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let link = Link { route: Route::Tcp { host: "127.0.0.1".into(), port: gone }, token: TOKEN.into() };
    let restart = |_: Option<&str>, _: &Call| Err(DriverFailure::engine("the app did not start").delivered());
    let failure = Client::new(link, Some(Box::new(restart))).send(Effect::Act, tap(), &call(5000)).err().unwrap();
    assert_eq!((failure.message.as_str(), failure.delivered), ("the app did not start", false));
}

#[test]
fn a_screenshot_comes_whole_with_the_scale_the_session_opened_with() {
    let png = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &1206u32.to_be_bytes(), &2622u32.to_be_bytes(), &[7; 300_000]].concat();
    let sent = png.clone();
    let runner = Runner::start(move |_, _| Answer::Bytes(sent.clone()));
    // As a phone, whose status bar stays as it is.
    let params = ScreenshotParams { normalize_status_bar: true };
    let taken = runner.session().screenshot(&params, &call(5000)).unwrap();
    assert_eq!((taken.width, taken.height, taken.scale), (1206, 2622, 3.0));
    assert!(taken.data == png);
    assert_eq!(runner.ops(), ["screenshot"]);
}

/// A screen of one window with these rows in it.
fn screen(app: &str, rows: Vec<Value>) -> Value {
    let mut nodes = vec![json!([0, 2, 0, 0, 0, 400, 800, "", "Shop"]), json!([1, 4, 0, 0, 0, 400, 800])];
    nodes.extend(rows);
    json!({ "app": app, "orientation": 1, "scale": 3.0, "screen": [400, 800], "truncated": false, "nodes": nodes })
}

fn field(value: &str, focused: bool) -> Value {
    json!([2, 49, if focused { 4 } else { 0 }, 20, 100, 360, 40, "email", "", value, "you@example.com"])
}

fn fill(text: &str) -> FillParams {
    FillParams { point: Point { x: 200.0, y: 120.0 }, target: None, text: text.into(), sensitive: false, key_delay_ms: None }
}

/// A field that a tap focuses and that takes keys at its end, or after `caret` characters.
fn typing(value: &str, focused: bool, caret: Option<usize>) -> Runner {
    let row = |text: &str, focused| field(if text.is_empty() { "you@example.com" } else { text }, focused);
    typing_into(row, value, focused, caret).0
}

/// The same for a password field, with what is really in it.
fn typing_a_secret(value: &str, caret: Option<usize>) -> (Runner, Arc<Mutex<String>>) {
    let row = |text: &str, focused| {
        let shown = if text.is_empty() { "Password".to_owned() } else { "\u{2022}".repeat(text.len()) };
        json!([2, 50, if focused { 4 } else { 0 }, 20, 100, 360, 40, "password", "", shown, "Password"])
    };
    typing_into(row, value, false, caret)
}

fn typing_into(row: impl Fn(&str, bool) -> Value + Send + 'static, value: &str, focused: bool, caret: Option<usize>) -> (Runner, Arc<Mutex<String>>) {
    typing_on(move |text, focused| screen("com.example.shop", vec![row(text, focused)]), value, focused, caret)
}

/// The same on a screen that holds more than the field.
fn typing_on(shown: impl Fn(&str, bool) -> Value + Send + 'static, value: &str, mut focused: bool, mut caret: Option<usize>) -> (Runner, Arc<Mutex<String>>) {
    let content = Arc::new(Mutex::new(value.to_owned()));
    let shared = Arc::clone(&content);
    let mut selected = false;
    let runner = Runner::start(move |request, _| {
        let mut text = shared.lock().unwrap();
        match request["op"].as_str().unwrap() {
            "snapshot" => return Answer::Json(shown(&text, focused)),
            "tap" => focused = true,
            "multi_tap" => selected = true,
            "type_text" => {
                for key in request["text"].as_str().unwrap().chars() {
                    if std::mem::take(&mut selected) {
                        text.clear();
                        caret = None;
                        if key == '\u{8}' {
                            continue;
                        }
                    }
                    let at = caret.unwrap_or(text.len());
                    if key == '\u{8}' {
                        if at > 0 {
                            text.remove(at - 1);
                            caret = caret.map(|at| at - 1);
                        }
                    } else {
                        text.insert(at, key);
                        caret = caret.map(|at| at + 1);
                    }
                }
            }
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    (runner, content)
}

fn value_after(runner: &Runner, session: &mut Session) -> (Option<String>, Vec<String>) {
    let ops = runner.ops().into_iter().filter(|op| op != "snapshot").collect();
    let snapshot = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    let field = snapshot.nodes.into_iter().find(|node| node.role == "TextField").unwrap();
    (field.value.filter(|_| !field.hint_showing), ops)
}

#[test]
fn a_fill_replaces_what_the_field_holds() {
    let runner = typing("old", false, None);
    let mut session = runner.session();
    session.fill(&fill("new"), &call(5000)).unwrap();
    assert_eq!(value_after(&runner, &mut session), (Some("new".into()), vec!["tap".into(), "type_text".into()]));
    // It has the focus now, and a tap would only move the caret.
    session.fill(&fill(""), &call(5000)).unwrap();
    assert_eq!(value_after(&runner, &mut session), (None, vec!["type_text".into()]));
}

#[test]
fn text_that_is_the_same_as_the_placeholder_is_replaced_too() {
    const HINT: &str = "you@example.com";
    let row = |text: &str, focused| field(if text.is_empty() { HINT } else { text }, focused);
    for caret in [None, Some(3)] {
        for text in ["ada", HINT, ""] {
            let (runner, content) = typing_into(row, HINT, false, caret.filter(|_| !text.is_empty()));
            runner.session().fill(&fill(text), &call(20_000)).unwrap();
            assert_eq!(*content.lock().unwrap(), text, "the caret at {caret:?}");
        }
    }
    // An empty field looks the same, and an app may leave it on a backspace.
    let (runner, content) = typing_into(row, "", false, None);
    runner.session().fill(&fill("ada"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "ada");
    let keys: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "type_text").map(|request| request["text"].clone()).collect();
    assert_eq!(keys, [json!("ada")]);

    let dots = |text: &str, focused| {
        let shown = "\u{2022}".repeat(if text.is_empty() { 3 } else { text.len() });
        json!([2, 50, if focused { 4 } else { 0 }, 20, 100, 360, 40, "password", "", shown, "\u{2022}\u{2022}\u{2022}"])
    };
    let (runner, content) = typing_into(dots, "abc", false, None);
    runner.session().fill(&FillParams { sensitive: true, ..fill("secret") }, &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "secret");
}

#[test]
fn a_fill_with_the_caret_inside_the_old_text_leaves_none_of_it() {
    let runner = typing("old text", false, Some(3));
    let mut session = runner.session();
    session.fill(&fill("new"), &call(5000)).unwrap();
    assert_eq!(value_after(&runner, &mut session), (Some("new".into()), ["tap", "type_text", "multi_tap", "type_text", "type_text"].map(Into::into).into()));
}

#[test]
fn text_that_lost_a_key_is_typed_again_slowly() {
    for secret in [false, true] {
        let content = Arc::new(Mutex::new(String::new()));
        let (shared, mut typed) = (Arc::clone(&content), 0);
        let runner = Runner::start(move |request, _| {
            let mut text = shared.lock().unwrap();
            match request["op"].as_str().unwrap() {
                "snapshot" if secret => {
                    let row = json!([2, 50, 4, 20, 100, 360, 40, "password", "", "\u{2022}".repeat(text.len()), "Password"]);
                    return Answer::Json(screen("com.example.shop", vec![row]));
                }
                "snapshot" => return Answer::Json(screen("com.example.shop", vec![field(if text.is_empty() { "you@example.com" } else { &text }, true)])),
                "type_text" => {
                    let keys = request["text"].as_str().unwrap();
                    if keys.starts_with('\u{8}') {
                        text.clear();
                    } else {
                        typed += 1;
                        text.push_str(&if typed == 1 { keys.replacen('e', "", 1) } else { keys.to_owned() });
                    }
                }
                _ => {}
            }
            Answer::Json(Value::Null)
        });
        runner.session().fill(&fill("tester"), &call(5000)).unwrap();
        assert_eq!(*content.lock().unwrap(), "tester");
        let rates: Vec<_> =
            runner.requests().into_iter().filter(|request| request["text"] == "tester").map(|request| request["rate"].as_u64().unwrap()).collect();
        assert!(rates.len() == 2 && rates[1] < rates[0], "{rates:?}");
    }
}

/// What a form holds, and which of its fields has the focus.
struct Form {
    kind: u32,
    values: Vec<String>,
    focused: usize,
}

/// A form of unnamed fields, one below the other, that hands each request's keys to `takes`. A backspace erases a character.
fn form(kind: u32, values: &[&str], mut takes: impl FnMut(&mut Form, &str) + Send + 'static) -> (Runner, Arc<Mutex<Form>>) {
    let form = Arc::new(Mutex::new(Form { kind, values: values.iter().map(|value| (*value).to_owned()).collect(), focused: 0 }));
    let shared = Arc::clone(&form);
    let runner = Runner::start(move |request, _| {
        let mut form = shared.lock().unwrap();
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                let row =
                    |(at, value): (usize, &String)| json!([2, form.kind, if form.focused == at { 4 } else { 0 }, 20, 100 + 100 * at, 360, 40, "", "", value]);
                return Answer::Json(screen("com.example.shop", form.values.iter().enumerate().map(row).collect()));
            }
            "type_text" => {
                let keys = request["text"].as_str().unwrap();
                let text = keys.trim_start_matches('\u{8}');
                let at = form.focused;
                for _ in 0..keys.len() - text.len() {
                    form.values[at].pop();
                }
                if !text.is_empty() {
                    takes(&mut form, text);
                }
            }
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    (runner, form)
}

/// The texts that went out, each without the backspaces before it.
fn typed_into(runner: &Runner) -> Vec<String> {
    let texts = runner.requests().into_iter().filter(|request| request["op"] == "type_text");
    texts.map(|request| request["text"].as_str().unwrap().trim_start_matches('\u{8}').to_owned()).filter(|text| !text.is_empty()).collect()
}

#[test]
fn a_field_that_the_app_moves_on_to_is_neither_erased_nor_typed_into() {
    // A code that goes on after its last digit, and a line break that goes on to the next field.
    for (kind, text, next) in [(49, "1234", "1"), (49, "anna\n", "ann"), (50, "1234", "1")] {
        let (runner, form) = form(kind, &["", next], |form, keys| {
            form.values[0].push_str(keys.trim_end());
            form.focused = 1;
        });
        runner.session().fill(&fill(text), &call(20_000)).unwrap();
        assert_eq!(form.lock().unwrap().values, [text.trim_end(), next]);
        assert_eq!(typed_into(&runner), [text]);
    }
}

#[test]
fn a_long_text_stops_at_the_part_after_which_the_app_moved_on() {
    for kind in [49, 50] {
        let (runner, form) = form(kind, &["", ""], |form, keys| {
            form.values[form.focused].push_str(keys);
            form.focused = 1;
        });
        let slow = FillParams { key_delay_ms: Some(80), ..fill("1234567890123") };
        let failure = runner.session().fill(&slow, &call(20_000)).unwrap_err();
        assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
        assert_eq!(form.lock().unwrap().values, ["123456789012", ""]);
    }
}

#[test]
fn a_field_that_only_the_last_erase_empties_is_filled() {
    for (paragraphs, filled) in [(12, true), (13, false)] {
        let (mut held, mut selected) = (vec!["x".repeat(20); paragraphs], false);
        let runner = Runner::start(move |request, _| {
            match request["op"].as_str().unwrap() {
                "snapshot" => return Answer::Json(screen("com.example.shop", vec![json!([2, 52, 4, 20, 100, 360, 40, "note", "", held.join("\n")])])),
                "multi_tap" => selected = true,
                "type_text" if std::mem::take(&mut selected) => drop(held.pop()),
                "type_text" => held.push(request["text"].as_str().unwrap().to_owned()),
                _ => {}
            }
            Answer::Json(Value::Null)
        });
        let outcome = runner.session().fill(&fill("new"), &call(20_000));
        assert_eq!(outcome.map_err(|failure| failure.code), if filled { Ok(()) } else { Err(DriverErrorCode::ElementNotActionable) });
        assert_eq!(typed_into(&runner), if filled { vec!["new"] } else { vec![] });
    }
}

#[test]
fn a_full_field_keeps_what_it_has_and_one_that_lost_its_last_keys_gets_them() {
    for kind in [49, 50] {
        let (runner, form) = form(kind, &[""], |form, keys| {
            form.values[0].push_str(keys);
            form.values[0].truncate(4);
        });
        runner.session().fill(&fill("123456"), &call(20_000)).unwrap();
        assert_eq!(form.lock().unwrap().values, ["1234"]);
        assert_eq!(typed_into(&runner), ["123456", "5"], "the text is not typed twice");
    }
    let mut first = true;
    let (runner, form) = form(49, &[""], move |form, keys| form.values[0].push_str(if std::mem::take(&mut first) { "1234" } else { keys }));
    runner.session().fill(&fill("123456"), &call(20_000)).unwrap();
    assert_eq!(form.lock().unwrap().values, ["123456"]);
    assert_eq!(typed_into(&runner), ["123456", "5", "6"]);
}

#[test]
fn text_that_loses_a_key_twice_is_a_failure_and_not_typed_a_third_time() {
    for kind in [49, 50] {
        let (runner, _) = form(kind, &[""], |form, keys| form.values[0].push_str(&keys.replacen('2', "", 1)));
        let failure = runner.session().fill(&fill("1234"), &call(20_000)).unwrap_err();
        assert!(failure.delivered && !failure.message.contains("124"), "{}", failure.message);
        assert_eq!(typed_into(&runner).iter().filter(|text| *text == "1234").count(), 2);
    }
}

#[test]
fn a_field_that_drops_every_key_is_a_failure() {
    let (runner, _) = form(49, &[""], |form, keys| form.values[0].extend(keys.chars().filter(char::is_ascii_digit)));
    let failure = runner.session().fill(&fill("abc"), &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert_eq!(typed_into(&runner), ["abc"]);
}

#[test]
fn a_fill_of_something_that_takes_no_focus_fails_and_types_nothing() {
    let runner = Runner::start(|request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(screen("com.example.shop", vec![json!([2, 9, 0, 20, 100, 360, 40, "", "Buy"])])),
        _ => Answer::Json(Value::Null),
    });
    let failure = runner.session().fill(&fill("new"), &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(!runner.ops().contains(&"type_text".into()));
}

#[test]
fn text_is_typed_only_into_something_that_has_the_focus() {
    let runner = typing("", false, None);
    let mut session = runner.session();
    let hello = TypeParams { text: "hello".into(), sensitive: true, key_delay_ms: None };
    assert_eq!(session.type_text(&hello, &call(5000)).unwrap_err().code, DriverErrorCode::ElementNotActionable);
    session.tap(&TapParams { point: Point { x: 200.0, y: 120.0 }, target: None }, &call(5000)).unwrap();
    runner.requests();
    session.type_text(&hello, &call(5000)).unwrap();
    let typed = runner.requests().pop().unwrap();
    assert_eq!((&typed["op"], &typed["text"], &typed["sensitive"]), (&json!("type_text"), &json!("hello"), &json!(true)));
}

/// The home screen's own icons are in SpringBoard's tree behind its alert.
fn prompt() -> Vec<Value> {
    vec![
        json!([2, 44, 0, 20, 500, 60, 60, "", "Maps"]),
        json!([2, 7, 0, 60, 300, 280, 180, "", "Allow \u{201c}Shop\u{201d} to use the microphone?"]),
        json!([3, 9, 0, 70, 430, 120, 40, "", "Don\u{2019}t Allow"]),
        json!([3, 9, 0, 210, 430, 120, 40, "", "Allow"]),
    ]
}

#[test]
fn a_system_alert_is_shown_over_the_app_and_answered_by_its_labels() {
    let mut up = true;
    let runner = Runner::start(move |request, _| {
        let app = vec![json!([2, 9, 0, 20, 100, 360, 40, "", "Record"])];
        match request["op"].as_str().unwrap() {
            // The runner reads the app that is not in front before the one that is.
            "snapshot" if up && request["app"].is_null() => {
                let mut home = screen("com.apple.springboard", prompt());
                home["opened"] = screen("com.example.shop", app);
                Answer::Json(home)
            }
            "snapshot" if up => Answer::Refuse("ENGINE_FAILURE", false),
            "snapshot" => Answer::Json(screen("com.example.shop", app)),
            "foreground_app" if up && request["app"].is_null() => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 1 })),
            "foreground_app" => Answer::Json(json!({ "bundleId": "com.example.shop", "pid": 42 })),
            "tap" => {
                // The left button refuses.
                assert!(request["x"].as_f64().unwrap() < 200.0);
                up = false;
                Answer::Json(Value::Null)
            }
            _ => Answer::Json(Value::Null),
        }
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some("com.example.shop".into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    assert_eq!(session.open_app(&open, &call(10_000)).unwrap().pid, Some(42));
    let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert_eq!(shown.app_bundle_id.as_deref(), Some("com.example.shop"));
    let hittable: Vec<_> = shown.nodes.iter().filter(|node| node.hittable).map(|node| (node.role.as_str(), node.bundle_id.as_deref())).collect();
    assert_eq!(hittable, [("Alert", Some("com.apple.springboard")), ("Button", Some("com.apple.springboard")), ("Button", Some("com.apple.springboard"))]);
    assert!(!shown.nodes.iter().any(|node| node.label.as_deref() == Some("Maps")));
    assert_eq!(session.foreground_app(&call(5000)).unwrap().unwrap().bundle_id, "com.example.shop");
    session.alert(AlertAction::Dismiss, &call(5000)).unwrap();
    assert_eq!(session.alert(AlertAction::Accept, &call(5000)).unwrap_err().code, DriverErrorCode::ElementNotFound);
}

#[test]
fn a_tap_goes_where_the_element_is_once_it_holds_still() {
    let runner = Runner::start(|request, count| match request["op"].as_str() {
        // It slides up for the first reads.
        Some("snapshot") => Answer::Json(screen("com.example.shop", vec![json!([2, 9, 0, 0, 700 - 100 * count.min(4), 400, 40, "buy", "Buy"])])),
        _ => Answer::Json(Value::Null),
    });
    let target = NodeTarget {
        role: "Button".into(),
        identifier: Some("buy".into()),
        label: Some("Buy".into()),
        rect: Rect { x: 0.0, y: 700.0, width: 400.0, height: 40.0 },
        parent: None,
        secure: false,
        bundle_id: None,
        content: None,
        by_identifier: false,
    };
    runner.session().tap(&TapParams { point: Point { x: 200.0, y: 720.0 }, target: Some(target) }, &call(5000)).unwrap();
    assert_eq!(runner.requests().pop().unwrap(), json!({ "op": "tap", "x": 200.0, "y": 320.0 }));
}

#[test]
fn a_program_that_took_the_runners_port_never_sees_the_token() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, heard) = channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut length = [0; 4];
            stream.read_exact(&mut length).unwrap();
            let mut all = vec![0; u32::from_be_bytes(length) as usize];
            stream.read_exact(&mut all).unwrap();
            stream.write_all(&reply_frame(true, r#"{"proof":"00"}"#, b"")).unwrap();
            let _ = stream.read_to_end(&mut all);
            sender.send(String::from_utf8(all).unwrap()).unwrap();
        }
    });
    let link = Link { route: Route::Tcp { host: "127.0.0.1".into(), port }, token: TOKEN.into() };
    let failure = Client::new(link.clone(), None).send(Effect::Act, tap(), &call(5000)).err().unwrap();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::InvalidConfig, false));
    let said = heard.recv().unwrap();
    assert!(said.contains("hello") && !said.contains(TOKEN) && !said.contains("tap"), "{said}");
    // This machine's own runner is started again, and gets the input.
    let runner = Runner::start(|_, _| Answer::Json(Value::Null));
    let started = runner.link();
    Client::new(link, Some(Box::new(move |_, _| Ok(started.clone())))).send(Effect::Act, tap(), &call(5000)).unwrap();
    assert_eq!(runner.ops(), ["tap"]);
}

#[test]
fn a_read_that_the_runner_calls_delivered_changed_nothing_and_can_be_tried_again() {
    let runner = Runner::start(|_, _| Answer::Refuse("ENGINE_FAILURE", true));
    let mut client = runner.client();
    let mut refused = |effect| client.send(effect, tap(), &call(5000)).err().unwrap();
    let (read, act) = (refused(Effect::Read), refused(Effect::Act));
    assert_eq!((read.delivered, read.retryable), (false, true));
    assert_eq!((act.delivered, act.retryable), (true, false));
}

#[test]
fn input_cancelled_while_its_runner_starts_is_never_sent() {
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let runner = Runner::start(|_, _| Answer::Json(Value::Null));
    let link = Link { route: Route::Tcp { host: "127.0.0.1".into(), port: gone }, token: TOKEN.into() };
    let token = CancelToken::default();
    let cancelled = Call::new("tap", Duration::from_secs(60), token.clone());
    let started = runner.link();
    let restart = move |_: Option<&str>, _: &Call| {
        token.cancel();
        Ok(started.clone())
    };
    let failure = Client::new(link, Some(Box::new(restart))).send(Effect::Act, tap(), &cancelled).err().unwrap();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::Cancelled, false));
    assert_eq!(runner.ops(), [""; 0]);
}

/// SpringBoard stays in front for a moment after an alert of its own went, with nothing of the app in its tree.
#[test]
fn a_tap_that_answers_a_system_alert_returns_once_the_app_is_in_front_again() {
    const SHOP: &str = "com.example.shop";
    // The alert is up, SpringBoard is in front without it for three reads, the app is in front.
    let (mut answered, mut reads) = (false, 0);
    let runner = Runner::start(move |request, _| {
        let app = vec![json!([2, 9, 0, 20, 100, 360, 40, "", "Record"])];
        let leaves = answered && reads < 3;
        match request["op"].as_str().unwrap() {
            "snapshot" if request["app"] == SHOP => Answer::Json(screen(SHOP, app)),
            "snapshot" if request["app"].is_null() && (!answered || leaves) => {
                reads += usize::from(leaves);
                let mut home = screen("com.apple.springboard", if leaves { vec![] } else { prompt() });
                home["opened"] = screen(SHOP, app);
                Answer::Json(home)
            }
            "snapshot" if request["app"].is_null() => Answer::Json(screen(SHOP, app)),
            "snapshot" => Answer::Json(screen("com.apple.springboard", vec![])),
            "foreground_app" => Answer::Json(json!({ "bundleId": SHOP, "pid": 42 })),
            "tap" => {
                answered = true;
                Answer::Json(Value::Null)
            }
            _ => Answer::Json(Value::Null),
        }
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some(SHOP.into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(10_000)).unwrap();
    let rect = Rect { x: 210.0, y: 430.0, width: 120.0, height: 40.0 };
    let allow = NodeTarget {
        role: "Button".into(),
        identifier: None,
        label: Some("Allow".into()),
        bundle_id: Some("com.apple.springboard".into()),
        ..target("", "", rect)
    };
    session.tap(&TapParams { point: rect.center(), target: Some(allow) }, &call(10_000)).unwrap();
    assert!(runner.requests().iter().all(|request| request["app"] != "com.apple.springboard"), "no banner is looked for after a tap on an alert");
    let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert_eq!(shown.app_bundle_id.as_deref(), Some(SHOP));
    assert!(shown.nodes.iter().all(|node| !node.behind), "the app is not behind the one that drew the alert");
}

fn target(role: &str, identifier: &str, rect: Rect) -> NodeTarget {
    NodeTarget {
        role: role.into(),
        identifier: Some(identifier.into()),
        label: None,
        rect,
        parent: None,
        secure: false,
        bundle_id: None,
        content: None,
        by_identifier: false,
    }
}

#[test]
fn a_tap_at_an_element_that_is_covered_or_disabled_goes_nowhere() {
    let covered = vec![
        json!([2, 9, 0, 0, 380, 400, 40, "submit", ""]),
        json!([2, 7, 0, 60, 300, 280, 180, "", "Are you sure?"]),
        json!([3, 9, 0, 70, 380, 260, 40, "", "OK"]),
    ];
    let disabled = vec![json!([2, 9, 1, 0, 380, 400, 40, "submit", ""])];
    for (rows, why) in [(covered, "something covers the element"), (disabled, "the element is disabled")] {
        let runner = Runner::start(move |_, _| Answer::Json(screen("com.example.shop", rows.clone())));
        let submit = target("Button", "submit", Rect { x: 0.0, y: 380.0, width: 400.0, height: 40.0 });
        let tap = TapParams { point: Point { x: 200.0, y: 400.0 }, target: Some(submit) };
        let failure = runner.session().tap(&tap, &call(200)).unwrap_err();
        assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
        assert!(failure.message.contains(why), "{}", failure.message);
        assert!(runner.ops().iter().all(|op| op == "snapshot"));
    }
}

/// A button that never stops is touched ahead of where it was read, and a read tells of its center alone that the keyboard
/// is not over it. Here it glides down at 100 points a second with its center a point above the keyboard at every read, so
/// where it is heading is under the keys however long a read takes.
#[test]
fn a_tap_at_an_element_that_never_stops_goes_nowhere_while_the_keyboard_is_over_where_it_is_heading() {
    let began = Instant::now();
    let runner = Runner::start(move |request, _| {
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        let top = 100.0 + 100.0 * began.elapsed().as_secs_f64();
        let rows = vec![json!([2, 9, 0, 0, top, 400, 44, "buy", ""]), json!([1, 19, 0, 0, top + 23.0, 400, 300, "", ""])];
        Answer::Json(screen("com.example.shop", rows))
    });
    let buy = target("Button", "buy", Rect { x: 0.0, y: 100.0, width: 400.0, height: 44.0 });
    let outcome = runner.session().tap(&TapParams { point: Point { x: 200.0, y: 122.0 }, target: Some(buy) }, &call(2200));
    let taps: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "tap").collect();
    assert_eq!(taps, Vec::<Value>::new(), "a tap there is one on the keyboard");
    let failure = outcome.unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert_eq!(failure.message, "tap: something covers the element");
}

/// The runner takes one point for all the taps of a double tap, some 260 ms apart, and a button that never stops has left
/// the point by the second one. So only one tap meets it on its way, and more of them wait for it to hold still.
#[test]
fn an_element_that_never_stops_takes_no_two_taps_in_a_row() {
    let began = Instant::now();
    let runner = Runner::start(move |request, _| {
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        // It glides down at 100 points a second.
        let top = 100.0 + 100.0 * began.elapsed().as_secs_f64();
        Answer::Json(screen("com.example.shop", vec![json!([2, 9, 0, 0, top, 400, 44, "buy", ""])]))
    });
    let buy = target("Button", "buy", Rect { x: 0.0, y: 100.0, width: 400.0, height: 44.0 });
    let outcome = runner.session().multi_tap(&MultiTapParams { point: Point { x: 200.0, y: 122.0 }, count: 2, target: Some(buy) }, &call(2200));
    let ops = runner.ops();
    assert!(ops.iter().all(|op| op == "snapshot"), "the second tap would go where the button was: {ops:?}");
    let failure = outcome.unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert!(failure.message.ends_with("the element never stopped moving"), "{}", failure.message);
}

/// A row of a list that this session flung goes on at a steady pace as it slows down, and a tap that met it on its way
/// would only stop the list. So nothing is met on its way until a fling has ended.
#[test]
fn a_row_that_goes_on_after_a_swipe_is_not_met_on_its_way() {
    let began = Instant::now();
    let runner = Runner::start(move |request, _| {
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        // It goes down at 100 points a second.
        let top = 100.0 + 100.0 * began.elapsed().as_secs_f64();
        Answer::Json(screen("com.example.shop", vec![json!([2, 9, 0, 0, top, 400, 44, "row", ""])]))
    });
    let mut session = runner.session();
    session.swipe(&SwipeParams { from: Point { x: 200.0, y: 300.0 }, to: Point { x: 200.0, y: 600.0 }, duration_ms: 50 }, &call(5000)).unwrap();
    let row = target("Button", "row", Rect { x: 0.0, y: 100.0, width: 400.0, height: 44.0 });
    let outcome = session.tap(&TapParams { point: Point { x: 200.0, y: 122.0 }, target: Some(row) }, &call(2200));
    let ops = runner.ops();
    assert!(!ops.contains(&"tap".into()), "a tap on it would only stop the list: {ops:?}");
    let failure = outcome.unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert!(failure.message.ends_with("the element never stopped moving"), "{}", failure.message);
}

/// Under a system alert one look takes several reads, so the time ends inside one of them.
#[test]
fn a_tap_whose_time_ends_inside_a_read_still_says_what_was_in_its_way() {
    let runner = Runner::start(|_, count| {
        let covered = vec![json!([2, 9, 0, 0, 380, 400, 40, "submit", ""]), json!([2, 7, 0, 60, 300, 280, 180, "", "Are you sure?"])];
        if count < 4 { Answer::Json(screen("com.example.shop", covered)) } else { Answer::Silence }
    });
    let submit = target("Button", "submit", Rect { x: 0.0, y: 380.0, width: 400.0, height: 40.0 });
    let failure = runner.session().tap(&TapParams { point: Point { x: 200.0, y: 400.0 }, target: Some(submit) }, &call(400)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert_eq!(failure.message, "tap: something covers the element");
}

/// Two fields with no names, the first with the focus. A tap gives it to whatever `moves` says, if anything.
fn two_fields(moves: Option<usize>) -> Runner {
    let mut focused = 0;
    Runner::start(move |request, _| {
        if request["op"] == "tap" {
            focused = moves.unwrap_or(focused);
        }
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        // Everything moves up for the keyboard.
        let top = |at: usize| if focused == 0 { 100 + 100 * at } else { 40 + 100 * at };
        let row = |at: usize, value: &str| json!([2, 49, if focused == at { 4 } else { 0 }, 20, top(at), 360, 40, "", "", value]);
        Answer::Json(screen("com.example.shop", vec![row(0, "old"), row(1, ""), row(2, "")]))
    })
}

#[test]
fn a_fill_never_types_into_the_field_that_kept_the_focus() {
    let second = || FillParams { point: Point { x: 200.0, y: 220.0 }, ..fill("new") };
    let ignored = two_fields(None);
    let failure = ignored.session().fill(&second(), &call(400)).unwrap_err();
    assert!(failure.delivered, "the tap went out");
    assert!(!ignored.ops().contains(&"type_text".into()));
    // The field itself, though it moved, and another one that the app hands the focus to.
    for focused in [1, 2] {
        let runner = two_fields(Some(focused));
        let _ = runner.session().fill(&second(), &call(2000));
        let typed: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "type_text").collect();
        assert_eq!(typed[0]["text"], "new", "nothing of the first field's text is erased");
    }
}

#[test]
fn a_secret_never_goes_to_a_field_that_took_the_focus_from_its_own() {
    let secret = || FillParams { point: Point { x: 200.0, y: 220.0 }, sensitive: true, ..fill("1234") };
    let runner = two_fields(Some(2));
    let failure = runner.session().fill(&secret(), &call(5000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(!runner.ops().contains(&"type_text".into()));
    // Its own field moves with the keyboard, and gets it.
    let runner = two_fields(Some(1));
    let _ = runner.session().fill(&secret(), &call(2000));
    assert!(runner.ops().contains(&"type_text".into()));
}

/// A field that glides down the screen at 100 points a second, above one that holds still. A tap gives the focus to the one
/// that `takes` names.
fn gliding_field(takes: &'static str) -> Runner {
    let began = Instant::now();
    let mut focused = "";
    Runner::start(move |request, _| {
        if request["op"] == "tap" {
            focused = takes;
        }
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        let row = |identifier: &str, y: f64| json!([2, 49, if focused == identifier { 4 } else { 0 }, 20, y, 360, 40, identifier, "", ""]);
        Answer::Json(screen("com.example.shop", vec![row("name", 100.0 + 100.0 * began.elapsed().as_secs_f64()), row("note", 600.0)]))
    })
}

/// A field that never stops is tapped where it is heading, and may have gone another way by then. The field that took the
/// tap is then a neighbour, which is not one the app handed the focus on to.
#[test]
fn a_text_for_a_field_that_never_stops_goes_to_no_field_that_took_its_tap() {
    let name = || FillParams { target: Some(target("TextField", "name", Rect { x: 20.0, y: 100.0, width: 360.0, height: 40.0 })), ..fill("Ada") };
    let runner = gliding_field("note");
    let failure = runner.session().fill(&name(), &call(5000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true), "{}", failure.message);
    assert!(!runner.ops().contains(&"type_text".into()));
    let runner = gliding_field("name");
    let _ = runner.session().fill(&name(), &call(5000));
    assert!(runner.ops().contains(&"type_text".into()), "the field itself got the focus");
}

#[test]
fn a_secret_is_typed_only_while_its_own_field_is_there_and_hides_it() {
    let password = |kind: u32, identifier: &str| vec![json!([2, kind, 4, 20, 100, 360, 40, identifier, ""])];
    let (shop, other) = ("com.example.shop", "com.example.other");
    for (app, after, is_typed) in [
        (shop, password(50, "password"), true),
        (shop, password(49, "password"), false),
        (shop, password(50, "confirm"), false),
        (other, password(50, "password"), false),
    ] {
        // The field changes after it was seen to hold still.
        let runner = Runner::start(move |request, count| match request["op"].as_str() {
            Some("snapshot") if count < 2 => Answer::Json(screen(shop, password(50, "password"))),
            Some("snapshot") => Answer::Json(screen(app, after.clone())),
            _ => Answer::Json(Value::Null),
        });
        let of = target("SecureTextField", "password", Rect { x: 20.0, y: 100.0, width: 360.0, height: 40.0 });
        let secret = FillParams { target: Some(NodeTarget { bundle_id: Some(shop.into()), ..of }), sensitive: true, ..fill("1234") };
        let outcome = runner.session().fill(&secret, &call(20_000));
        assert_eq!(runner.ops().contains(&"type_text".into()), is_typed);
        let failure = outcome.err().map(|failure| (failure.code, failure.delivered));
        assert_eq!(failure, (!is_typed).then_some((DriverErrorCode::ElementNotActionable, false)));
    }
}

#[test]
fn a_field_that_gets_the_focus_in_another_app_gets_neither_a_key_nor_a_second_tap() {
    let password = |state: u32| vec![json!([2, 50, state, 20, 100, 360, 40, "password", ""])];
    for sensitive in [false, true] {
        let mut is_tapped = false;
        let runner = Runner::start(move |request, _| {
            is_tapped |= request["op"] == "tap";
            let (app, state) = if is_tapped { ("com.example.other", 4) } else { ("com.example.shop", 0) };
            Answer::Json(if request["op"] == "snapshot" { screen(app, password(state)) } else { Value::Null })
        });
        let failure = runner.session().fill(&FillParams { sensitive, ..fill("1234") }, &call(20_000)).unwrap_err();
        assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
        let inputs: Vec<_> = runner.ops().into_iter().filter(|op| op != "snapshot").collect();
        assert_eq!(inputs, ["tap"]);
    }
}

/// The shop with a field that has the focus, and an alert of the system over it with one that any tap gives the focus.
fn a_shop_under_an_alert(kind: u32) -> (Runner, Session) {
    let (mut focused, mut held) = ("shop", 3);
    let runner = Runner::start(move |request, _| {
        let row = |name: &str, depth: u32, top: u32, held: usize| {
            json!([depth, kind, if focused == name { 4 } else { 0 }, 80, top, 240, 40, "password", "", "\u{2022}".repeat(held)])
        };
        let is_front = request["app"].is_null();
        match request["op"].as_str().unwrap() {
            "snapshot" if is_front => {
                let alert = vec![json!([2, 7, 0, 60, 300, 280, 180, "", "Sign in"]), row("alert", 3, 360, held)];
                return Answer::Json(screen("com.apple.springboard", alert));
            }
            "snapshot" => return Answer::Json(screen("com.example.shop", vec![row("shop", 2, 100, 0)])),
            "foreground_app" => {
                let front = if is_front { "com.apple.springboard" } else { "com.example.shop" };
                return Answer::Json(json!({ "bundleId": front, "pid": 42 }));
            }
            "tap" => focused = "alert",
            "type_text" => {
                for key in request["text"].as_str().unwrap().chars() {
                    held = if key == '\u{8}' { held.saturating_sub(1) } else { held + 1 };
                }
            }
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some("com.example.shop".into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(10_000)).unwrap();
    runner.requests();
    (runner, session)
}

#[test]
fn a_password_field_of_a_system_alert_is_emptied_and_filled() {
    let (runner, mut session) = a_shop_under_an_alert(50);
    let secret = FillParams { point: Point { x: 200.0, y: 380.0 }, sensitive: true, ..fill("1234") };
    session.fill(&secret, &call(20_000)).unwrap();
    let typed: Vec<_> = runner.requests().into_iter().filter(|request| request["op"] == "type_text").map(|request| request["text"].clone()).collect();
    assert_eq!(typed, [json!("\u{8}\u{8}\u{8}"), json!("1234")]);
}

#[test]
fn a_text_for_an_app_never_goes_to_a_field_of_the_alert_over_it() {
    let (runner, mut session) = a_shop_under_an_alert(49);
    let failure = session.fill(&FillParams { point: Point { x: 200.0, y: 250.0 }, ..fill("1234") }, &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    let inputs: Vec<_> = runner.ops().into_iter().filter(|op| op == "tap" || op == "type_text").collect();
    assert_eq!(inputs, ["tap"]);
}

/// Counts how often an app was started. With `true` its tools hand an app that they start anew its link, as a phone's do.
#[derive(Default)]
struct Mac(AtomicUsize, bool);

impl Host for Mac {
    fn launch(&self, params: &AppOpenParams, _: &str, _: &Call) -> Outcome<bool> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(self.1 && params.relaunch && params.url.is_some())
    }

    fn terminate(&self, _: &str, _: &Call) -> Outcome<()> {
        Ok(())
    }

    fn install(&self, _: &AppInstallParams, _: &Call) -> Outcome<InstalledAppInfo> {
        Err(DriverFailure::engine("no test installs one"))
    }

    fn uninstall(&self, _: &str, _: &Call) -> Outcome<bool> {
        Ok(true)
    }

    fn list_apps(&self, _: &Call) -> Outcome<Vec<InstalledAppInfo>> {
        Ok(Vec::new())
    }
}

/// A runner that recorded `film`, and answers its first `silent` stops with nothing.
fn recording(film: Vec<u8>, silent: usize) -> Runner {
    let mut stops = 0;
    Runner::start(move |request, _| match request["op"].as_str() {
        Some("video_stop") if stops < silent => {
            stops += 1;
            Answer::Silence
        }
        Some("video_stop") => Answer::Json(json!({ "durationMs": 1200, "bytes": film.len() })),
        Some("video_read") => {
            let from = request["offset"].as_u64().unwrap() as usize;
            let most = request["length"].as_u64().unwrap() as usize;
            Answer::Bytes(film[from..(from + most).min(film.len())].to_vec())
        }
        _ => Answer::Json(Value::Null),
    })
}

fn video_at(name: &str) -> VideoStartParams {
    let path = std::env::temp_dir().join(format!("e2e-xctest-{}-{name}.mp4", std::process::id()));
    VideoStartParams { path: path.to_string_lossy().into_owned(), show_touches: true }
}

#[test]
fn a_recording_is_copied_from_the_device_part_by_part() {
    let film: Vec<u8> = (0..9 << 20).map(|at| (at % 251) as u8).collect();
    let runner = recording(film.clone(), 0);
    let mut session = runner.session();
    let video = video_at("parts");
    session.start_video(&video, &call(5000)).unwrap();
    assert_eq!(session.start_video(&video, &call(5000)).unwrap_err().code, DriverErrorCode::InvalidArgument, "one recording at a time");
    let stopped = session.stop_video(&call(20_000)).unwrap();
    assert_eq!(stopped, VideoStopResult { path: video.path.clone(), duration_ms: 1200.0 });
    assert!(std::fs::read(&video.path).unwrap() == film, "the file is the one on the device");
    std::fs::remove_file(&video.path).unwrap();
    let requests = runner.requests();
    assert_eq!(requests[0], json!({ "op": "video_start", "showTouches": true }));
    let ops: Vec<&str> = requests.iter().filter_map(|request| request["op"].as_str()).filter(|op| *op != "ping").collect();
    assert_eq!(ops, ["video_start", "video_stop", "video_read", "video_read", "video_read", "video_discard"]);
    assert_eq!(session.stop_video(&call(5000)).unwrap_err().code, DriverErrorCode::InvalidArgument, "it is over");
}

#[test]
fn a_recording_whose_stop_ran_out_of_time_is_there_for_the_next_one() {
    let runner = recording(b"a film".to_vec(), 1);
    let mut session = runner.session();
    let video = video_at("late");
    session.start_video(&video, &call(5000)).unwrap();
    let failure = session.stop_video(&call(300)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::Timeout, false));
    assert!(!std::path::Path::new(&video.path).exists(), "a part of a file is none");
    assert_eq!(session.stop_video(&call(5000)).unwrap().duration_ms, 1200.0);
    assert_eq!(std::fs::read(&video.path).unwrap(), b"a film");
    std::fs::remove_file(&video.path).unwrap();
}

#[test]
fn a_recording_that_the_runner_lost_is_over_and_says_so() {
    let runner = Runner::start(|request, _| match request["op"].as_str() {
        Some("video_stop") => Answer::Refuse("INVALID_ARGUMENT", false),
        _ => Answer::Json(Value::Null),
    });
    let mut session = runner.session();
    let video = video_at("lost");
    session.start_video(&video, &call(5000)).unwrap();
    let failure = session.stop_video(&call(5000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::InvalidArgument, true));
    assert!(!std::path::Path::new(&video.path).exists());
    assert_eq!(session.stop_video(&call(5000)).unwrap_err().message, "no recording runs");
    let nowhere = VideoStartParams { path: "/no/such/folder/film.mp4".into(), show_touches: false };
    assert_eq!(session.start_video(&nowhere, &call(5000)).unwrap_err().code, DriverErrorCode::InvalidArgument);
    assert_eq!(runner.ops().iter().filter(|op| *op == "video_start").count(), 1, "nothing starts for a file that cannot be written");
}

#[test]
fn a_recording_that_nobody_stopped_ends_when_its_session_closes_and_when_the_next_one_opens() {
    let runner = Runner::start(|_, _| Answer::Json(Value::Null));
    let mut session = runner.session();
    session.close(&call(5000)).unwrap();
    assert!(runner.ops().is_empty(), "a session that records nothing closes without a word");
    session.start_video(&video_at("left"), &call(5000)).unwrap();
    session.close(&call(0)).unwrap();
    assert_eq!(runner.ops(), ["video_start", "video_discard"], "a call that is over closes the session all the same");
    drop(session);
    let gone = |_: &Call| Err(DriverFailure::engine("it stays gone").retryable());
    Session::open(runner.link(), 3.0, Arc::new(Mac::default()), gone, &call(5000)).unwrap();
    assert_eq!(runner.ops(), ["video_discard"], "a run that was killed closed nothing");
}

#[test]
fn taps_that_the_call_has_no_time_for_are_refused_before_the_first() {
    let runner = Runner::start(|_, _| Answer::Json(Value::Null));
    let mut session = runner.session();
    let taps = |count| MultiTapParams { point: Point { x: 10.0, y: 20.0 }, count, target: None };
    let failure = session.multi_tap(&taps(30), &call(5000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    let said =
        failure.message.strip_prefix("tap: 30 taps can take 7800 ms on this device, and ").and_then(|rest| rest.strip_suffix(" ms of the timeout are left"));
    assert!(said.is_some_and(|left| left.parse::<u64>().is_ok_and(|left| left <= 5000)), "{}", failure.message);
    assert_eq!(failure.hint.as_deref(), Some("raise the timeout"));
    assert!(runner.ops().is_empty(), "no tap went out");
    session.multi_tap(&taps(10), &call(5000)).unwrap();
    assert_eq!(runner.requests(), [json!({ "op": "multi_tap", "x": 10.0, "y": 20.0, "count": 10 })]);
}

#[test]
fn an_app_that_was_ended_is_closed_once_the_device_no_longer_names_it_in_front() {
    let runner = Runner::start(|request, count| match request["op"].as_str() {
        Some("foreground_app") if count < 2 => Answer::Json(json!({ "bundleId": "com.example.shop", "pid": 41 })),
        Some("foreground_app") => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 37 })),
        _ => Answer::Json(Value::Null),
    });
    let mut session = runner.session();
    session.close_app("com.example.shop", &call(5000)).unwrap();
    assert_eq!(runner.ops(), ["foreground_app", "foreground_app", "foreground_app"]);
    assert_eq!(session.foreground_app(&call(5000)).unwrap(), None);
}

#[test]
fn an_app_that_was_ended_is_not_brought_back_by_a_runner_that_starts_again() {
    const APP: &str = "com.example.shop";
    let home = Runner::start(|request, _| match request["op"].as_str() {
        Some("foreground_app") => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 37 })),
        _ => Answer::Json(Value::Null),
    });
    // A runner that is gone by the time the app is closed: it leaves the first request after that unanswered, and its port.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let first = Link { route: Route::Tcp { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port() }, token: TOKEN.into() };
    let gone = Arc::new(AtomicBool::new(false));
    let leaves = Arc::clone(&gone);
    std::thread::spawn(move || {
        let mut answer = |request: &Value, _: usize| match request["op"].as_str() {
            _ if leaves.load(Ordering::SeqCst) => Answer::Hang,
            Some("snapshot") => Answer::Json(screen(APP, vec![])),
            Some("foreground_app") => Answer::Json(json!({ "bundleId": APP, "pid": 42 })),
            _ => Answer::Json(Value::Null),
        };
        for stream in listener.incoming().flatten() {
            serve(stream, &channel().0, &mut 0, &mut answer);
            if leaves.load(Ordering::SeqCst) {
                break;
            }
        }
    });
    let (mac, again) = (Arc::new(Mac::default()), home.link());
    let mut session = Session::new(first, 3.0, mac.clone(), move |_: &Call| Ok(again.clone()));
    let open = AppOpenParams { bundle_id: Some(APP.into()), url: None, relaunch: true, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(5000)).unwrap();
    assert_eq!(mac.0.load(Ordering::SeqCst), 1);
    gone.store(true, Ordering::SeqCst);
    session.close_app(APP, &call(5000)).unwrap();
    assert_eq!(mac.0.load(Ordering::SeqCst), 1, "the runner started again, and did not start the app that was closed");
    assert_eq!(home.ops(), ["foreground_app"]);
}

#[test]
fn a_link_that_an_app_was_started_with_is_not_opened_again_in_it() {
    const APP: &str = "com.example.shop";
    let opened = |starts_with_link: bool, relaunch: bool| {
        let runner = Runner::start(|request, _| match request["op"].as_str() {
            Some("snapshot") => Answer::Json(screen(APP, vec![])),
            Some("foreground_app") => Answer::Json(json!({ "bundleId": APP, "pid": 42 })),
            _ => Answer::Json(Value::Null),
        });
        let mac = Arc::new(Mac(AtomicUsize::new(0), starts_with_link));
        let mut session = Session::new(runner.link(), 3.0, mac.clone(), |_: &Call| Err(DriverFailure::engine("it stays gone").retryable()));
        let url = Some("shop://orders/42?ref=cold".into());
        let open = AppOpenParams { bundle_id: Some(APP.into()), url, relaunch, arguments: vec![], environment: Default::default() };
        session.open_app(&open, &call(5000)).unwrap();
        (mac.0.load(Ordering::SeqCst), runner.ops().iter().filter(|op| *op == "open_url").count())
    };
    // How often the app was started, and how often the runner opened the link in it.
    assert_eq!(opened(true, true), (1, 0), "the app started with the link, which is then its first");
    assert_eq!(opened(false, true), (1, 1), "a simulator's tools start an app with no link");
    assert_eq!(opened(true, false), (0, 1), "an app that may run is not started");
}

#[test]
fn a_runner_that_is_started_again_brings_back_only_an_app_that_was_not_left() {
    const APP: &str = "com.example.shop";
    fn shows(home: bool) -> impl Fn(&Value) -> Answer {
        move |request| match request["op"].as_str() {
            Some("snapshot") => Answer::Json(screen(APP, vec![])),
            Some("foreground_app") if home => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 1 })),
            Some("foreground_app") => Answer::Json(json!({ "bundleId": APP, "pid": 42 })),
            _ => Answer::Json(Value::Null),
        }
    }
    type Leave = fn(&mut Session) -> Outcome<()>;
    let leaves: [(Leave, usize); 3] =
        [(|_| Ok(()), 2), (|session| session.home(&call(5000)), 1), (|session| session.uninstall_app(APP, &call(5000)).map(drop), 1)];
    for (at, (leave, starts)) in leaves.into_iter().enumerate() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let link = Link { route: Route::Tcp { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port() }, token: TOKEN.into() };
        std::thread::spawn(move || {
            let mut home = false;
            // This runner is gone once a request has no answer.
            serve(listener.accept().unwrap().0, &channel().0, &mut 0, &mut |request, _| {
                home |= request["op"] == "home";
                if request["op"] == "set_location" { Answer::Hang } else { shows(home)(request) }
            });
        });
        let next = Runner::start(|request, _| shows(false)(request));
        let (mac, started) = (Arc::new(Mac::default()), next.link());
        let mut session = Session::new(link, 3.0, mac.clone(), move |_: &Call| Ok(started.clone()));
        let open = AppOpenParams { bundle_id: Some(APP.into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
        session.open_app(&open, &call(5000)).unwrap();
        leave(&mut session).unwrap();
        session.set_location(&LocationParams { latitude: 1.0, longitude: 2.0 }, &call(5000)).unwrap_err();
        session.foreground_app(&call(5000)).unwrap();
        assert_eq!(mac.0.load(Ordering::SeqCst), starts, "case {at}");
    }
}

#[test]
fn a_password_is_replaced_whole_however_long_it_is_and_wherever_the_caret_is() {
    for (length, caret) in [(80, None), (80, Some(30)), (250, None), (5, Some(0))] {
        let (runner, content) = typing_a_secret(&"x".repeat(length), caret);
        let secret = FillParams { sensitive: true, ..fill("new") };
        runner.session().fill(&secret, &call(20_000)).unwrap();
        assert_eq!(*content.lock().unwrap(), "new", "{length} characters, the caret at {caret:?}");
    }
    let (runner, content) = typing_a_secret("", None);
    runner.session().fill(&fill("new"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "new");
    assert_eq!(runner.requests().iter().filter(|request| request["op"] == "type_text").count(), 1, "an empty one is not erased");
}

/// The page of a sign in session is drawn by a service inside the app, and the app lists none of its fields.
#[test]
fn a_password_on_the_page_that_a_service_draws_inside_the_app_is_replaced_whole() {
    for caret in [None, Some(4)] {
        let page = |text: &str, focused: bool| {
            let dots = if text.is_empty() { "Password".to_owned() } else { "\u{2022}".repeat(text.len()) };
            let mut app = screen("com.example.shop", vec![json!([2, 9, 0, 20, 300, 360, 40, "sign-in", "Sign in"])]);
            let field = json!([2, 50, if focused { 4 } else { 0 }, 20, 100, 360, 40, "password", "", dots, "Password"]);
            app["over"] = screen("com.apple.SafariViewService", vec![field]);
            app
        };
        let (runner, content) = typing_on(page, "old password", false, caret);
        runner.session().fill(&FillParams { sensitive: true, ..fill("new") }, &call(20_000)).unwrap();
        assert_eq!(*content.lock().unwrap(), "new", "the caret at {caret:?}");
    }
}

#[test]
fn a_password_that_stays_in_its_field_is_a_failure_and_nothing_is_typed_after_it() {
    let runner = Runner::start(|request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(screen("com.example.shop", vec![json!([2, 50, 4, 20, 100, 360, 40, "password", "", "\u{2022}\u{2022}"])])),
        _ => Answer::Json(Value::Null),
    });
    let failure = runner.session().fill(&fill("new"), &call(300)).unwrap_err();
    assert!(failure.delivered && !failure.message.contains("new"));
    assert!(runner.requests().iter().all(|request| !request["text"].as_str().unwrap_or_default().contains("new")));
}

#[test]
fn erasing_a_paragraph_is_no_secret_to_a_runner_that_would_log_one() {
    let runner = typing("old text", false, Some(3));
    runner.session().fill(&fill("new"), &call(5000)).unwrap();
    let typed: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "type_text").collect();
    assert_eq!(typed.iter().map(|request| &request["sensitive"]).collect::<Vec<_>>(), [&json!(false); 3]);
}

#[test]
fn a_screen_lost_before_a_long_field_is_touched_leaves_the_fill_undelivered() {
    let lost_at = |lost: usize| {
        let mut looks = 0;
        let runner = Runner::start(move |request, _| {
            if request["op"] != "snapshot" {
                return Answer::Json(Value::Null);
            }
            looks += 1;
            if looks == lost { Answer::Refuse("ENGINE_FAILURE", false) } else { Answer::Json(screen("com.example.shop", vec![field(&"x".repeat(300), true)])) }
        });
        let failure = runner.session().fill(&fill("new"), &call(10_000)).unwrap_err();
        (failure.delivered, runner.ops().iter().any(|op| op != "snapshot"))
    };
    assert_eq!([lost_at(2), lost_at(3)], [(false, false), (true, true)]);
}

#[test]
fn a_cancel_ends_a_long_text_after_the_part_that_is_out() {
    let token = CancelToken::default();
    let canceller = token.clone();
    let runner = Runner::start(move |request, _| {
        if request["op"] == "type_text" {
            canceller.cancel();
        }
        Answer::Json(screen("com.example.shop", vec![field("", true)]))
    });
    let long = TypeParams { text: "word ".repeat(100), sensitive: false, key_delay_ms: None };
    let failure = runner.session().type_text(&long, &Call::new("typeText", Duration::from_secs(60), token)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::Cancelled, true));
    let typed: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "type_text").collect();
    assert_eq!(typed.len(), 1);
    // A second of keys at most.
    assert!(typed[0]["text"].as_str().unwrap().len() as u64 <= typed[0]["rate"].as_u64().unwrap());
}

#[test]
fn four_taps_that_select_a_text_are_input_that_is_out() {
    let runner = Runner::start(|request, _| match request["op"].as_str() {
        Some("type_text") => Answer::Refuse("ENGINE_FAILURE", false),
        _ => Answer::Json(screen("com.example.shop", vec![field("you@example.com", true)])),
    });
    assert!(runner.session().fill(&fill(""), &call(20_000)).unwrap_err().delivered);
    assert_eq!(runner.ops()[1..], ["multi_tap", "type_text"]);
}

#[test]
fn a_keyboard_that_nothing_can_hide_had_no_input() {
    let keyboard = json!([1, 19, 0, 0, 500, 400, 300, "", ""]);
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(screen("com.example.shop", vec![keyboard.clone()])),
        _ => Answer::Refuse("UNSUPPORTED_CAPABILITY", false),
    });
    let failure = runner.session().dismiss_keyboard(&call(5000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert_eq!(runner.ops(), ["snapshot", "toggle_keyboard"]);
}

#[test]
fn a_home_press_that_leaves_the_app_in_front_is_a_failure() {
    let runner = Runner::start(|request, _| match request["op"].as_str() {
        Some("foreground_app") => Answer::Json(json!({ "bundleId": "com.example.shop", "pid": 42 })),
        _ => Answer::Json(Value::Null),
    });
    let failure = runner.session().home(&call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::EngineFailure, true));
}

#[test]
fn a_home_press_that_a_system_alert_swallows_is_a_failure() {
    let runner = Runner::start(|request, _| match request["op"].as_str() {
        Some("snapshot") if request["app"].is_null() => Answer::Json(screen("com.apple.springboard", prompt())),
        Some("snapshot") => Answer::Json(screen("com.example.shop", vec![])),
        Some("foreground_app") if request["app"].is_null() => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 1 })),
        Some("foreground_app") => Answer::Json(json!({ "bundleId": "com.example.shop", "pid": 42 })),
        _ => Answer::Json(Value::Null),
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some("com.example.shop".into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(10_000)).unwrap();
    let failure = session.home(&call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::EngineFailure, true));
}

#[test]
fn a_field_inside_the_one_with_the_focus_is_filled_without_a_tap() {
    let mut held = String::new();
    let runner = Runner::start(move |request, _| {
        if request["op"] == "snapshot" {
            let fields = vec![json!([2, 49, 4, 20, 100, 360, 40, "outer", "Address", held]), json!([3, 49, 0, 20, 100, 360, 40, "inner", "Address"])];
            return Answer::Json(screen("com.apple.mobilesafari", fields));
        }
        held.push_str(request["text"].as_str().unwrap_or_default());
        Answer::Json(Value::Null)
    });
    runner.session().fill(&fill("new"), &call(20_000)).unwrap();
    let ops = runner.ops();
    assert!(ops.contains(&"type_text".into()) && !ops.contains(&"tap".into()), "{ops:?}");
}

#[test]
fn an_alert_that_the_app_has_only_just_asked_for_is_waited_for() {
    let mut answered = false;
    let runner = Runner::start(move |request, count| {
        answered |= request["op"] == "tap";
        let up = count >= 5 && !answered;
        let alert = vec![json!([2, 7, 0, 60, 300, 280, 180, "", "Delete?"]), json!([3, 9, 0, 70, 430, 120, 40, "", "OK"])];
        Answer::Json(screen("com.example.shop", if up { alert } else { vec![] }))
    });
    runner.session().alert(AlertAction::Accept, &call(20_000)).unwrap();
}

#[test]
fn an_alert_is_answered_only_once_it_is_gone_or_another_one_is_up() {
    // iOS drops the taps on an alert that has just come up.
    let answered = |next: Option<&'static str>, dropped: usize| {
        let mut taps = 0;
        let mut message = "Delete the first file?";
        let runner = Runner::start(move |request, _| {
            if request["op"] == "tap" {
                taps += 1;
                message = next.filter(|_| taps > dropped).unwrap_or(message);
                return Answer::Json(Value::Null);
            }
            let rows = vec![
                json!([2, 7, 0, 60, 300, 280, 180, "", "Shop"]),
                json!([3, 48, 0, 70, 340, 260, 40, "", message]),
                json!([3, 9, 0, 70, 430, 120, 40, "", "Cancel"]),
                json!([3, 9, 0, 210, 430, 120, 40, "", "Delete"]),
            ];
            Answer::Json(screen("com.example.shop", rows))
        });
        let outcome = runner.session().alert(AlertAction::Accept, &call(20_000));
        (outcome, runner.ops().iter().filter(|op| *op == "tap").count())
    };
    for dropped in [0, 1] {
        let (outcome, taps) = answered(Some("Delete the second file?"), dropped);
        outcome.unwrap();
        assert_eq!(taps, dropped + 1, "the next alert is not answered too");
    }
    let (outcome, taps) = answered(None, 0);
    let failure = outcome.unwrap_err();
    assert_eq!(taps, 2);
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::EngineFailure, true));
    assert_eq!(failure.message, "tap: the alert stayed after a tap on \"Delete\"");
}

/// UIKit drops a tap on the button while an alert that was just answered still leaves, and the tree says nothing of that.
#[test]
fn the_back_button_is_pressed_once_the_picture_holds_still() {
    let picture = include_bytes!("../frames/half.jpg").to_vec();
    let runner = Runner::start(move |request, _| match request["op"].as_str().unwrap() {
        "screenshot" => Answer::Bytes(picture.clone()),
        "snapshot" => {
            let bar = vec![json!([2, 21, 0, 0, 44, 400, 44, "", "Checkout"]), json!([3, 9, 0, 8, 44, 44, 44, "BackButton", "Shop"])];
            Answer::Json(screen("com.example.shop", bar))
        }
        _ => Answer::Json(Value::Null),
    });
    runner.session().back(&call(5000)).unwrap();
    let ops = runner.ops();
    let tap = ops.iter().position(|op| op == "tap").expect("the button is pressed");
    assert!(ops[..tap].iter().filter(|op| *op == "screenshot").count() >= 2, "{ops:?}");
    assert_eq!(ops[tap - 1], "snapshot", "the button is looked for once the picture is still");
}

/// iOS 26 shows a sheet of actions in a popover on an iPhone too, and leaves out the button that cancels it.
#[test]
fn a_sheet_with_no_button_to_cancel_it_is_dismissed_beside_it() {
    let mut up = true;
    let runner = Runner::start(move |request, _| {
        if request["op"] == "tap" {
            let (x, y) = (request["x"].as_f64().unwrap(), request["y"].as_f64().unwrap());
            assert!(!(80.0..320.0).contains(&x) || !(346.0..526.0).contains(&y), "a tap on the sheet chooses its only action");
            up = false;
            return Answer::Json(Value::Null);
        }
        let sheet = vec![
            json!([2, 1, 0, 0, 0, 400, 800, "PopoverDismissRegion", "dismiss popup"]),
            json!([2, 18, 0, 80, 346, 240, 180]),
            json!([3, 5, 0, 80, 346, 240, 180, "", "Discard the draft?"]),
            json!([4, 9, 0, 96, 440, 208, 52, "", "Discard"]),
        ];
        Answer::Json(screen("com.example.shop", if up { sheet } else { Vec::new() }))
    });
    runner.session().alert(AlertAction::Dismiss, &call(20_000)).unwrap();
    assert_eq!(runner.ops().iter().filter(|op| *op == "tap").count(), 1);
}

/// A button of such a sheet is one of its actions whatever it is called, and "Don't Save" throws the changes away. Only one
/// that cancels is a way out of it.
#[test]
fn a_sheet_that_a_tap_beside_it_dismisses_is_never_dismissed_with_one_of_its_actions() {
    let dismissed_at = |last: &'static str| {
        let mut up = true;
        let runner = Runner::start(move |request, _| {
            if request["op"] == "tap" {
                up = false;
                return Answer::Json(Value::Null);
            }
            let sheet = vec![
                json!([2, 1, 0, 0, 0, 400, 800, "PopoverDismissRegion", "dismiss popup"]),
                json!([2, 18, 0, 80, 346, 240, 180]),
                json!([3, 5, 0, 80, 346, 240, 180, "", "Save the changes?"]),
                json!([4, 9, 0, 96, 400, 208, 52, "", "Save"]),
                json!([4, 9, 0, 96, 460, 208, 52, "", last]),
            ];
            Answer::Json(screen("com.example.shop", if up { sheet } else { Vec::new() }))
        });
        runner.session().alert(AlertAction::Dismiss, &call(20_000)).unwrap();
        let taps: Vec<_> = runner.requests().into_iter().filter(|request| request["op"] == "tap").collect();
        let [tap] = &taps[..] else { panic!("{taps:?}") };
        (tap["x"].as_f64().unwrap(), tap["y"].as_f64().unwrap())
    };
    let (x, y) = dismissed_at("Don\u{2019}t Save");
    assert!(!(80.0..320.0).contains(&x) || !(346.0..526.0).contains(&y), "a tap at {x}, {y} is on the sheet");
    assert_eq!(dismissed_at("Cancel"), (200.0, 486.0), "the button that cancels it is the way out");
}

/// On its side an iPhone leaves a tall popover no room above or below it, and plenty to its left and right.
#[test]
fn a_sheet_on_a_phone_on_its_side_is_dismissed_beside_it_where_there_is_room() {
    let mut up = true;
    let runner = Runner::start(move |request, _| {
        if request["op"] == "tap" {
            up = false;
            return Answer::Json(Value::Null);
        }
        let mut nodes = vec![json!([0, 2, 0, 0, 0, 800, 400, "", "Shop"]), json!([1, 4, 0, 0, 0, 800, 400])];
        if up {
            nodes.extend([
                json!([2, 1, 0, 0, 0, 800, 400, "PopoverDismissRegion", "dismiss popup"]),
                json!([2, 18, 0, 240, 24, 320, 352]),
                json!([3, 5, 0, 240, 24, 320, 352, "", "Save the changes?"]),
                json!([4, 9, 0, 256, 200, 288, 52, "", "Save"]),
                json!([4, 9, 0, 256, 260, 288, 52, "", "Don\u{2019}t Save"]),
            ]);
        }
        Answer::Json(json!({ "app": "com.example.shop", "orientation": 3, "scale": 3.0, "screen": [400, 800], "truncated": false, "nodes": nodes }))
    });
    runner.session().alert(AlertAction::Dismiss, &call(20_000)).unwrap();
    let taps: Vec<_> = runner.requests().into_iter().filter(|request| request["op"] == "tap").collect();
    let [tap] = &taps[..] else { panic!("{taps:?}") };
    let (x, y) = (tap["x"].as_f64().unwrap(), tap["y"].as_f64().unwrap());
    assert!(!(240.0..560.0).contains(&x) || !(24.0..376.0).contains(&y), "a tap at {x}, {y} is on the sheet");
}

/// A sheet comes up small and grows into place, and what was beside it at first can be one of its actions then.
#[test]
fn a_sheet_that_grew_since_it_was_found_is_dismissed_beside_where_it_is_now() {
    let (mut up, mut reads) = (true, 0);
    let runner = Runner::start(move |request, _| {
        if request["op"] == "tap" {
            up = false;
            return Answer::Json(Value::Null);
        }
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        reads += 1;
        let [y, height] = if reads == 1 { [600, 20] } else { [200, 420] };
        let sheet = vec![
            json!([2, 1, 0, 0, 0, 400, 800, "PopoverDismissRegion", "dismiss popup"]),
            json!([2, 18, 0, 80, y, 240, height]),
            json!([3, 5, 0, 80, y, 240, height, "", "Discard the draft?"]),
            json!([4, 9, 0, 96, y + 4, 208, 12, "", "Discard"]),
        ];
        Answer::Json(screen("com.example.shop", if up { sheet } else { Vec::new() }))
    });
    runner.session().alert(AlertAction::Dismiss, &call(20_000)).unwrap();
    let taps: Vec<_> = runner.requests().into_iter().filter(|request| request["op"] == "tap").collect();
    let [tap] = &taps[..] else { panic!("{taps:?}") };
    let (x, y) = (tap["x"].as_f64().unwrap(), tap["y"].as_f64().unwrap());
    assert!(!(80.0..320.0).contains(&x) || !(200.0..620.0).contains(&y), "a tap at {x}, {y} is on the sheet as it is now");
}

/// Every button of a sheet is one of its actions unless it says that it cancels, wherever it is and whatever it refuses.
#[test]
fn a_sheet_with_no_way_out_but_its_actions_is_not_dismissed() {
    let runner = Runner::start(move |_, _| {
        let sheet = vec![
            json!([2, 5, 0, 8, 640, 384, 150, "", "Save the changes?"]),
            json!([3, 9, 0, 8, 650, 384, 56, "", "Save"]),
            json!([3, 9, 0, 8, 707, 384, 56, "", "Don\u{2019}t Save"]),
        ];
        Answer::Json(screen("com.example.shop", sheet))
    });
    let failure = runner.session().alert(AlertAction::Dismiss, &call(3000)).unwrap_err();
    assert!(!runner.ops().contains(&"tap".into()), "{failure:?}");
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false), "{failure:?}");
}

/// The runner reads the app before the one that took its place. iOS stops it a moment later, and a read that is out then
/// gets no answer, so it is asked for once.
#[test]
fn the_app_the_session_opened_is_listed_behind_the_one_in_front_as_it_last_answered() {
    const SHOP: &str = "com.example.shop";
    // In front, behind a browser, and stopped there.
    let state = Arc::new(AtomicUsize::new(0));
    let now = state.clone();
    let mut asked = false;
    let runner = Runner::start(move |request, _| {
        let (state, own) = (now.load(Ordering::SeqCst), request["app"] == SHOP);
        let shop = |count: u32| screen(SHOP, vec![json!([2, 48, 0, 20, 100, 360, 40, "backgrounds", format!("backgrounds: {count}")])]);
        match request["op"].as_str().unwrap() {
            "snapshot" if own => Answer::Refuse("ENGINE_FAILURE", false),
            "snapshot" if state > 0 => {
                let mut browser = screen("com.apple.mobilesafari", vec![json!([2, 9, 0, 20, 60, 60, 40, "", "Done"])]);
                if request["opened"] == SHOP {
                    assert!(!std::mem::replace(&mut asked, true));
                    browser["opened"] = shop(1);
                }
                Answer::Json(browser)
            }
            "snapshot" => Answer::Json(shop(0)),
            "foreground_app" if state > 0 && !own => Answer::Json(json!({ "bundleId": "com.apple.mobilesafari", "pid": 7 })),
            "foreground_app" => Answer::Json(json!({ "bundleId": SHOP, "pid": 42 })),
            _ => Answer::Json(Value::Null),
        }
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some(SHOP.into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(10_000)).unwrap();
    let mut read = || session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert!(read().nodes.iter().all(|node| node.bundle_id.is_none() && !node.invisible));
    for away in [1, 2] {
        state.store(away, Ordering::SeqCst);
        let screen = read();
        assert_eq!(screen.app_bundle_id.as_deref(), Some("com.apple.mobilesafari"));
        let (front, behind): (Vec<_>, Vec<_>) = screen.nodes.iter().partition(|node| node.bundle_id.is_none());
        assert!(front.iter().any(|node| node.label.as_deref() == Some("Done") && node.hittable));
        assert!(behind.iter().all(|node| node.bundle_id.as_deref() == Some(SHOP) && node.behind && node.invisible && !node.hittable));
        assert!(behind.iter().any(|node| node.label.as_deref() == Some("backgrounds: 1")), "state {away}");
    }
    state.store(0, Ordering::SeqCst);
    assert!(read().nodes.iter().all(|node| node.bundle_id.is_none() && !node.invisible));
}

/// A system alert over another app, or over the home screen, covers nothing of the app that the session opened. iOS has
/// stopped that app by the time the alert is gone, so what it said as it left is all there is to list of it.
#[test]
fn the_app_behind_stays_listed_through_a_system_alert_over_another_app() {
    const SHOP: &str = "com.example.shop";
    // In front, behind a browser, and behind the home screen with an alert on it.
    for path in [&[1, 2, 1][..], &[2, 1]] {
        let state = Arc::new(AtomicUsize::new(0));
        let now = state.clone();
        let mut asked = false;
        let runner = Runner::start(move |request, _| {
            let (state, own) = (now.load(Ordering::SeqCst), request["app"] == SHOP);
            let shop = |count: u32| screen(SHOP, vec![json!([2, 48, 0, 20, 100, 360, 40, "backgrounds", format!("backgrounds: {count}")])]);
            match request["op"].as_str().unwrap() {
                "snapshot" if own => Answer::Refuse("ENGINE_FAILURE", false),
                "snapshot" if state > 0 => {
                    let browser = || screen("com.apple.mobilesafari", vec![json!([2, 9, 0, 20, 60, 60, 40, "", "Done"])]);
                    let mut front = if state == 2 { screen("com.apple.springboard", prompt()) } else { browser() };
                    // The app answers the one read that comes as it leaves.
                    if request["opened"] == SHOP && !std::mem::replace(&mut asked, true) {
                        front["opened"] = shop(1);
                    }
                    Answer::Json(front)
                }
                "snapshot" => Answer::Json(shop(0)),
                "foreground_app" if state == 2 => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 1 })),
                "foreground_app" if state == 1 && !own => Answer::Json(json!({ "bundleId": "com.apple.mobilesafari", "pid": 7 })),
                "foreground_app" => Answer::Json(json!({ "bundleId": SHOP, "pid": 42 })),
                _ => Answer::Json(Value::Null),
            }
        });
        let mut session = runner.session();
        let open = AppOpenParams { bundle_id: Some(SHOP.into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
        session.open_app(&open, &call(10_000)).unwrap();
        let mut read = || session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
        read();
        for &away in path {
            state.store(away, Ordering::SeqCst);
            let screen = read();
            let behind: Vec<_> = screen.nodes.iter().filter(|node| node.behind).collect();
            assert!(behind.iter().all(|node| node.bundle_id.as_deref() == Some(SHOP) && !node.hittable));
            assert!(behind.iter().any(|node| node.label.as_deref() == Some("backgrounds: 1")), "state {away} of {path:?}");
            assert_eq!(screen.nodes.iter().any(|node| node.role == "Alert"), away == 2);
        }
    }
}

/// The screen that a popover hides from VoiceOver, and that popover as it is listed alone.
fn popover_alone() -> (Vec<Value>, Vec<Value>) {
    let around = vec![json!([2, 1, 0, 0, 0, 400, 800]), json!([3, 48, 0, 20, 100, 300, 20, "date", "date: 2026-01-20"])];
    let popover = vec![
        json!([2, 1, 0, 0, 0, 400, 800]),
        json!([3, 1, 0, 20, 300, 350, 330]),
        json!([4, 9, 0, 100, 400, 40, 40, "", "20"]),
        json!([3, 9, 0, 0, 0, 400, 800, "PopoverDismissRegion", "dismiss popup"]),
    ];
    (around, popover)
}

/// The second read that a popover of the app in front needs is of that app alone: the one that the session opened came
/// with the first read, and iOS may have stopped it since.
#[test]
fn the_screen_around_a_popover_is_read_while_the_app_the_session_opened_is_behind() {
    const SHOP: &str = "com.example.shop";
    let away = Arc::new(AtomicUsize::new(0));
    let now = away.clone();
    let runner = Runner::start(move |request, _| {
        let (away, own, everything) = (now.load(Ordering::SeqCst) > 0, request["app"] == SHOP, request["behind"] == true);
        let (around, popover) = popover_alone();
        match request["op"].as_str().unwrap() {
            "snapshot" if own => Answer::Refuse("ENGINE_FAILURE", false),
            "snapshot" if away && everything => Answer::Json(screen("com.apple.mobilesafari", [around, popover].concat())),
            "snapshot" if away => {
                let mut browser = screen("com.apple.mobilesafari", popover);
                browser["opened"] = screen(SHOP, vec![json!([2, 48, 0, 20, 100, 360, 40, "", "Order 9"])]);
                Answer::Json(browser)
            }
            "snapshot" => Answer::Json(screen(SHOP, Vec::new())),
            "foreground_app" if away && !own => Answer::Json(json!({ "bundleId": "com.apple.mobilesafari", "pid": 7 })),
            "foreground_app" => Answer::Json(json!({ "bundleId": SHOP, "pid": 42 })),
            _ => Answer::Json(Value::Null),
        }
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some(SHOP.into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(10_000)).unwrap();
    away.store(1, Ordering::SeqCst);
    runner.requests();
    let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    let date = shown.nodes.iter().find(|node| node.identifier.as_deref() == Some("date")).expect("the text beside the popover");
    assert!(!date.hittable && !date.invisible && date.bundle_id.is_none());
    let order = shown.nodes.iter().find(|node| node.label.as_deref() == Some("Order 9")).expect("the app behind the browser");
    assert!(order.invisible && order.bundle_id.as_deref() == Some(SHOP));
    let reads = [
        json!({ "op": "snapshot", "opened": SHOP }),
        json!({ "op": "snapshot", "opened": SHOP, "behind": true }),
        json!({ "op": "snapshot", "app": "com.apple.springboard" }),
    ];
    assert_eq!(runner.requests(), reads);
}

/// The app under a system alert still runs, so it answers the second read that a popover of its own needs.
#[test]
fn the_screen_around_a_popover_is_read_under_a_system_alert() {
    const SHOP: &str = "com.example.shop";
    let runner = Runner::start(move |request, _| {
        let (around, popover) = popover_alone();
        match request["op"].as_str().unwrap() {
            "snapshot" if request["app"].is_null() => {
                let mut home = screen("com.apple.springboard", prompt());
                home["opened"] = screen(SHOP, popover);
                Answer::Json(home)
            }
            "snapshot" if request["behind"] == true => Answer::Json(screen(SHOP, [around, popover].concat())),
            "snapshot" => Answer::Refuse("ENGINE_FAILURE", false),
            "foreground_app" if request["app"].is_null() => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 1 })),
            "foreground_app" => Answer::Json(json!({ "bundleId": SHOP, "pid": 42 })),
            _ => Answer::Json(Value::Null),
        }
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some(SHOP.into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(10_000)).unwrap();
    let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    let date = shown.nodes.iter().find(|node| node.identifier.as_deref() == Some("date")).expect("the text beside the popover");
    assert!(!date.hittable && !date.invisible && date.bundle_id.is_none());
    assert!(shown.nodes.iter().any(|node| node.role == "Alert" && node.hittable));
    let everything: Vec<Value> = runner.requests().into_iter().filter(|request| request["behind"] == true).collect();
    assert_eq!(everything, [json!({ "op": "snapshot", "app": SHOP, "behind": true })]);
}

/// The app lists nothing of the browser that `SFSafariViewController` shows in it. A service draws that.
#[test]
fn the_browser_that_a_service_draws_inside_the_app_is_listed_over_it_and_takes_the_tap() {
    const SHOP: &str = "com.example.shop";
    const SERVICE: &str = "com.apple.SafariViewService";
    let runner = Runner::start(move |request, _| match request["op"].as_str().unwrap() {
        "snapshot" => {
            let mut app = screen(SHOP, vec![json!([2, 9, 0, 20, 300, 360, 40, "open-browser", "Open browser"])]);
            if request["app"].is_null() {
                app["over"] = screen(SERVICE, vec![json!([2, 9, 0, 16, 62, 44, 44, "Close", "Done"]), json!([2, 9, 0, 26, 62, 341, 44, "URL", "Address"])]);
            }
            Answer::Json(app)
        }
        "foreground_app" => Answer::Json(json!({ "bundleId": SHOP, "pid": 42 })),
        _ => Answer::Json(Value::Null),
    });
    let mut session = runner.session();
    let open = AppOpenParams { bundle_id: Some(SHOP.into()), url: None, relaunch: false, arguments: vec![], environment: Default::default() };
    session.open_app(&open, &call(10_000)).unwrap();
    let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert_eq!(shown.app_bundle_id.as_deref(), Some(SHOP));
    let listed: Vec<_> = shown.nodes.iter().map(|node| (node.index, node.depth, node.role.as_str(), node.bundle_id.as_deref(), node.hittable)).collect();
    let expected = [
        (0, 0, "Application", None, false),
        (1, 1, "Window", None, false),
        (2, 2, "Button", None, false),
        (3, 1, "Window", Some(SERVICE), true),
        (4, 2, "Button", Some(SERVICE), true),
        (5, 2, "Button", Some(SERVICE), true),
    ];
    assert_eq!(listed, expected);
    let done = NodeTarget { bundle_id: Some(SERVICE.into()), label: Some("Done".into()), ..target("Button", "Close", shown.nodes[4].rect) };
    session.tap(&TapParams { point: Point { x: 0.0, y: 0.0 }, target: Some(done) }, &call(5000)).unwrap();
    let tap = runner.requests().into_iter().find(|request| request["op"] == "tap").unwrap();
    assert_eq!((tap["x"].as_f64(), tap["y"].as_f64()), (Some(38.0), Some(84.0)));
}

/// SpringBoard lists the banner twice, and takes no press on one that is still coming in.
#[test]
fn the_banner_of_a_notification_is_listed_once_over_the_app_and_pressed_until_it_goes() {
    const SHOP: &str = "com.example.shop";
    let mut presses = 0;
    let runner = Runner::start(move |request, _| {
        let own = request["app"] == "com.apple.springboard";
        match request["op"].as_str().unwrap() {
            "tap" => {
                presses += 1;
                Answer::Json(Value::Null)
            }
            "snapshot" if own && presses < 2 => {
                let banner = || {
                    vec![
                        json!([3, 1, 0, 8, 59, 386, 66, "NotificationShortLookView", "SHOP, now, Order 9 is ready"]),
                        json!([4, 9, 0, 8, 59, 386, 66, "ShortLook.Platter.Content.Seamless", "now, Order 9 is ready"]),
                        json!([5, 48, 0, 72, 73, 270, 18, "NotificationTitle", "Order 9 is ready"]),
                    ]
                };
                let holder = json!([2, 1, 0, 8, 59, 386, 66, "", "Notification"]);
                Answer::Json(screen("com.apple.springboard", [vec![holder.clone()], banner(), vec![holder], banner()].concat()))
            }
            "snapshot" if own => Answer::Json(screen("com.apple.springboard", Vec::new())),
            "snapshot" => Answer::Json(screen(SHOP, vec![json!([2, 9, 0, 20, 70, 360, 40, "", "Back"]), json!([2, 9, 0, 20, 300, 360, 40, "", "Buy"])])),
            "foreground_app" => Answer::Json(json!({ "bundleId": SHOP, "pid": 42 })),
            _ => Answer::Json(Value::Null),
        }
    });
    let mut session = runner.session();
    let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert_eq!(shown.app_bundle_id.as_deref(), Some(SHOP));
    let titles: Vec<_> = shown.nodes.iter().filter(|node| node.label.as_deref() == Some("Order 9 is ready")).collect();
    let [title] = titles[..] else { panic!("{titles:?}") };
    assert!(title.hittable && title.bundle_id.as_deref() == Some("com.apple.springboard"));
    let hittable = |label: &str| shown.nodes.iter().find(|node| node.label.as_deref() == Some(label)).unwrap().hittable;
    assert_eq!((hittable("Back"), hittable("Buy")), (false, true), "the banner takes the touches where it is");
    let target = NodeTarget { label: title.label.clone(), bundle_id: title.bundle_id.clone(), ..target("StaticText", "NotificationTitle", title.rect) };
    session.tap(&TapParams { point: title.rect.center(), target: Some(target) }, &call(20_000)).unwrap();
    assert_eq!(runner.ops().iter().filter(|op| *op == "tap").count(), 2);
    // Once SpringBoard has no banner, the next read of the screen does not ask it again.
    let mut asked = || {
        session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
        runner.requests().iter().filter(|request| request["app"] == "com.apple.springboard").count()
    };
    assert_eq!((asked(), asked()), (1, 0));
}

/// A second notification can take the place of the one that was pressed, in the same frame.
#[test]
fn a_banner_that_another_notification_replaced_is_not_pressed_again() {
    const SPRINGBOARD: &str = "com.apple.springboard";
    let mut presses = 0;
    let runner = Runner::start(move |request, _| match request["op"].as_str().unwrap() {
        "tap" => {
            presses += 1;
            Answer::Json(Value::Null)
        }
        "snapshot" if request["app"] == SPRINGBOARD => {
            let order = if presses == 0 { 9 } else { 7 };
            let banner = vec![
                json!([2, 1, 0, 8, 59, 386, 66, "NotificationShortLookView", format!("SHOP, now, Order {order} is ready")]),
                json!([3, 48, 0, 72, 73, 270, 18, "NotificationTitle", format!("Order {order} is ready")]),
            ];
            Answer::Json(screen(SPRINGBOARD, banner))
        }
        "snapshot" => Answer::Json(screen("com.example.shop", vec![json!([2, 9, 0, 20, 300, 360, 40, "", "Buy"])])),
        _ => Answer::Json(Value::Null),
    });
    let rect = Rect { x: 72.0, y: 73.0, width: 270.0, height: 18.0 };
    let title = NodeTarget { label: Some("Order 9 is ready".into()), bundle_id: Some(SPRINGBOARD.into()), ..target("StaticText", "NotificationTitle", rect) };
    runner.session().tap(&TapParams { point: rect.center(), target: Some(title) }, &call(20_000)).unwrap();
    assert_eq!(runner.ops().iter().filter(|op| *op == "tap").count(), 1, "the second press would open order 7");
}

/// A read that found no banner is good for a second, and the home screen lists one of its own without that read.
#[test]
fn a_banner_on_the_home_screen_that_stays_is_pressed_again_right_after_a_read_that_found_none() {
    const SPRINGBOARD: &str = "com.apple.springboard";
    let (home, mut presses) = (Arc::new(AtomicBool::new(false)), 0);
    let at_home = home.clone();
    let runner = Runner::start(move |request, _| {
        let banner = vec![
            json!([2, 1, 0, 8, 59, 386, 66, "NotificationShortLookView", "SHOP, now, Order 9 is ready"]),
            json!([3, 48, 0, 72, 73, 270, 18, "NotificationTitle", "Order 9 is ready"]),
        ];
        match request["op"].as_str().unwrap() {
            "tap" => {
                presses += 1;
                Answer::Json(Value::Null)
            }
            "snapshot" if at_home.load(Ordering::SeqCst) => Answer::Json(screen(SPRINGBOARD, if presses < 2 { banner } else { Vec::new() })),
            "snapshot" if request["app"] == SPRINGBOARD => Answer::Json(screen(SPRINGBOARD, Vec::new())),
            "snapshot" => Answer::Json(screen("com.example.shop", vec![json!([2, 9, 0, 20, 300, 360, 40, "", "Buy"])])),
            _ => Answer::Json(Value::Null),
        }
    });
    let mut session = runner.session();
    session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    home.store(true, Ordering::SeqCst);
    let rect = Rect { x: 72.0, y: 73.0, width: 270.0, height: 18.0 };
    let title = NodeTarget { label: Some("Order 9 is ready".into()), bundle_id: Some(SPRINGBOARD.into()), ..target("StaticText", "NotificationTitle", rect) };
    session.tap(&TapParams { point: rect.center(), target: Some(title) }, &call(20_000)).unwrap();
    assert_eq!(runner.ops().iter().filter(|op| *op == "tap").count(), 2);
}

/// The elements of the browser that a service draws in the app name that service, and none of them is SpringBoard's.
#[test]
fn the_banner_of_a_notification_is_listed_over_the_browser_that_a_service_draws_inside_the_app() {
    const SPRINGBOARD: &str = "com.apple.springboard";
    let runner = Runner::start(move |request, _| match request["op"].as_str().unwrap() {
        "snapshot" if request["app"] == SPRINGBOARD => {
            let banner = vec![
                json!([2, 1, 0, 8, 59, 386, 66, "", "Notification"]),
                json!([3, 1, 0, 8, 59, 386, 66, "NotificationShortLookView", "SHOP, now, Order 9 is ready"]),
                json!([4, 48, 0, 72, 73, 270, 18, "NotificationTitle", "Order 9 is ready"]),
            ];
            Answer::Json(screen(SPRINGBOARD, banner))
        }
        "snapshot" => {
            let mut app = screen("com.example.shop", vec![json!([2, 9, 0, 20, 300, 360, 40, "open-browser", "Open browser"])]);
            let browser = vec![json!([2, 9, 0, 16, 62, 44, 44, "Close", "Done"]), json!([2, 9, 0, 26, 400, 341, 44, "URL", "Address"])];
            app["over"] = screen("com.apple.SafariViewService", browser);
            Answer::Json(app)
        }
        _ => Answer::Json(Value::Null),
    });
    let shown = runner.session().snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    let node = |label: &str| shown.nodes.iter().find(|node| node.label.as_deref() == Some(label)).unwrap_or_else(|| panic!("no {label}"));
    let title = node("Order 9 is ready");
    assert!(title.hittable && title.bundle_id.as_deref() == Some(SPRINGBOARD));
    assert_eq!((node("Done").hittable, node("Address").hittable), (false, true), "the banner takes the touches where it is");
}

#[test]
fn an_alert_that_took_the_place_of_the_one_that_was_read_is_not_answered() {
    let runner = Runner::start(|_, count| {
        let message = if count == 0 { "Save the file?" } else { "Delete the file?" };
        let rows = vec![
            json!([2, 7, 0, 60, 300, 280, 180, "", "Shop"]),
            json!([3, 48, 0, 70, 340, 260, 40, "", message]),
            json!([3, 9, 0, 70, 430, 120, 40, "", "OK"]),
        ];
        Answer::Json(screen("com.example.shop", rows))
    });
    let failure = runner.session().alert(AlertAction::Accept, &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotFound, false));
    assert!(!runner.ops().contains(&"tap".into()));
}

#[test]
fn the_screen_behind_a_popover_is_read_a_second_time_with_all_that_voiceover_does_not_get() {
    let runner = Runner::start(|request, _| {
        let behind = [json!([2, 1, 0, 0, 0, 400, 800]), json!([3, 48, 0, 20, 100, 300, 20, "date", "date: 2026-01-20"])];
        let popover = [
            json!([2, 1, 0, 0, 0, 400, 800]),
            json!([3, 1, 0, 20, 300, 350, 330]),
            json!([4, 9, 0, 100, 400, 40, 40, "", "20"]),
            json!([3, 9, 0, 0, 0, 400, 800, "PopoverDismissRegion", "dismiss popup"]),
        ];
        let rows = if request["behind"] == true { [behind.as_slice(), &popover].concat() } else { popover.to_vec() };
        Answer::Json(screen("com.example.shop", rows))
    });
    let shown = runner.session().snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    let date = shown.nodes.iter().find(|node| node.identifier.as_deref() == Some("date")).expect("the text beside the popover");
    assert!(!date.hittable && !date.invisible);
    // The read of SpringBoard that follows looks for the banner of a notification, which no popover hides.
    let reads = [
        json!({ "op": "snapshot", "opened": null }),
        json!({ "op": "snapshot", "opened": null, "behind": true }),
        json!({ "op": "snapshot", "app": "com.apple.springboard" }),
    ];
    assert_eq!(runner.requests(), reads);
}

#[test]
fn an_app_that_gives_no_tree_yet_is_read_again() {
    let runner = Runner::start(|_, count| match count {
        0 => Answer::Fail("the accessibility snapshot came back empty"),
        _ => Answer::Json(screen("com.example.shop", vec![json!([2, 9, 0, 20, 100, 360, 40, "", "Buy"])])),
    });
    let shown = runner.session().snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert_eq!(shown.nodes.last().and_then(|node| node.label.as_deref()), Some("Buy"));
    // The read of SpringBoard that follows looks for the banner of a notification.
    let read = json!({ "op": "snapshot", "opened": null });
    assert_eq!(runner.requests(), [read.clone(), read, json!({ "op": "snapshot", "app": "com.apple.springboard" })]);
}

#[test]
fn a_system_alert_whose_underlying_app_was_not_read_is_marked_truncated() {
    let runner = Runner::start(|request, _| match request["op"].as_str().unwrap() {
        "foreground_app" => Answer::Json(json!({ "bundleId": "com.apple.springboard", "pid": 1 })),
        _ => {
            let alert = vec![json!([2, 7, 0, 60, 300, 280, 180, "", "Allow?"]), json!([3, 9, 0, 70, 430, 120, 40, "", "Allow"])];
            Answer::Json(screen("com.apple.springboard", alert))
        }
    });
    let shown = runner.session().snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert!(shown.truncated);
    assert!(shown.warnings.iter().any(|warning| warning.contains("own elements were not read")));
}
