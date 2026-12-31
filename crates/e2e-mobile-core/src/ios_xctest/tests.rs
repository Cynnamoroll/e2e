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
fn text_that_the_app_gives_the_words_of_the_placeholder_is_filled_and_read_until_the_next_action() {
    const HINT: &str = "(555) 123-4567";
    let row = |text: &str, focused: bool| {
        let shown = match text.len() {
            0 => HINT.to_owned(),
            10 => format!("({}) {}-{}", &text[..3], &text[3..6], &text[6..]),
            _ => text.to_owned(),
        };
        json!([2, 49, if focused { 4 } else { 0 }, 20, 100, 360, 40, "phone", "", shown, HINT])
    };
    for old in ["", "5550000"] {
        let (runner, content) = typing_into(row, old, false, None);
        let mut session = runner.session();
        session.fill(&fill("5551234567"), &call(20_000)).unwrap();
        assert_eq!(*content.lock().unwrap(), "5551234567", "over {old:?}");
        assert_eq!(value_after(&runner, &mut session).0.as_deref(), Some(HINT), "over {old:?}");
        // A tap may clear the field, which shows the same words then.
        session.tap(&TapParams { point: Point { x: 200.0, y: 120.0 }, target: None }, &call(5000)).unwrap();
        assert_eq!(value_after(&runner, &mut session).0, None);
    }
    // A field that takes no key shows the same words, and is empty.
    let runner = Runner::start(move |request, _| match request["op"].as_str().unwrap() {
        "snapshot" => Answer::Json(screen("com.example.shop", vec![row("", true)])),
        _ => Answer::Json(Value::Null),
    });
    let failure = runner.session().fill(&fill("5551234567"), &call(20_000)).unwrap_err();
    assert_eq!(failure.code, DriverErrorCode::ElementNotActionable);
    assert!(failure.message.contains("took none of the text"), "{}", failure.message);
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
                // The caret is at the start of the text, where a backspace takes nothing.
                "type_text" if request["text"].as_str().unwrap().starts_with('\u{8}') => {}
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
    let typed: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "type_text").collect();
    assert_eq!(typed.iter().map(|request| request["text"].as_str().unwrap()).collect::<String>(), "hello");
    assert!(typed.iter().all(|request| request["sensitive"] == json!(true)));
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

/// The last row of a list that ends 10 points into it, as the home list of the benchmark app does on an iPhone 16.
#[test]
fn a_tap_on_a_row_that_an_edge_cuts_off_goes_to_the_part_that_shows() {
    let rows = || {
        vec![json!([2, 46, 0, 0, 100, 400, 700]), json!([3, 9, 0, 0, 790, 400, 44, "about", "About"]), json!([3, 9, 0, 0, 796, 400, 44, "sliver", "Sliver"])]
    };
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(screen("com.example.shop", rows())),
        _ => Answer::Json(Value::Null),
    });
    let target = |identifier: &str, label: &str, y: f64| NodeTarget {
        role: "Button".into(),
        identifier: Some(identifier.into()),
        label: Some(label.into()),
        rect: Rect { x: 0.0, y, width: 400.0, height: 44.0 },
        parent: None,
        secure: false,
        bundle_id: None,
        content: None,
        by_identifier: false,
    };
    let mut session = runner.session();
    session.tap(&TapParams { point: Point { x: 200.0, y: 812.0 }, target: Some(target("about", "About", 790.0)) }, &call(5000)).unwrap();
    assert_eq!(runner.requests().pop().unwrap(), json!({ "op": "tap", "x": 200.0, "y": 795.0 }));
    let sliver = session.tap(&TapParams { point: Point { x: 200.0, y: 818.0 }, target: Some(target("sliver", "Sliver", 796.0)) }, &call(600));
    assert_eq!(sliver.unwrap_err().code, DriverErrorCode::ElementNotActionable, "4 points are too few to aim at");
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

/// Frames like those of the Visibility Edges screen of the benchmark app. A frame cuts its boxes off at 324 points, a pad
/// lies behind it, and a view lies over one box, of which accessibility finds the text, which the runner does not list. The
/// tree reads the same for a box that shows and for one that does not.
#[test]
fn a_tap_goes_where_accessibility_finds_the_node() {
    let rows = || {
        vec![
            json!([2, 1, 0, 0, 144, 400, 320, "miss-pad", "Miss pad"]),
            json!([2, 1, 0, 0, 144, 400, 180]),
            json!([3, 9, 0, 180, 304, 80, 80, "box-quarter", "1/4"]),
            json!([3, 9, 0, 290, 170, 80, 80, "box-under", "under"]),
            json!([3, 9, 0, 20, 364, 80, 80, "box-outside", "outside"]),
            json!([3, 9, 0, 20, 600, 80, 80, "box-nowhere", "nowhere"]),
            json!([3, 1, 0, 280, 160, 100, 100, "cover", "Cover"]),
            json!([2, 48, 0, 12, 500.67, 300, 48, "", "Agree to the Terms and the Privacy Policy."]),
            json!([2, 42, 0, 129.09, 524.67, 99.02, 24, "", "Privacy Policy"]),
        ]
    };
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(screen("com.example.shop", rows())),
        Some("elements_at") => {
            let found = |point: &[Value]| match (point[0].as_f64().unwrap(), point[1].as_f64().unwrap()) {
                (280.0..380.0, 160.0..260.0) => json!([48, 310, 200, 40, 16, "", "Cover"]),
                (180.0..260.0, 304.0..324.0) => json!([9, 180, 304, 80, 80, "box-quarter", "1/4"]),
                (_, 144.0..464.0) => json!([1, 0, 144, 400, 320, "miss-pad", "Miss pad"]),
                (_, 500.0..549.0) => json!([48, 12, 500.67, 300, 48, "", "Agree to the Terms and the Privacy Policy."]),
                _ => Value::Null,
            };
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(found).collect())
        }
        _ => Answer::Json(Value::Null),
    });
    let mut session = runner.session();
    let tap = |identifier: &str, label: &str, x: f64, y: f64| {
        let named = NodeTarget { label: Some(label.into()), ..target("Button", identifier, Rect { x, y, width: 80.0, height: 80.0 }) };
        TapParams { point: Point { x: x + 40.0, y: y + 40.0 }, target: Some(named) }
    };
    session.tap(&tap("box-quarter", "1/4", 180.0, 304.0), &call(5000)).unwrap();
    assert_eq!(runner.requests().pop().unwrap(), json!({ "op": "tap", "x": 220.0, "y": 312.0 }), "the middle of the part that the frame lets show");
    let link =
        NodeTarget { label: Some("Privacy Policy".into()), identifier: None, ..target("Link", "", Rect { x: 129.09, y: 524.67, width: 99.02, height: 24.0 }) };
    session.tap(&TapParams { point: Point { x: 178.6, y: 536.67 }, target: Some(link) }, &call(5000)).unwrap();
    assert_eq!(runner.requests().pop().unwrap(), json!({ "op": "tap", "x": 178.6, "y": 536.67 }), "a link in a text, for which the text is found");
    let under = session.tap(&tap("box-under", "under", 290.0, 170.0), &call(600)).unwrap_err();
    assert_eq!((under.code, under.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert_eq!(under.message, "tap: something covers the element");
    let fill_under = FillParams { target: tap("box-under", "under", 290.0, 170.0).target, ..fill("new") };
    assert_eq!(session.fill(&fill_under, &call(600)).unwrap_err().message, under.message, "a fill is aimed as a tap is");
    let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    let outside = shown.nodes.iter().find(|node| node.identifier.as_deref() == Some("box-outside")).unwrap();
    assert!(outside.invisible && !outside.hittable, "the pad is found where the box would be");
    let hidden: Vec<_> = shown.nodes.iter().filter(|node| node.role == "Button" && node.invisible).filter_map(|node| node.identifier.as_deref()).collect();
    assert_eq!(hidden, ["box-outside"], "a box where nothing is found is under a view that is no element, and shows as far as that tells");
}

/// The runner gives the points of one request two seconds between them, and answers nothing when they run out. Five points
/// found the cover by then, so the 25 that went unanswered do not say that the node is clear.
#[test]
fn points_that_go_unanswered_after_a_cover_was_found_leave_the_node_covered_until_the_next_look() {
    let mut grids = 0;
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => {
            let rows = vec![json!([2, 9, 0, 290, 170, 80, 80, "box-under", "under"]), json!([2, 1, 0, 280, 160, 70, 100, "cover", "Cover"])];
            Answer::Json(screen("com.example.shop", rows))
        }
        Some("elements_at") => {
            let points = request["points"].as_array().unwrap();
            grids += usize::from(points.len() == 50);
            if points.len() == 50 && grids == 1 {
                return Answer::Json(Value::Null);
            }
            let found = |point: &[Value]| match point[0].as_f64().unwrap() {
                ..350.0 => json!([1, 280, 160, 70, 100, "cover", "Cover"]),
                _ => json!([9, 290, 170, 80, 80, "box-under", "under"]),
            };
            Answer::Json(points.chunks(2).map(found).collect())
        }
        _ => Answer::Json(Value::Null),
    });
    let under = NodeTarget { label: Some("under".into()), ..target("Button", "box-under", Rect { x: 290.0, y: 170.0, width: 80.0, height: 80.0 }) };
    runner.session().tap(&TapParams { point: Point { x: 330.0, y: 210.0 }, target: Some(under) }, &call(5000)).unwrap();
    let requests = runner.requests();
    let asked: Vec<usize> =
        requests.iter().filter(|request| request["op"] == "elements_at").map(|request| request["points"].as_array().unwrap().len() / 2).collect();
    assert_eq!(asked, [5, 25, 5, 25], "the second look asks again");
    assert_eq!(requests.last().unwrap(), &json!({ "op": "tap", "x": 362.0, "y": 210.0 }), "the part beside the cover");
}

/// The cover is found at the point of the tap, and a read at a point beside it fails, or is left out for want of a
/// deadline. The answer that did come still says that the node is covered there.
#[test]
fn a_read_that_fails_after_a_cover_was_found_does_not_send_the_tap_to_the_cover() {
    let tapped = |cover_width: f64| {
        let runner = Runner::start(move |request, _| match request["op"].as_str() {
            Some("snapshot") => {
                let rows = vec![json!([2, 9, 0, 290, 170, 80, 80, "box-under", "under"]), json!([2, 1, 0, 280, 160, cover_width, 100, "cover", "Cover"])];
                Answer::Json(screen("com.example.shop", rows))
            }
            Some("elements_at") => {
                let found = |(at, point): (usize, &[Value])| match point[0].as_f64().unwrap() {
                    _ if at % 5 == 1 => json!(false),
                    x if x < 280.0 + cover_width => json!([1, 280, 160, cover_width, 100, "cover", "Cover"]),
                    _ => json!([9, 290, 170, 80, 80, "box-under", "under"]),
                };
                Answer::Json(request["points"].as_array().unwrap().chunks(2).enumerate().map(found).collect())
            }
            _ => Answer::Json(Value::Null),
        });
        let under = NodeTarget { label: Some("under".into()), ..target("Button", "box-under", Rect { x: 290.0, y: 170.0, width: 80.0, height: 80.0 }) };
        let outcome = runner.session().tap(&TapParams { point: Point { x: 330.0, y: 210.0 }, target: Some(under) }, &call(600));
        (outcome.map_err(|failure| failure.message), taps(&runner))
    };
    assert_eq!(tapped(70.0), (Ok(()), vec![(362.0, 210.0)]), "the part beside the cover");
    assert_eq!(tapped(100.0), (Err("tap: something covers the element".to_owned()), vec![]), "the cover is all over it");
}

/// The badge is found on the menu, and the row in it that shows could not be read. Hidden by the one answer, the row would
/// go with the menu.
#[test]
fn a_node_is_hidden_only_once_each_one_that_was_asked_about_has_an_answer() {
    let shows = |row: Value| {
        let runner = Runner::start(move |request, _| match request["op"].as_str() {
            Some("snapshot") => {
                let rows = vec![
                    json!([2, 1, 0, 20, 100, 200, 44]),
                    json!([3, 1, 0, 20, 150, 200, 220, "menu", "Menu"]),
                    json!([4, 9, 0, 20, 150, 200, 44, "row", "Alpha"]),
                    json!([2, 1, 0, 100, 250, 40, 20, "badge", "Badge"]),
                ];
                Answer::Json(screen("com.example.shop", rows))
            }
            Some("elements_at") => Answer::Json(json!([[1, 100, 250, 40, 20, "badge", "Badge"], row.clone()])),
            _ => Answer::Json(Value::Null),
        });
        let shown = runner.session().snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
        let asked = runner.requests().iter().filter(|request| request["op"] == "elements_at").count();
        (asked, shown.nodes[3..5].iter().map(|node| !node.invisible).collect::<Vec<_>>())
    };
    assert_eq!(shows(json!(false)), (1, vec![true, true]));
    assert_eq!(shows(json!([1, 100, 250, 40, 20, "badge", "Badge"])), (1, vec![false, false]), "both have an answer");
}

/// Both questions of the first look found the cover all over the node. A question that goes unanswered after that, for
/// a read that failed or ran out of time, does not say that the cover has gone.
#[test]
fn a_question_that_goes_unanswered_leaves_a_node_under_what_was_found_all_over_it() {
    let mut asked = 0;
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => {
            let rows = vec![json!([2, 9, 0, 290, 170, 80, 80, "box-under", "under"]), json!([2, 1, 0, 280, 160, 100, 100, "cover", "Cover"])];
            Answer::Json(screen("com.example.shop", rows))
        }
        Some("elements_at") => {
            asked += 1;
            if asked > 2 {
                return Answer::Json(Value::Null);
            }
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| json!([1, 280, 160, 100, 100, "cover", "Cover"])).collect())
        }
        _ => Answer::Json(Value::Null),
    });
    let under = NodeTarget { label: Some("under".into()), ..target("Button", "box-under", Rect { x: 290.0, y: 170.0, width: 80.0, height: 80.0 }) };
    let tapped = runner.session().tap(&TapParams { point: Point { x: 330.0, y: 210.0 }, target: Some(under) }, &call(600));
    let requests = runner.requests();
    let sent: Vec<&Value> = requests.iter().filter(|request| request["op"] == "tap").collect();
    assert_eq!((tapped.map_err(|failure| failure.message), sent), (Err("tap: something covers the element".to_owned()), vec![]));
    assert!(requests.iter().filter(|request| request["op"] == "elements_at").count() > 2, "it was asked again");
}

/// A point is asked about as the app has it, which is as the screen has it only while the phone stands upright, and the
/// frames of the home screen are turned once read. What accessibility would answer there says nothing of the node.
#[test]
fn accessibility_is_asked_about_no_point_on_the_home_screen_or_with_the_phone_on_its_side() {
    let rows = || {
        vec![
            json!([2, 1, 0, 0, 100, 300, 100]),
            json!([3, 9, 0, 20, 300, 80, 80, "box-outside", "outside"]),
            json!([2, 1, 0, 0, 250, 300, 200, "miss-pad", "Miss pad"]),
        ]
    };
    let read = |app: &'static str, orientation: u8| {
        let runner = Runner::start(move |request, _| match request["op"].as_str() {
            Some("snapshot") => {
                let mut read = screen(app, rows());
                read["orientation"] = json!(orientation);
                Answer::Json(read)
            }
            Some("foreground_app") => Answer::Json(json!({ "bundleId": app, "pid": 1 })),
            // Where the node lies, the pad on the home screen, and with the phone on its side nothing at all.
            Some("elements_at") if orientation == 1 => {
                Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| json!([1, 0, 250, 300, 200, "miss-pad", "Miss pad"])).collect())
            }
            Some("elements_at") => Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| Value::Null).collect()),
            _ => Answer::Json(Value::Null),
        });
        let mut session = runner.session();
        let shown = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
        let outside = shown.nodes.iter().find(|node| node.identifier.as_deref() == Some("box-outside")).unwrap().clone();
        let named = NodeTarget { label: outside.label.clone(), ..target("Button", "box-outside", outside.rect) };
        let tapped = session.tap(&TapParams { point: outside.rect.center(), target: Some(named) }, &call(600)).map_err(|failure| failure.message);
        let asked = runner.requests().iter().filter(|request| request["op"] == "elements_at").count();
        (outside.invisible, tapped, asked)
    };
    assert_eq!(read("com.apple.springboard", 1), (false, Ok(()), 0), "the home screen");
    assert_eq!(read("com.example.shop", 3), (false, Ok(()), 0), "on its side");
    let upright = read("com.example.shop", 1);
    assert!(upright.0 && upright.2 > 0, "upright, the app is asked, and the node that the pad is found on is cut off: {upright:?}");
}

/// A menu opens below the view that holds it, which does not clip, and a badge lies over the middle of the menu. The badge
/// is all that the middle tells of, so each row that accessibility finds where it lies shows. One that the badge is found
/// on does not, and neither does one where the app behind the menu is found. A panel that a view does cut off holds
/// nothing with a name, and stays hidden whole.
#[test]
fn a_node_that_is_found_where_it_lies_shows_in_a_view_that_something_is_found_on() {
    let runner = Runner::start(|request, _| match request["op"].as_str() {
        Some("snapshot") => {
            let rows = vec![
                json!([2, 1, 0, 0, 560, 400, 240, "pad", "Pad"]),
                json!([2, 1, 0, 20, 100, 200, 44]),
                json!([3, 1, 0, 20, 150, 200, 220, "menu", "Menu"]),
                json!([4, 1, 0, 20, 150, 200, 220]),
                json!([4, 9, 0, 20, 150, 200, 44, "row-a", "Alpha"]),
                json!([5, 1, 0, 30, 160, 24, 24]),
                json!([4, 9, 0, 20, 238, 200, 44, "row-b", "Beta"]),
                json!([4, 9, 0, 20, 282, 200, 44, "row-c", "Gamma"]),
                json!([4, 9, 0, 20, 326, 200, 44, "row-d", "Delta"]),
                json!([2, 1, 0, 20, 510, 200, 44]),
                json!([3, 1, 0, 20, 570, 200, 88, "closed", "Closed"]),
                json!([4, 1, 0, 20, 570, 200, 44]),
                json!([2, 1, 0, 100, 250, 40, 20, "badge", "Badge"]),
            ];
            Answer::Json(screen("com.example.shop", rows))
        }
        Some("elements_at") => {
            let found = |point: &[Value]| match point[1].as_f64().unwrap() {
                150.0..194.0 => json!([9, 20, 150, 200, 44, "row-a", "Alpha"]),
                250.0..270.0 => json!([1, 100, 250, 40, 20, "badge", "Badge"]),
                282.0..326.0 => json!([9, 20, 282, 200, 44, "row-c", "Gamma"]),
                326.0..370.0 => json!([2, 0, 0, 400, 800, "", "Shop"]),
                560.0..800.0 => json!([1, 0, 560, 400, 240, "pad", "Pad"]),
                _ => Value::Null,
            };
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(found).collect())
        }
        _ => Answer::Json(Value::Null),
    });
    let shown = runner.session().snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    let read = |from: usize, to: usize| shown.nodes[from..to].iter().map(|node| (!node.invisible, node.hittable)).collect::<Vec<_>>();
    assert_eq!(read(4, 6), [(true, false), (false, false)], "the menu shows and takes no tap, and what has no name in it stays hidden");
    assert_eq!(read(6, 8), [(true, true), (true, true)], "the row that is found, with what it holds");
    assert_eq!(read(8, 11), [(false, false), (true, true), (false, false)], "under the badge, found, and where the app is found");
    assert_eq!(read(12, 14), [(false, false), (false, false)], "nothing of the panel that is cut off shows");
}

/// A node that was found under something once may take no tap for another reason by the time the call runs out.
#[test]
fn a_node_that_was_covered_once_fails_for_what_keeps_it_from_a_tap_at_the_end() {
    let refused_as = |then: Value| {
        let mut asked = false;
        let runner = Runner::start(move |request, _| match request["op"].as_str() {
            Some("snapshot") if asked => Answer::Json(screen("com.example.shop", vec![then.clone()])),
            Some("snapshot") => {
                let rows = vec![json!([2, 9, 0, 290, 170, 80, 80, "box-under", "under"]), json!([2, 1, 0, 280, 160, 100, 100, "cover", "Cover"])];
                Answer::Json(screen("com.example.shop", rows))
            }
            Some("elements_at") => {
                asked = true;
                Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| json!([1, 280, 160, 100, 100, "cover", "Cover"])).collect())
            }
            _ => Answer::Json(Value::Null),
        });
        let under = NodeTarget { label: Some("under".into()), ..target("Button", "box-under", Rect { x: 290.0, y: 170.0, width: 80.0, height: 80.0 }) };
        let failure = runner.session().tap(&TapParams { point: Point { x: 330.0, y: 210.0 }, target: Some(under) }, &call(1000)).unwrap_err();
        assert!(runner.requests().iter().all(|request| request["op"] != "tap"));
        failure.message
    };
    assert_eq!(refused_as(json!([2, 9, 1, 290, 170, 80, 80, "box-under", "under"])), "tap: the element is disabled");
    assert_eq!(refused_as(json!([2, 9, 0, 290, 900, 80, 80, "box-under", "under"])), "tap: the element is off the screen");
}

/// The box of a checkbox is a view without a name. Accessibility finds the checkbox where it is, and nothing under a view
/// that is no element, which is where the checkbox alone is refused.
#[test]
fn a_tap_on_the_box_of_a_checkbox_goes_where_accessibility_finds_the_checkbox() {
    let covered = Arc::new(AtomicBool::new(false));
    let is_covered = covered.clone();
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => {
            Answer::Json(screen("com.example.shop", vec![json!([2, 1, 0, 12, 318, 300, 44, "agree", "Accept the terms"]), json!([3, 1, 0, 12, 328, 24, 24])]))
        }
        Some("elements_at") if is_covered.load(Ordering::SeqCst) => {
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| Value::Null).collect())
        }
        Some("elements_at") => {
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| json!([1, 12, 318, 300, 44, "agree", "Accept the terms"])).collect())
        }
        _ => Answer::Json(Value::Null),
    });
    let checkbox = NodeTargetParent {
        role: "Other".into(),
        identifier: Some("agree".into()),
        label: Some("Accept the terms".into()),
        by_identifier: false,
        content: None,
    };
    let target = NodeTarget { identifier: None, parent: Some(checkbox), ..target("Other", "", Rect { x: 12.0, y: 328.0, width: 24.0, height: 24.0 }) };
    let tap = TapParams { point: Point { x: 24.0, y: 340.0 }, target: Some(target) };
    let mut session = runner.session();
    session.tap(&tap, &call(5000)).unwrap();
    assert_eq!(runner.requests().pop().unwrap(), json!({ "op": "tap", "x": 24.0, "y": 340.0 }));
    covered.store(true, Ordering::SeqCst);
    assert_eq!(session.tap(&tap, &call(600)).unwrap_err().message, "tap: something covers the element");
    assert!(runner.requests().iter().all(|request| request["op"] != "tap"));
}

/// The box is a plain view, which never reads as disabled. A tap on it is for the checkbox, so it waits while the app has
/// the checkbox disabled, and goes out once the app has enabled it.
#[test]
fn a_tap_on_the_box_of_a_checkbox_waits_while_the_checkbox_is_disabled() {
    let disabled = Arc::new(AtomicBool::new(true));
    let is_disabled = disabled.clone();
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => {
            let flags = u8::from(is_disabled.load(Ordering::SeqCst));
            let row = json!([2, 1, flags, 12, 318, 300, 44, "agree", "Accept the terms"]);
            Answer::Json(screen("com.example.shop", vec![row, json!([3, 1, 0, 12, 328, 24, 24])]))
        }
        Some("elements_at") => {
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| json!([1, 12, 318, 300, 44, "agree", "Accept the terms"])).collect())
        }
        _ => Answer::Json(Value::Null),
    });
    let checkbox = NodeTargetParent {
        role: "Other".into(),
        identifier: Some("agree".into()),
        label: Some("Accept the terms".into()),
        by_identifier: false,
        content: None,
    };
    let target = NodeTarget { identifier: None, parent: Some(checkbox), ..target("Other", "", Rect { x: 12.0, y: 328.0, width: 24.0, height: 24.0 }) };
    let tap = TapParams { point: Point { x: 24.0, y: 340.0 }, target: Some(target) };
    let mut session = runner.session();
    let failure = session.tap(&tap, &call(600)).unwrap_err();
    assert_eq!((failure.message.as_str(), failure.delivered), ("tap: the element is disabled", false));
    assert_eq!(taps(&runner), []);
    disabled.store(false, Ordering::SeqCst);
    session.tap(&tap, &call(5000)).unwrap();
    assert_eq!(taps(&runner), [(24.0, 340.0)]);
}

/// A box that was found under something is looked at once more, where one read tells whether it is still as it was. The
/// checkbox that the app has disabled since is not as it was, though its box is.
#[test]
fn a_tap_on_the_box_of_a_checkbox_that_was_disabled_under_a_cover_is_not_sent() {
    let (mut asked, mut disabled) = (false, false);
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        // The first read after the box was asked about has the checkbox disabled.
        Some("snapshot") => {
            disabled = asked;
            let row = json!([2, 1, u8::from(disabled), 12, 318, 300, 44, "agree", "Accept the terms"]);
            Answer::Json(screen("com.example.shop", vec![row, json!([3, 1, 0, 12, 328, 24, 24])]))
        }
        // Nothing is found on the box until then, and the checkbox from then on.
        Some("elements_at") if !disabled => {
            asked = true;
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| Value::Null).collect())
        }
        Some("elements_at") => {
            Answer::Json(request["points"].as_array().unwrap().chunks(2).map(|_| json!([1, 12, 318, 300, 44, "agree", "Accept the terms"])).collect())
        }
        _ => Answer::Json(Value::Null),
    });
    let checkbox = NodeTargetParent {
        role: "Other".into(),
        identifier: Some("agree".into()),
        label: Some("Accept the terms".into()),
        by_identifier: false,
        content: None,
    };
    let target = NodeTarget { identifier: None, parent: Some(checkbox), ..target("Other", "", Rect { x: 12.0, y: 328.0, width: 24.0, height: 24.0 }) };
    let tap = TapParams { point: Point { x: 24.0, y: 340.0 }, target: Some(target) };
    assert_eq!(runner.session().tap(&tap, &call(600)).unwrap_err().message, "tap: the element is disabled");
    assert_eq!(taps(&runner), []);
}

/// A list on the phone coasts some 250 points after a finger that lifts at speed, which is how a step of
/// `scrollUntilVisible` went past a row.
#[test]
fn a_swipe_as_long_as_a_step_through_a_list_slows_to_a_stop() {
    let runner = Runner::start(|_, _| Answer::Json(Value::Null));
    let mut session = runner.session();
    let swipe = |duration_ms| SwipeParams { from: Point { x: 200.0, y: 600.0 }, to: Point { x: 200.0, y: 160.0 }, duration_ms };
    session.swipe(&swipe(800), &call(5000)).unwrap();
    assert_eq!(runner.requests().pop().unwrap()["slows"], true, "a step");
    session.swipe(&swipe(300), &call(5000)).unwrap();
    assert_eq!(runner.requests().pop().unwrap()["slows"], false, "a fling");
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

fn card() -> TapParams {
    let rect = Rect { x: 20.0, y: 100.0, width: 360.0, height: 60.0 };
    TapParams { point: rect.center(), target: Some(NodeTarget { label: Some("Card".into()), ..target("Button", "card", rect) }) }
}

/// Where the taps so far went.
fn taps(runner: &Runner) -> Vec<(f64, f64)> {
    let sent = runner.requests().into_iter().filter(|request| request["op"] == "tap");
    sent.map(|tap| (tap["x"].as_f64().unwrap(), tap["y"].as_f64().unwrap())).collect()
}

/// A card that drifts out of its scroller is tapped on the part of it that still shows there, moved as the card has moved
/// since it was read. Its center has left the scroller by then, and something else lies there.
#[test]
fn a_node_that_never_stops_is_tapped_on_the_part_of_it_that_its_scroller_shows() {
    let began = Instant::now();
    let runner = Runner::start(move |request, _| {
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        // It goes left by 20 points a second, from where its center is 10 points inside the scroller.
        let x = 60.0 - 20.0 * began.elapsed().as_secs_f64();
        Answer::Json(screen("com.example.shop", vec![json!([2, 46, 0, 100, 100, 300, 300]), json!([3, 9, 0, x, 200, 100, 60, "card", "Card"])]))
    });
    runner.session().tap(&card(), &call(4000)).unwrap();
    let taps = taps(&runner);
    assert!(matches!(taps[..], [(x, y)] if (100.0..140.0).contains(&x) && y == 230.0), "{taps:?}");
}

/// Whether a touch stays on a node that never stops is reckoned from where the touch goes. Here that is the 12 points at
/// its bottom that its scroller shows, which a touch sent 6 points from the edge has left by the time it lands, at 500
/// points a second. Its center would still be on it.
#[test]
fn a_node_that_is_too_fast_for_the_part_of_it_that_shows_is_not_met_on_its_way() {
    let began = Instant::now();
    let runner = Runner::start(move |request, _| {
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        let y = 500.0 * began.elapsed().as_secs_f64();
        Answer::Json(screen("com.example.shop", vec![json!([2, 46, 0, 0, y + 48.0, 400, 800]), json!([3, 9, 0, 20, y, 360, 60, "card", "Card"])]))
    });
    let failure = runner.session().tap(&card(), &call(1400)).unwrap_err();
    assert!(failure.message.ends_with("the element never stopped moving"), "{}", failure.message);
    assert_eq!(taps(&runner), []);
}

/// A card that glides down by 100 points a second for `glides`, in a scroller that ends half a point below its center, and
/// is as `later` says from then on: its flags, and whether its scroller still ends there.
fn card_above_the_end_of_its_scroller(glides: Duration, later: (u32, bool)) -> Runner {
    let began = Instant::now();
    Runner::start(move |request, _| {
        if request["op"] != "snapshot" {
            return Answer::Json(Value::Null);
        }
        let is_later = began.elapsed() >= glides;
        let y = 100.0 + 100.0 * began.elapsed().min(glides).as_secs_f64();
        let (flags, ends) = if is_later { later } else { (0, true) };
        let bottom = if ends { y + 30.5 } else { 800.0 };
        Answer::Json(screen("com.example.shop", vec![json!([2, 46, 0, 0, 0, 400, bottom]), json!([3, 9, flags, 20, y, 360, 60, "card", "Card"])]))
    })
}

/// A read says of a node whether its scroller shows the point that a tap on it goes to. One that never stops is touched
/// ahead of that, where the scroller has ended and something else takes the tap. So it is read again, and is a covered
/// element when the time runs out.
#[test]
fn a_node_that_never_stops_takes_no_tap_where_its_scroller_has_ended_ahead_of_it() {
    let runner = card_above_the_end_of_its_scroller(Duration::from_secs(60), (0, true));
    let failure = runner.session().tap(&card(), &call(2500)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert!(failure.message.contains("something covers the element"), "{}", failure.message);
    assert_eq!(taps(&runner), []);
    // The scroller ends at the bottom of the screen once the card has glided for a second and a half.
    let runner = card_above_the_end_of_its_scroller(Duration::from_millis(1500), (0, false));
    runner.session().tap(&card(), &call(5000)).unwrap();
    let taps = taps(&runner);
    assert!(matches!(taps[..], [(200.0, y)] if (270.0..290.0).contains(&y)), "nothing is over it where it stopped: {taps:?}");
}

/// What was over a node where it was heading is why it took no tap only while it is still on its way. One that the app has
/// disabled since took none because it is disabled.
#[test]
fn a_node_that_was_covered_ahead_and_is_disabled_since_took_no_tap_for_being_disabled() {
    let runner = card_above_the_end_of_its_scroller(Duration::from_millis(1600), (1, true));
    let failure = runner.session().tap(&card(), &call(2200)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
    assert!(failure.message.ends_with("the element is disabled"), "{}", failure.message);
    assert_eq!(taps(&runner), []);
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
    assert_eq!(typed, [json!("\u{8}\u{8}\u{8}"), json!("1"), json!("2"), json!("3"), json!("4")]);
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
    // The screen is lost at its second look, or at the first one after something went to it.
    let lost = |touched: bool| {
        let (mut looks, mut sent) = (0, false);
        let runner = Runner::start(move |request, _| {
            if request["op"] != "snapshot" {
                sent = true;
                return Answer::Json(Value::Null);
            }
            looks += 1;
            let lost = if touched { std::mem::take(&mut sent) } else { looks == 2 };
            if lost { Answer::Refuse("ENGINE_FAILURE", false) } else { Answer::Json(screen("com.example.shop", vec![field(&"x".repeat(300), true)])) }
        });
        let failure = runner.session().fill(&fill("new"), &call(10_000)).unwrap_err();
        (failure.delivered, runner.ops().iter().any(|op| op != "snapshot"))
    };
    assert_eq!([lost(false), lost(true)], [(false, false), (true, true)]);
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
    let sent: Vec<String> = runner.ops().into_iter().filter(|op| op != "snapshot").collect();
    assert_eq!(sent, ["multi_tap", "type_text"]);
}

/// What a keyboard does once it has typed a first character, or what the app makes of the text.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Stays,
    /// The app closes it and takes the focus from the field, and has a button where the key for b was.
    Leaves,
    /// Its two letters change places.
    Moves,
    /// It shows its capitals for one more look after it typed one, as an iPhone does for a moment.
    Lingers,
    /// It corrects as iOS does: a space after `ab` makes `ba` of it and one after `a` makes `A` of it, and `ab` at the end
    /// of the text has `ba` selected above the keys, which is what the field gets when it loses the focus. It offers no
    /// word before one is typed, which is not what iOS does.
    Corrects,
    /// The same, with a word above the keys from the start, as iOS has where it corrects.
    Offers,
    /// The app shows its text in capitals.
    Shouts,
    /// The app puts a dash between the characters of its text.
    Dashes,
    /// It writes marks its own way, as iOS does: a typographic quote for the straight one, which is beside its digits, and
    /// a full stop and a space for two spaces.
    Rewrites,
    /// It leaves for the runner's keys while the field keeps the focus, and is back six looks after the last of them, as
    /// the keyboard of an iPhone is.
    Returns,
}

fn keyboard_under_a_field() -> (Runner, Arc<Mutex<String>>) {
    keyboard_over("", Then::Stays)
}

/// A field that holds `old` and has the focus, over a keyboard of two letters, a digit behind the key for more, and the
/// keys that do something else. The runner taps a key that is where the request says, and that key types what it shows.
/// Four taps on the field select all it holds, and the runner's own keys type whatever they are.
fn keyboard_over(old: &str, then: Then) -> (Runner, Arc<Mutex<String>>) {
    let content = Arc::new(Mutex::new(old.to_owned()));
    let shared = Arc::clone(&content);
    // The keyboard starts with capitals in a field that is empty.
    let (mut capitals, mut digits, mut selected, mut typed, mut lowers) = (old.is_empty(), false, false, false, false);
    // How many looks ago the runner typed its last key, while the keyboard is away for it.
    let mut away: Option<usize> = None;
    let runner = Runner::start(move |request, _| {
        let mut text = shared.lock().unwrap();
        if request["op"] == "snapshot" {
            away = away.map(|looks| looks + 1).filter(|looks| *looks < 6);
        }
        let key = |at: usize, kind: u32, label: &str, identifier: &str| json!([3, kind, 0, 40 * at, 600, 30, 40, identifier, label]);
        let (a, b) = if typed && then == Then::Moves { (1, 0) } else { (0, 1) };
        let mut keys = match (digits, capitals) {
            (true, _) => vec![key(0, 20, "1", ""), key(1, 20, "@", ""), key(3, 20, "letters", "more")],
            (false, true) => vec![key(a, 20, "A", ""), key(b, 20, "B", ""), key(2, 9, "shift", "shift"), key(3, 20, "numbers", "more")],
            (false, false) => vec![key(a, 20, "a", ""), key(b, 20, "b", ""), key(2, 9, "shift", "shift"), key(3, 20, "numbers", "more")],
        };
        keys.extend((digits && then == Then::Rewrites).then(|| key(2, 20, "'", "")));
        keys.extend([key(4, 20, "space", "space"), key(5, 20, "delete", "delete"), key(6, 9, "go", "Return")]);
        let up = (!typed || then != Then::Leaves) && away.is_none();
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                let shown = match then {
                    Then::Shouts => text.to_uppercase(),
                    Then::Dashes => text.chars().map(String::from).collect::<Vec<_>>().join("-"),
                    _ => text.clone(),
                };
                let mut rows = vec![field(if shown.is_empty() { "you@example.com" } else { &shown }, up || away.is_some())];
                if up {
                    rows.push(json!([1, 19, 0, 0, 500, 400, 300, "", ""]));
                    let word = text.rsplit(' ').next().unwrap_or_default();
                    let offer = |at: usize, flags: u32, label: &str| json!([3, 9, flags, 130 * at, 520, 120, 40, "", label]);
                    if matches!(then, Then::Corrects | Then::Offers) && !word.is_empty() {
                        // iOS has no word for a number, and leaves the button with nothing on it.
                        let quoted = format!("\u{201c}{word}\u{201d}");
                        rows.push(offer(0, 0, if word.chars().all(|digit| digit.is_ascii_digit()) { "" } else { &quoted }));
                        rows.extend((word == "ab").then(|| offer(1, 2, "ba")));
                    } else if then == Then::Offers {
                        rows.push(offer(0, 0, "The"));
                    }
                    rows.extend(keys);
                } else {
                    rows.push(json!([2, 9, 0, 40, 600, 30, 40, "delete-account", "Delete account"]));
                }
                capitals &= !std::mem::take(&mut lowers);
                return Answer::Json(screen("com.example.shop", rows));
            }
            "tap_key" => {
                let has = |named: &Value| {
                    let x = named["x"].as_f64().unwrap();
                    let there = keys.iter().find(|key| (key[3].as_f64().unwrap()..key[3].as_f64().unwrap() + 30.0).contains(&x));
                    there.filter(|key| up && key[8] == named["label"] && key[7] == named["identifier"])
                };
                let Some(hit) = has(request).filter(|_| request.get("among").is_none_or(|among| has(among).is_some())) else {
                    return Answer::Json(json!(false));
                };
                if std::mem::take(&mut selected) {
                    text.clear();
                }
                match hit[8].as_str().unwrap() {
                    "shift" => capitals = !capitals,
                    "numbers" | "letters" => digits = !digits,
                    "space" => {
                        let word = text.rsplit(' ').next().unwrap_or_default();
                        let corrected =
                            [("ab", "ba"), ("a", "A")].into_iter().find(|(typed, _)| matches!(then, Then::Corrects | Then::Offers) && word == *typed);
                        if let Some((typed, better)) = corrected {
                            let kept = text.len() - typed.len();
                            text.replace_range(kept.., better);
                        }
                        if then == Then::Rewrites && text.ends_with(' ') {
                            text.pop();
                            text.push('.');
                        }
                        text.push(' ');
                    }
                    "delete" => drop(text.pop()),
                    "go" => text.push('\n'),
                    "'" => text.push('\u{2019}'),
                    shown => {
                        text.push_str(shown);
                        lowers = capitals && !digits && then == Then::Lingers;
                        capitals &= digits || lowers;
                        typed = true;
                    }
                }
                return Answer::Json(json!(true));
            }
            "tap" => text.push_str(" and a tap on the app"),
            "multi_tap" => selected = true,
            "type_text" => {
                away = (then == Then::Returns).then_some(0);
                for typed in request["text"].as_str().unwrap().chars() {
                    if typed == '\u{8}' {
                        text.pop();
                    } else {
                        text.push(typed);
                    }
                }
            }
            "screenshot" => return Answer::Bytes(include_bytes!("../frames/half.jpg").to_vec()),
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    (runner, content)
}

#[test]
fn the_first_key_waits_until_a_keyboard_that_only_just_showed_holds_still() {
    let (runner, content) = keyboard_under_a_field();
    let mut session = runner.session();
    let typing = |text: &str| TypeParams { text: text.into(), sensitive: false, key_delay_ms: None };
    session.type_text(&typing("a"), &call(20_000)).unwrap();
    let ops = runner.ops();
    let first = |op: &str| ops.iter().position(|sent| sent == op).unwrap();
    // Two pictures that are the same say so.
    assert!(first("screenshot") < first("tap_key") && ops.iter().filter(|op| *op == "screenshot").count() >= 2, "{ops:?}");
    session.type_text(&typing("b"), &call(20_000)).unwrap();
    assert!(!runner.ops().contains(&"screenshot".to_owned()), "a keyboard that held still is not watched again");
    assert_eq!(*content.lock().unwrap(), "ab");
}

#[test]
fn text_is_typed_with_the_keys_on_the_screen_and_the_runner_types_what_they_lack() {
    let (runner, content) = keyboard_under_a_field();
    let mut session = runner.session();
    // The keyboard starts with capitals, as it does in a field that is empty.
    session.type_text(&TypeParams { text: "ab Ba1@a 21".into(), sensitive: false, key_delay_ms: None }, &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "ab Ba1@a 21");
    let typed: Vec<String> =
        runner.requests().iter().filter(|request| request["op"] == "type_text").map(|request| request["text"].as_str().unwrap().to_owned()).collect();
    // This keyboard has no key for `2`. The runner's first key goes alone, for a keyboard that leaves at it.
    assert_eq!(typed, ["2", "1"]);
    session.press_key(&PressKeyParams { key: Key::Backspace }, &call(5000)).unwrap();
    session.press_key(&PressKeyParams { key: Key::Enter }, &call(5000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "ab Ba1@a 2\n");
    assert_eq!(runner.ops().iter().filter(|op| *op != "snapshot" && *op != "tap_key").count(), 0);
}

#[test]
fn a_key_is_tapped_only_while_the_keyboard_has_it_where_it_was_read() {
    let typing = |text: &str| TypeParams { text: text.into(), sensitive: false, key_delay_ms: None };
    let (runner, content) = keyboard_over("", Then::Leaves);
    let failure = runner.session().type_text(&typing("ab"), &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(failure.message.contains("after 1 of 2 characters"), "{}", failure.message);
    // The button that the app has where the key was got no tap.
    assert_eq!(*content.lock().unwrap(), "a");
    assert!(!runner.ops().contains(&"type_text".into()));

    let (runner, content) = keyboard_over("", Then::Moves);
    runner.session().type_text(&typing("abab"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "abab");
    let refused = runner.requests().iter().filter(|request| request["op"] == "tap_key" && request["label"] == "b" && request["x"] == 55.0).count();
    assert_eq!(refused, 1, "the keys are read again after the one that was not there, and not before every key");
}

#[test]
fn a_key_that_shows_other_keys_is_tapped_only_while_the_keys_are_the_ones_that_were_read() {
    // The look after the capital still has the capitals, and asks for shift to get to `b`. By the time of that tap the
    // keyboard has lowered its letters, and shift would raise them again.
    let (runner, content) = keyboard_over("", Then::Lingers);
    runner.session().type_text(&TypeParams { text: "Ab".into(), sensitive: false, key_delay_ms: None }, &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "Ab");
    let keys: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] != "snapshot" && request["op"] != "screenshot").collect();
    let sent: Vec<(&str, &str)> = keys.iter().map(|key| (key["op"].as_str().unwrap(), key["label"].as_str().unwrap_or_default())).collect();
    assert_eq!(sent, [("tap_key", "A"), ("tap_key", "shift"), ("tap_key", "b")]);
    assert_eq!(keys[1]["among"]["label"], "A");
}

/// What the runner's own keys typed, and how many times the key for `b` was tapped on the screen.
fn typed_by(runner: &Runner) -> (String, usize) {
    let requests = runner.requests();
    let by_runner = requests.iter().filter(|request| request["op"] == "type_text").map(|request| request["text"].as_str().unwrap()).collect();
    (
        by_runner,
        requests.iter().filter(|request| request["op"] == "tap_key" && request["label"].as_str().is_some_and(|label| label.eq_ignore_ascii_case("b"))).count(),
    )
}

#[test]
fn a_text_with_a_letter_goes_to_the_runner_where_the_keyboard_offers_words() {
    let typing = |text: &str| TypeParams { text: text.into(), sensitive: false, key_delay_ms: None };
    // iOS would make `ba b` of this on the keys of the screen. Nothing is typed twice, and typed text needs no look after.
    let (runner, content) = keyboard_over("", Then::Offers);
    runner.session().fill(&fill("ab b"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("ab b", ("ab b".to_owned(), 0)));
    let (runner, content) = keyboard_over("", Then::Offers);
    runner.session().type_text(&typing("ab b"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("ab b", ("ab b".to_owned(), 0)));

    // A number has nothing in it to correct, and stays on the keys that leave the keyboard where it is.
    let (runner, content) = keyboard_over("", Then::Offers);
    runner.session().type_text(&typing("1 1"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner).0.as_str()), ("1 1", ""));

    // Behind a number iOS offers no word, which is no sign that it corrects none of what follows.
    let (runner, content) = keyboard_over("11", Then::Offers);
    runner.session().fill(&fill("ab b"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner).1), ("ab b", 0));
}

#[test]
fn a_text_that_ios_corrected_is_typed_once_more_by_the_keys_that_it_leaves_alone() {
    // A capital that iOS gave a word reads like the form an app gives its text, and is not what was typed.
    let (runner, content) = keyboard_over("", Then::Corrects);
    runner.session().fill(&fill("a b"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "a b");
    assert_eq!(typed_by(&runner), ("a b".to_owned(), 1));

    // A word that iOS replaced is not typed again with the keys that got it replaced.
    let (runner, content) = keyboard_over("", Then::Corrects);
    runner.session().fill(&fill("ab b"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "ab b");
    assert_eq!(typed_by(&runner), ("ab b".to_owned(), 2));

    // A word at the end that iOS has another one ready for is replaced once the field loses the focus.
    let (runner, content) = keyboard_over("", Then::Corrects);
    runner.session().fill(&fill("b ab"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "b ab");
    assert_eq!(typed_by(&runner), ("b ab".to_owned(), 2));

    // Words that iOS leaves as they are stay where the keys of the screen put them.
    let (runner, content) = keyboard_over("", Then::Corrects);
    runner.session().fill(&fill("b ba"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("b ba", (String::new(), 2)));

    // Old text that four taps selected leaves the text to the keys of the screen, and the runner all the same once iOS
    // replaced a word of it.
    let (runner, content) = keyboard_over("ab ab ", Then::Corrects);
    runner.session().fill(&fill("ab b"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("ab b", ("ab b".to_owned(), 2)));
}

#[test]
fn a_form_that_an_app_gives_its_text_is_typed_once_more_only_where_ios_could_have_corrected_it() {
    // Capitals may be the app's or a correction, and the runner's keys tell: the app shows the same again.
    let (runner, content) = keyboard_over("", Then::Shouts);
    runner.session().fill(&fill("ab"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("ab", ("ab".to_owned(), 1)));

    // Digits have nothing in them to correct, so the dashes are the app's.
    let (runner, content) = keyboard_over("", Then::Dashes);
    runner.session().fill(&fill("11"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner).0.as_str()), ("11", ""));
}

#[test]
fn the_words_of_the_placeholder_that_an_app_makes_of_its_text_are_not_typed_once_more() {
    // The app shows its text in capitals, which are the words of the placeholder for this one. The field was seen to take
    // the first key, and no word is offered above the keys.
    let content = Arc::new(Mutex::new(String::new()));
    let shared = Arc::clone(&content);
    let runner = Runner::start(move |request, _| {
        let mut text = shared.lock().unwrap();
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                let shown = if text.is_empty() { "AB".to_owned() } else { text.to_uppercase() };
                let key = |at: usize, label: &str, identifier: &str| json!([3, 20, 0, 40 * at, 700, 30, 40, identifier, label]);
                let rows = vec![
                    json!([2, 49, 4, 20, 100, 360, 40, "code", "", shown, "AB"]),
                    json!([1, 19, 0, 0, 500, 400, 300, "", ""]),
                    key(0, "a", ""),
                    key(1, "b", ""),
                    key(5, "delete", "delete"),
                ];
                return Answer::Json(screen("com.example.shop", rows));
            }
            "tap_key" => {
                match request["label"].as_str().unwrap() {
                    "delete" => drop(text.pop()),
                    shown => text.push_str(shown),
                }
                return Answer::Json(json!(true));
            }
            "type_text" => {
                for typed in request["text"].as_str().unwrap().chars() {
                    if typed == '\u{8}' {
                        text.pop();
                    } else {
                        text.push(typed);
                    }
                }
            }
            "screenshot" => return Answer::Bytes(include_bytes!("../frames/half.jpg").to_vec()),
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    runner.session().fill(&fill("ab"), &call(20_000)).unwrap();
    let sent: Vec<String> = runner.ops().into_iter().filter(|op| op != "snapshot" && op != "screenshot").collect();
    assert_eq!((content.lock().unwrap().as_str(), sent), ("ab", vec!["tap_key".to_owned(), "tap_key".to_owned()]));
}

#[test]
fn marks_that_ios_wrote_its_own_way_are_typed_once_more_by_the_keys_that_it_leaves_alone() {
    // No letter is in these, and what iOS makes of them reads like the text: a typographic quote, and a full stop for the
    // first of two spaces.
    for text in ["1'1", "1  1"] {
        let (runner, content) = keyboard_over("", Then::Rewrites);
        runner.session().fill(&fill(text), &call(20_000)).unwrap();
        assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner).0.as_str()), (text, text));
    }
}

#[test]
fn old_text_under_a_keyboard_on_the_screen_is_selected_and_erased_by_one_key() {
    let (runner, content) = keyboard_over(&"ab".repeat(20), Then::Stays);
    runner.session().fill(&fill("b"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "b");
    let sent: Vec<String> = runner.ops().into_iter().filter(|op| op != "snapshot" && op != "screenshot").collect();
    assert_eq!(sent, ["multi_tap", "tap_key", "tap_key"]);
    // A few characters are as fast to erase one by one, and need no touch on the field.
    let (runner, content) = keyboard_over("abab", Then::Stays);
    runner.session().fill(&fill("b"), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "b");
    assert_eq!(runner.ops().iter().filter(|op| *op == "tap_key").count(), 5);
    // Before a text that the runner types, its backspaces erase: the keyboard leaves for the text anyway.
    let (runner, content) = keyboard_over("ababab", Then::Stays);
    runner.session().fill(&fill(&"ab".repeat(15)), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "ab".repeat(15));
    assert_eq!(runner.ops().iter().filter(|op| *op == "multi_tap" || *op == "tap_key").count(), 0);
}

#[test]
fn a_text_of_more_keys_than_a_few_goes_to_the_runner_from_the_first_key() {
    let typing = |text: &str| TypeParams { text: text.into(), sensitive: false, key_delay_ms: None };
    let taps = |runner: &Runner| runner.ops().iter().filter(|op| *op == "tap_key").count();
    // Twenty keys are tapped, after the shift that lowers the capitals of an empty field.
    let (runner, content) = keyboard_under_a_field();
    runner.session().type_text(&typing(&"ab".repeat(10)), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), taps(&runner), typed_by(&runner).0.as_str()), ("ab".repeat(10).as_str(), 21, ""));

    // One more is for the runner, and so are a hundred: no timeout is too short for those, where the taps took half a minute.
    for keys in [21, 100] {
        let text = "ab".repeat(50)[..keys].to_owned();
        let (runner, content) = keyboard_under_a_field();
        runner.session().type_text(&typing(&text), &call(20_000)).unwrap();
        assert_eq!((content.lock().unwrap().as_str(), taps(&runner)), (text.as_str(), 0));
        let (runner, content) = keyboard_under_a_field();
        runner.session().fill(&fill(&text), &call(20_000)).unwrap();
        assert_eq!((content.lock().unwrap().as_str(), taps(&runner)), (text.as_str(), 0));
    }

    // A few keys that the time left has no room for go the same way.
    let (runner, content) = keyboard_under_a_field();
    runner.session().type_text(&typing("abababab"), &call(3000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), taps(&runner)), ("abababab", 0));

    // So does a text with a character that the keyboard has no key for, all of it.
    let accented = format!("ab \u{e9}{}", "a".repeat(100));
    let (runner, content) = keyboard_under_a_field();
    runner.session().type_text(&typing(&accented), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), taps(&runner)), (accented.as_str(), 0));
}

#[test]
fn a_secret_stays_on_the_keys_of_the_screen_as_long_as_the_time_left_has_room_for_it() {
    let secret = |text: &str| FillParams { sensitive: true, ..fill(text) };
    // Each key has its look at the focus before it, whichever keys type it, and those of the screen leave the keyboard up.
    // So a secret is not held to a few keys: these are thirty, and the runner types none of them.
    let (runner, content) = keyboard_under_a_field();
    runner.session().fill(&secret(&"ab".repeat(15)), &call(30_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("ab".repeat(15).as_str(), (String::new(), 15)));

    // The looks take time too. Ten keys fit five seconds as taps alone, and not with a look before each.
    let (runner, content) = keyboard_under_a_field();
    runner.session().fill(&secret("ababababab"), &call(5500)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("ababababab", ("ababababab".to_owned(), 0)));
}

#[test]
fn the_keys_of_a_secret_are_tapped_as_ones_that_a_recording_marks_no_finger_on() {
    let flags = |runner: &Runner| -> Vec<Value> {
        runner.requests().into_iter().filter(|request| request["op"] == "tap_key").map(|request| request["sensitive"].clone()).collect()
    };
    // A recording marks where a finger went, and the marks on the keys of a password spell it. Shift is one of them.
    let (runner, _) = keyboard_under_a_field();
    runner.session().fill(&FillParams { sensitive: true, ..fill("abab") }, &call(30_000)).unwrap();
    assert_eq!(flags(&runner), vec![json!(true); 5]);
    let (runner, _) = keyboard_under_a_field();
    runner.session().fill(&fill("abab"), &call(30_000)).unwrap();
    assert_eq!(flags(&runner), vec![json!(false); 5]);
}

#[test]
fn a_secret_whose_keys_the_runner_cannot_tap_unseen_is_typed_by_the_runner() {
    // An Xcode with no private touch taps through XCTest, which names each tap in the log of the test. Its runner refuses
    // the key of a secret, as it refuses to type one that way.
    let content = Arc::new(Mutex::new(String::new()));
    let shared = Arc::clone(&content);
    let runner = Runner::start(move |request, _| {
        let mut text = shared.lock().unwrap();
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                let key = |at: usize, label: &str| json!([3, 20, 0, 40 * at, 600, 30, 40, "", label]);
                let shown = if text.is_empty() { "you@example.com" } else { text.as_str() };
                let rows = vec![field(shown, true), json!([1, 19, 0, 0, 500, 400, 300, "", ""]), key(0, "a"), key(1, "b")];
                return Answer::Json(screen("com.example.shop", rows));
            }
            "tap_key" if request["sensitive"] != json!(false) => return Answer::Refuse("UNSUPPORTED_CAPABILITY", false),
            "tap_key" => {
                text.push_str(request["label"].as_str().unwrap());
                return Answer::Json(json!(true));
            }
            "type_text" => text.push_str(request["text"].as_str().unwrap()),
            "screenshot" => return Answer::Bytes(include_bytes!("../frames/half.jpg").to_vec()),
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    runner.session().fill(&FillParams { sensitive: true, ..fill("abab") }, &call(30_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner)), ("abab", ("abab".to_owned(), 0)));
}

#[test]
fn the_keys_for_a_text_are_chosen_anew_whatever_typed_the_text_before_it() {
    let typing = |text: &str| TypeParams { text: text.into(), sensitive: false, key_delay_ms: None };
    let long = "ab".repeat(15);
    // The runner types thirty keys, and nothing of the one that comes in the next call.
    let (runner, content) = keyboard_under_a_field();
    let mut session = runner.session();
    session.type_text(&typing(&long), &call(20_000)).unwrap();
    session.type_text(&typing("b"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner).0.as_str()), (format!("{long}b").as_str(), long.as_str()));

    let (runner, content) = keyboard_under_a_field();
    let mut session = runner.session();
    session.fill(&fill(&long), &call(20_000)).unwrap();
    session.fill(&fill("b"), &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), typed_by(&runner).0.as_str()), ("b", long.as_str()));
}

#[test]
fn a_text_that_the_runner_typed_is_in_once_the_keyboard_is_back() {
    // What the test does next would meet a keyboard that is on its way back, over what it taps.
    let (runner, content) = keyboard_over("", Then::Returns);
    let mut session = runner.session();
    session.fill(&fill(&"ab".repeat(15)), &call(20_000)).unwrap();
    let after = session.snapshot(&SnapshotParams { interactive_only: false, for_screenshot: None }, &call(5000)).unwrap();
    assert!(matches!(after.keyboard, KeyboardInfo::Visible { .. }), "{:?}", after.keyboard);
    assert_eq!(*content.lock().unwrap(), "ab".repeat(15));
}

#[test]
fn the_runner_types_what_follows_the_first_part_that_it_typed() {
    // A slow text goes in parts of ten keys. The keyboard has no key for `2`, so the runner types from there on, and the
    // keys of the screen get nothing of the part that follows.
    let (runner, content) = keyboard_under_a_field();
    let slow = TypeParams { text: "ab2 ab ab ab ab".into(), sensitive: false, key_delay_ms: Some(100) };
    runner.session().type_text(&slow, &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "ab2 ab ab ab ab");
    let sent: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "tap_key" || request["op"] == "type_text").collect();
    let first = sent.iter().position(|request| request["op"] == "type_text").unwrap();
    let by_runner: Vec<&str> = sent[first..].iter().map(|request| request["text"].as_str().unwrap_or("a key of the screen")).collect();
    assert_eq!(by_runner.concat(), "2 ab ab ab ab");
}

/// How the field of `keyboard_and_field` is.
#[derive(Clone, Copy, Default)]
struct Shown {
    /// How far down the screen it is. Its keyboard is from 500 down.
    y: u32,
    /// It draws its own text, as a web page does, and four taps select a word of it.
    as_a_page: bool,
    /// It hides its text.
    secure: bool,
    /// How many characters into its text the tap that gives it the focus puts the caret, which is at the end otherwise.
    caret: Option<usize>,
    /// Its keyboard leaves at the runner's first key, takes no other key of that request, and is back four looks after
    /// the runner's last one, as the keyboard of an iPhone is.
    leaves: bool,
    /// The first look after the runner's keys takes longer than four taps have left before the keyboard is back.
    late: bool,
    /// It is 200 points wide from 180 across, in a scroller that ends at 220: its middle is beside the scroller, where
    /// four taps select nothing.
    cut_off: bool,
}

fn keyboard_and_field_at(old: &str, y: u32, as_a_page: bool) -> (Runner, Arc<Mutex<String>>) {
    keyboard_and_field(old, Shown { y, as_a_page, ..Shown::default() })
}

/// A field that holds `old`, and the keyboard that a tap on it brings up over the lower part of the screen: two letters
/// and a delete key. Four taps on the field select its last paragraph, or its last word where it draws its own text.
/// The next key replaces that. Four taps on the keyboard press a key four times. The runner's own keys type whatever
/// they are, a backspace too.
fn keyboard_and_field(old: &str, shown: Shown) -> (Runner, Arc<Mutex<String>>) {
    let Shown { y, as_a_page, secure, caret, leaves, late, cut_off } = shown;
    let content = Arc::new(Mutex::new(old.to_owned()));
    let shared = Arc::clone(&content);
    let (mut selected, mut focused) = (false, false);
    // Where the caret is when it is not at the end, and how many looks ago the runner typed while the keyboard is away.
    let (mut at, mut away): (Option<usize>, Option<usize>) = (None, None);
    let runner = Runner::start(move |request, _| {
        let mut text = shared.lock().unwrap();
        let key = |at: usize, label: &str, identifier: &str| json!([3, 20, 0, 40 * at, 700, 30, 40, identifier, label]);
        let keys = [key(0, "a", ""), key(1, "b", ""), key(5, "delete", "delete")];
        if request["op"] == "snapshot" {
            away = away.map(|looks| looks + 1).filter(|looks| *looks < 4);
            if late && away == Some(1) {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        let up = focused && away.is_none();
        let mut press = |shown: &str, text: &mut String| {
            let place = at.unwrap_or(text.len()).min(text.len());
            if std::mem::take(&mut selected) {
                text.truncate(text.rfind(if as_a_page { ' ' } else { '\n' }).unwrap_or(0));
                text.push_str(Some(shown).filter(|shown| *shown != "delete").unwrap_or_default());
                at = None;
            } else if shown != "delete" {
                text.insert_str(place, shown);
                at = at.map(|at| at + shown.len());
            } else if place > 0 {
                text.remove(place - 1);
                at = at.map(|at| at - 1);
            }
        };
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                let (kind, hint) = if secure { (50, "Password") } else { (49, "you@example.com") };
                let shown = match (text.is_empty(), secure) {
                    (true, _) => hint.to_owned(),
                    (false, true) => "\u{2022}".repeat(text.chars().count()),
                    (false, false) => text.clone(),
                };
                let (x, width) = if cut_off { (180, 200) } else { (20, 360) };
                let mut rows = vec![json!([2, kind, if focused { 4 } else { 0 }, x, y, width, 40, "email", "", shown, hint])];
                if cut_off {
                    rows.insert(0, json!([1, 46, 0, 0, y - 10, 220, 60]));
                }
                if up {
                    rows.push(json!([1, 19, 0, 0, 500, 400, 300, "", ""]));
                    rows.extend(keys);
                }
                return Answer::Json(screen("com.example.shop", rows));
            }
            "tap_key" => {
                let x = request["x"].as_f64().unwrap();
                let hit = keys.iter().find(|key| (key[3].as_f64().unwrap()..key[3].as_f64().unwrap() + 30.0).contains(&x));
                let Some(hit) = hit.filter(|hit| up && hit[8] == request["label"]) else { return Answer::Json(json!(false)) };
                press(hit[8].as_str().unwrap(), &mut text);
                return Answer::Json(json!(true));
            }
            "tap" => {
                at = at.or(caret.filter(|_| !focused));
                focused = true;
            }
            "multi_tap" if up && request["y"].as_f64().unwrap() >= 500.0 => text.push_str("bbbb"),
            "multi_tap" if cut_off && !(180.0..220.0).contains(&request["x"].as_f64().unwrap()) => {}
            "multi_tap" => selected = true,
            "type_text" => {
                for (sent, typed) in request["text"].as_str().unwrap().chars().enumerate() {
                    // The keys that come while the keyboard goes are lost.
                    if leaves && up && sent > 0 {
                        break;
                    }
                    let shown = if typed == '\u{8}' { "delete".to_owned() } else { typed.to_string() };
                    press(&shown, &mut text);
                }
                away = leaves.then_some(0);
            }
            "screenshot" => return Answer::Bytes(include_bytes!("../frames/half.jpg").to_vec()),
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    (runner, content)
}

/// What went to the screen, and how far down it.
fn touches(runner: &Runner) -> Vec<String> {
    let sent = runner.requests().into_iter().filter(|request| request["op"] != "snapshot" && request["op"] != "screenshot");
    sent.map(|request| format!("{} {}", request["op"].as_str().unwrap(), request["y"])).collect()
}

#[test]
fn four_taps_that_select_old_text_never_land_on_the_keyboard() {
    let fill_at = |y: f64| FillParams { point: Point { x: 200.0, y }, ..fill("b") };
    // The keyboard that the first tap brings up covers the field, as in an app that does not move it out from under it.
    // The runner's backspaces erase there, as they did before any key was tapped.
    let (runner, content) = keyboard_and_field_at("hello world", 620, false);
    runner.session().fill(&fill_at(640.0), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "b");
    assert_eq!(touches(&runner), ["tap 640.0", "type_text null", "type_text null"]);

    // A field that the keyboard covers half of is selected in the half above it.
    let (runner, content) = keyboard_and_field_at("hello world", 480, false);
    runner.session().fill(&fill_at(490.0), &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "b");
    assert_eq!(touches(&runner), ["tap 490.0", "multi_tap 490.0", "tap_key 720.0", "tap_key 720.0"]);
}

#[test]
fn four_taps_that_select_old_text_stay_on_the_part_of_the_field_that_its_scroller_shows() {
    let taps = |runner: &Runner| -> Vec<f64> {
        let sent = runner.requests().into_iter().filter(|request| request["op"] == "multi_tap");
        sent.map(|request| request["x"].as_f64().unwrap()).collect()
    };
    // A scroller that ends 40 points into the field cuts its middle off, and what is beside the scroller is there.
    let (runner, content) = keyboard_and_field("hello world", Shown { y: 300, cut_off: true, ..Shown::default() });
    runner.session().fill(&FillParams { point: Point { x: 200.0, y: 320.0 }, ..fill("b") }, &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), taps(&runner)), ("b", vec![200.0]));
    // The same for the taps that go while the keyboard is away, to a field that it covers.
    let (runner, content) = keyboard_and_field("hello world", Shown { y: 620, caret: Some(5), leaves: true, cut_off: true, ..Shown::default() });
    runner.session().fill(&FillParams { point: Point { x: 200.0, y: 640.0 }, ..fill("b") }, &call(20_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), taps(&runner)), ("b", vec![200.0]));
}

#[test]
fn a_password_field_that_its_keyboard_covers_gets_no_four_taps() {
    // The tap that gives it the focus puts the caret inside its text, so the runner's backspaces leave what is behind
    // the caret. Four taps on the field would press a key of the keyboard over it four times.
    let (runner, content) = keyboard_and_field("abcd", Shown { y: 620, secure: true, caret: Some(2), ..Shown::default() });
    let secret = FillParams { point: Point { x: 200.0, y: 640.0 }, sensitive: true, ..fill("ab") };
    let failure = runner.session().fill(&secret, &call(20_000)).unwrap_err();
    assert!(failure.message.contains("could not be emptied"), "{}", failure.message);
    assert_eq!(failure.hint.as_deref(), Some("scroll the field out from under its keyboard first"));
    assert_eq!(*content.lock().unwrap(), "cd");
    assert!(!touches(&runner).iter().any(|touch| touch.starts_with("multi_tap")), "{:?}", touches(&runner));
}

#[test]
fn old_text_under_its_keyboard_that_the_backspaces_left_is_selected_while_the_keyboard_is_away() {
    let fill_at = FillParams { point: Point { x: 200.0, y: 640.0 }, ..fill("b") };
    let selections = |runner: &Runner| touches(runner).into_iter().filter(|touch| touch.starts_with("multi_tap")).collect::<Vec<_>>();
    // The tap that gives the field the focus puts the caret inside its text, and the runner's backspaces take what is
    // before it. An iPhone has put its keyboard away for them, so four taps reach the field then.
    let under = Shown { y: 620, caret: Some(3), ..Shown::default() };
    let (runner, content) = keyboard_and_field("abab ab", Shown { leaves: true, ..under });
    runner.session().fill(&fill_at, &call(30_000)).unwrap();
    assert_eq!((content.lock().unwrap().as_str(), selections(&runner)), ("b", vec!["multi_tap 640.0".to_owned()]));

    // A keyboard that stays gets no taps, and neither does one that is away at a look that came too late for four of
    // them: they would press a key. The fill fails with what is left, and says what is in the way.
    for stays in [under, Shown { leaves: true, late: true, ..under }] {
        let (runner, content) = keyboard_and_field("abab ab", stays);
        let failure = runner.session().fill(&fill_at, &call(30_000)).unwrap_err();
        assert!(failure.message.contains("the field kept the text it had") && failure.delivered, "{}", failure.message);
        assert_eq!(failure.hint.as_deref(), Some("scroll the field out from under its keyboard first"));
        assert_eq!((content.lock().unwrap().as_str(), selections(&runner)), ("b ab", vec![]));
    }
}

#[test]
fn old_text_of_many_paragraphs_is_erased_by_the_runner_at_once() {
    // Four taps select one paragraph, so a list of thirteen lines would take as many selections. The backspaces go out
    // with the text behind them: a few in the same request, more in one of their own, and the first key alone.
    for (paragraphs, requests) in [(6, 2), (13, 3)] {
        let (runner, content) = keyboard_and_field_at(&vec!["a"; paragraphs].join("\n"), 100, false);
        runner.session().fill(&FillParams { point: Point { x: 200.0, y: 120.0 }, ..fill("b") }, &call(20_000)).unwrap();
        assert_eq!(*content.lock().unwrap(), "b");
        assert_eq!(touches(&runner), [vec!["tap 120.0".to_owned()], vec!["type_text null".to_owned(); requests]].concat());
    }
}

#[test]
fn old_text_that_four_taps_select_a_word_of_is_erased_by_the_runner_after_them() {
    // A web page gives four taps a word. Twenty words would take as many selections, which is more than there are.
    let (runner, content) = keyboard_and_field_at(&vec!["ab"; 20].join(" "), 100, true);
    runner.session().fill(&FillParams { point: Point { x: 200.0, y: 120.0 }, ..fill("b") }, &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "b");
    let sent = touches(&runner);
    assert_eq!(sent.iter().filter(|touch| touch.starts_with("multi_tap")).count(), 1);
    // The keyboard has left for the backspaces, so the runner types the text too.
    assert_eq!(sent.last().map(String::as_str), Some("type_text null"));
}

/// A password field that hands the focus to a plain one once it holds `full` characters, over a keyboard that both
/// have: the keys are the same in the same places. Its `c` key takes no tap. The runner's own keys type whatever they
/// are.
fn pin_before_a_name(full: usize) -> (Runner, Arc<Mutex<[String; 2]>>) {
    let fields = Arc::new(Mutex::new([String::new(), String::new()]));
    let shared = Arc::clone(&fields);
    let runner = Runner::start(move |request, _| {
        let mut fields = shared.lock().unwrap();
        let at = |fields: &[String; 2]| usize::from(fields[0].chars().count() >= full);
        let key = |at: usize, label: &str, identifier: &str| json!([3, 20, 0, 40 * at, 700, 30, 40, identifier, label]);
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                let focus = |field: usize| if field == at(&fields) { 4 } else { 0 };
                let rows = vec![
                    json!([2, 50, focus(0), 20, 100, 360, 40, "pin", "", "\u{2022}".repeat(fields[0].chars().count()), "PIN"]),
                    json!([2, 49, focus(1), 20, 160, 360, 40, "name", "", fields[1], "Name"]),
                    json!([1, 19, 0, 0, 500, 400, 300, "", ""]),
                    key(0, "a", ""),
                    key(1, "b", ""),
                    key(2, "c", ""),
                    key(5, "delete", "delete"),
                ];
                return Answer::Json(screen("com.example.shop", rows));
            }
            "tap_key" if request["label"] == "c" => return Answer::Json(json!(false)),
            "tap_key" => {
                let field = at(&fields);
                fields[field].push_str(request["label"].as_str().unwrap());
                return Answer::Json(json!(true));
            }
            "type_text" => {
                for typed in request["text"].as_str().unwrap().chars() {
                    let field = at(&fields);
                    fields[field].push(typed);
                }
            }
            "screenshot" => return Answer::Bytes(include_bytes!("../frames/half.jpg").to_vec()),
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    (runner, fields)
}

#[test]
fn a_secret_stops_at_the_key_before_which_its_field_lost_the_focus() {
    // Each key of the screen is a request of its own, and the field has two of them when it hands the focus on.
    let (runner, fields) = pin_before_a_name(2);
    let secret = FillParams { sensitive: true, ..fill("abab") };
    let failure = runner.session().fill(&secret, &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(failure.message.contains("lost the focus"), "{}", failure.message);
    assert_eq!(*fields.lock().unwrap(), ["ab", ""]);
}

#[test]
fn a_secret_that_the_runner_types_stops_at_the_request_before_which_its_field_lost_the_focus() {
    let typed = |runner: &Runner| runner.requests().iter().filter(|request| request["op"] == "type_text").count();
    // The runner types a text that the keyboard has no key for. Its first key goes alone, for a keyboard that leaves at
    // it, and the field hands the focus on at that key: the rest would go to the field beside it.
    let (runner, fields) = pin_before_a_name(1);
    let failure = runner.session().fill(&FillParams { sensitive: true, ..fill("\u{ef}ab") }, &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(failure.message.contains("lost the focus"), "{}", failure.message);
    assert_eq!((fields.lock().unwrap().clone(), typed(&runner)), (["\u{ef}".to_owned(), String::new()], 1));

    // The same for the runner that takes over from the keys of the screen, at a key that takes no tap.
    let (runner, fields) = pin_before_a_name(2);
    let failure = runner.session().fill(&FillParams { sensitive: true, ..fill("acc") }, &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(failure.message.contains("lost the focus"), "{}", failure.message);
    assert_eq!((fields.lock().unwrap().clone(), typed(&runner)), (["ac".to_owned(), String::new()], 1));
}

#[test]
fn a_secret_that_the_runner_types_goes_one_character_at_a_time() {
    let typed = |runner: &Runner| -> Vec<Value> {
        runner.requests().into_iter().filter(|request| request["op"] == "type_text").map(|request| request["text"].clone()).collect()
    };
    // The field hands the focus on at the second character, which is not the one that goes alone for the keyboard.
    let (runner, fields) = pin_before_a_name(2);
    let filled = runner.session().fill(&FillParams { sensitive: true, ..fill("\u{ef}ab") }, &call(20_000));
    assert_eq!(*fields.lock().unwrap(), ["\u{ef}a", ""]);
    let failure = filled.unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(failure.message.contains("lost the focus"), "{}", failure.message);
    assert_eq!(typed(&runner), ["\u{ef}", "a"]);

    // A field that keeps the focus gets all of it.
    let (runner, fields) = pin_before_a_name(9);
    runner.session().fill(&FillParams { sensitive: true, ..fill("\u{ef}ab") }, &call(20_000)).unwrap();
    assert_eq!((fields.lock().unwrap().clone(), typed(&runner)), (["\u{ef}ab".to_owned(), String::new()], vec![json!("\u{ef}"), json!("a"), json!("b")]));
}

#[test]
fn a_secret_that_lost_a_key_on_the_screen_is_typed_again_by_the_runner() {
    // A password field that drops the second key it gets. A password does not tell which key it lost.
    let content = Arc::new(Mutex::new(String::new()));
    let shared = Arc::clone(&content);
    let mut taken = 0;
    let runner = Runner::start(move |request, _| {
        let mut text = shared.lock().unwrap();
        let key = |at: usize, label: &str, identifier: &str| json!([3, 20, 0, 40 * at, 700, 30, 40, identifier, label]);
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                let shown = if text.is_empty() { "PIN".to_owned() } else { "\u{2022}".repeat(text.chars().count()) };
                let rows = vec![
                    json!([2, 50, 4, 20, 100, 360, 40, "pin", "", shown, "PIN"]),
                    json!([1, 19, 0, 0, 500, 400, 300, "", ""]),
                    key(0, "a", ""),
                    key(1, "b", ""),
                    key(5, "delete", "delete"),
                ];
                return Answer::Json(screen("com.example.shop", rows));
            }
            "tap_key" => {
                taken += 1;
                if taken != 2 {
                    text.push_str(request["label"].as_str().unwrap());
                }
                return Answer::Json(json!(true));
            }
            "type_text" => {
                for typed in request["text"].as_str().unwrap().chars() {
                    if typed == '\u{8}' {
                        text.pop();
                    } else {
                        text.push(typed);
                    }
                }
            }
            "screenshot" => return Answer::Bytes(include_bytes!("../frames/half.jpg").to_vec()),
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    runner.session().fill(&FillParams { sensitive: true, ..fill("abab") }, &call(20_000)).unwrap();
    assert_eq!(*content.lock().unwrap(), "abab");
    let typed: String = typed_by(&runner).0.chars().filter(|typed| *typed != '\u{8}').collect();
    assert_eq!(typed, "abab");
}

#[test]
fn a_failure_of_a_secret_says_nothing_of_its_length() {
    let (runner, _content) = keyboard_over("", Then::Leaves);
    let secret = TypeParams { text: "abab".into(), sensitive: true, key_delay_ms: None };
    let failure = runner.session().type_text(&secret, &call(20_000)).unwrap_err();
    assert_eq!(failure.message, "tap: the app closed the keyboard before all of the text was typed");
    assert!(failure.delivered && !failure.message.chars().any(|char| char.is_ascii_digit()));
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

/// A form in a scroller, with its keyboard when that is up: a field that has the focus, and a button under it.
fn form_with_keyboard(up: bool) -> Value {
    let mut rows = vec![json!([2, 46, 0, 0, 100, 400, 700]), field("jane", true), json!([2, 9, 0, 20, 160, 360, 40, "save", "Save"])];
    if up {
        rows.push(json!([1, 19, 0, 0, 500, 400, 300, "", ""]));
    }
    screen("com.example.shop", rows)
}

#[test]
fn a_keyboard_on_its_way_to_a_field_that_has_the_focus_is_waited_for_and_put_away() {
    for comes in [true, false] {
        let mut up = false;
        let runner = Runner::start(move |request, count| match request["op"].as_str() {
            Some("snapshot") => {
                up |= comes && count == 2;
                Answer::Json(if comes { form_with_keyboard(up) } else { screen("com.example.shop", vec![json!([2, 9, 0, 20, 160, 360, 40, "save", "Save"])]) })
            }
            _ => {
                up = false;
                Answer::Json(Value::Null)
            }
        });
        runner.session().dismiss_keyboard(&call(5000)).unwrap();
        let sent: Vec<String> = runner.ops().into_iter().filter(|op| op != "snapshot").collect();
        assert_eq!(sent, if comes { vec!["toggle_keyboard"] } else { vec![] }, "comes: {comes}");
    }
}

#[test]
fn a_keyboard_that_the_last_tap_or_launch_leads_to_is_waited_for_and_one_that_was_put_away_is_not() {
    // A tap pushes a screen, and a launch shows the first one: its field shows on the fourth look after that, and has the
    // focus and its keyboard on the sixth.
    let pushes = |session: &mut Session| session.tap(&TapParams { point: Point { x: 200.0, y: 180.0 }, target: None }, &call(5000)).unwrap();
    let launches = |session: &mut Session| {
        let app = AppOpenParams { bundle_id: Some("com.example.shop".into()), url: None, relaunch: true, arguments: vec![], environment: Default::default() };
        session.open_app(&app, &call(10_000)).unwrap();
    };
    for launch in [false, true] {
        let (mut looks, mut up) = (0, true);
        let runner = Runner::start(move |request, _| match request["op"].as_str() {
            Some("snapshot") => {
                looks += 1;
                let rows = match looks {
                    ..4 => vec![json!([2, 9, 0, 20, 160 + looks, 360, 40, "open", "Open"])],
                    4..6 => vec![field("", false)],
                    _ => return Answer::Json(form_with_keyboard(up)),
                };
                Answer::Json(screen("com.example.shop", rows))
            }
            Some("foreground_app") => Answer::Json(json!({ "bundleId": "com.example.shop", "pid": 42 })),
            Some("toggle_keyboard") => {
                up = false;
                Answer::Json(Value::Null)
            }
            _ => {
                looks = 0;
                Answer::Json(Value::Null)
            }
        });
        let mut session = runner.session();
        if launch {
            launches(&mut session);
        } else {
            pushes(&mut session);
        }
        session.dismiss_keyboard(&call(5000)).unwrap();
        let dismissed = Instant::now();
        session.dismiss_keyboard(&call(5000)).unwrap();
        assert!(dismissed.elapsed() < Duration::from_millis(400), "a keyboard that was put away brings no other");
        let sent: Vec<String> = runner.ops().into_iter().filter(|op| op != "snapshot" && op != "foreground_app").collect();
        assert_eq!(sent, if launch { vec!["toggle_keyboard"] } else { vec!["tap", "toggle_keyboard"] });
    }
}

#[test]
fn a_short_touch_sideways_on_a_free_part_of_a_scroller_takes_the_keyboard_that_no_key_hides() {
    let mut up = true;
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(form_with_keyboard(up)),
        Some("toggle_keyboard") => Answer::Refuse("UNSUPPORTED_CAPABILITY", false),
        _ => {
            up = false;
            Answer::Json(Value::Null)
        }
    });
    runner.session().dismiss_keyboard(&call(5000)).unwrap();
    let requests = runner.requests();
    let touch = requests.iter().find(|request| request["op"] == "drag").unwrap();
    let [x, y, to_x, to_y] = ["x", "y", "toX", "toY"].map(|key| touch[key].as_f64().unwrap());
    // Under the button, over the keyboard, and to the side by less than a scroll takes.
    assert_eq!(((200.0 < y && y < 476.0), to_y == y, x - to_x), (true, true, 12.0), "{touch}");
    assert_eq!(requests.iter().filter(|request| request["op"] != "snapshot").count(), 2);
}

#[test]
fn a_code_is_typed_a_key_at_a_time_into_boxes_that_hand_the_focus_on() {
    let boxes = Arc::new(Mutex::new(vec![String::new(); 3]));
    let shared = Arc::clone(&boxes);
    // The focus moves on two looks after the key that filled a box, as it does once the app has heard of the key.
    let (mut focus, mut moves) = (0, None);
    let runner = Runner::start(move |request, _| {
        let mut boxes = shared.lock().unwrap();
        match request["op"].as_str().unwrap() {
            "snapshot" => {
                if moves.as_mut().is_some_and(|looks: &mut u32| std::mem::replace(looks, *looks + 1) == 2) {
                    (focus, moves) = (focus + 1, None);
                }
                let row = |at: usize| json!([2, 49, if at == focus { 4 } else { 0 }, 20 + 50 * at, 100, 40, 40, format!("digit-{at}"), "", boxes[at]]);
                return Answer::Json(screen("com.example.shop", (0..3).map(row).collect()));
            }
            // A box holds one character, and takes none while the focus is still on its way out.
            "type_text" if boxes[focus].is_empty() => {
                boxes[focus] = request["text"].as_str().unwrap().chars().take(1).collect();
                moves = Some(0);
            }
            _ => {}
        }
        Answer::Json(Value::Null)
    });
    runner.session().type_text(&TypeParams { text: "428".into(), sensitive: false, key_delay_ms: None }, &call(20_000)).unwrap();
    assert_eq!(*boxes.lock().unwrap(), ["4", "2", "8"]);
    // Two fields of a form that share a line hold more than a character each, and their text goes in one piece.
    let wide = |x: u32, focus: u32, name: &str| json!([2, 49, focus, x, 100, 170, 40, name, "", ""]);
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(screen("com.example.shop", vec![wide(20, 4, "first"), wide(210, 0, "last")])),
        _ => Answer::Json(Value::Null),
    });
    runner.session().type_text(&TypeParams { text: "abc".into(), sensitive: false, key_delay_ms: None }, &call(20_000)).unwrap();
    let typed: Vec<Value> = runner.requests().iter().filter(|request| request["op"] == "type_text").map(|request| request["text"].clone()).collect();
    assert_eq!(typed, ["abc"]);
}

#[test]
fn a_code_stops_at_the_key_of_the_screen_on_which_the_app_closed_the_keyboard() {
    // Three boxes over a keyboard with the digits. The app takes the focus and the keyboard away at the first one.
    let mut closed = false;
    let runner = Runner::start(move |request, _| match request["op"].as_str().unwrap() {
        "snapshot" => {
            let row = |at: usize| {
                let (focus, value) = if at > 0 {
                    (0, "")
                } else if closed {
                    (0, "4")
                } else {
                    (4, "")
                };
                json!([2, 49, focus, 20 + 50 * at, 100, 40, 40, format!("digit-{at}"), "", value])
            };
            let mut rows: Vec<Value> = (0..3).map(row).collect();
            if !closed {
                rows.push(json!([1, 19, 0, 0, 500, 400, 300, "", ""]));
                rows.extend(["4", "2", "8"].iter().enumerate().map(|(at, digit)| json!([3, 20, 0, 40 * at, 700, 30, 40, "", digit])));
            }
            Answer::Json(screen("com.example.shop", rows))
        }
        "tap_key" => {
            closed = true;
            Answer::Json(json!(true))
        }
        "screenshot" => Answer::Bytes(include_bytes!("../frames/half.jpg").to_vec()),
        _ => Answer::Json(Value::Null),
    });
    let failure = runner.session().type_text(&TypeParams { text: "428".into(), sensitive: false, key_delay_ms: None }, &call(20_000)).unwrap_err();
    assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, true));
    assert!(failure.message.contains("closed the keyboard after 1 of 3 characters"), "{}", failure.message);
    // The runner's keys would go to nothing.
    assert_eq!(runner.ops().iter().filter(|op| *op == "type_text").count(), 0);
}

#[test]
fn back_presses_the_button_of_the_innermost_of_two_navigation_bars() {
    let bar = |y: u32, title: &str| [json!([2, 21, 0, 0, y, 400, 44, title, ""]), json!([3, 9, 0, 8, y, 80, 44, "BackButton", "Back"])];
    let runner = Runner::start(move |request, _| match request["op"].as_str() {
        Some("snapshot") => Answer::Json(screen("com.example.shop", [bar(50, "Shop"), bar(94, "Detail")].concat())),
        _ => Answer::Json(Value::Null),
    });
    runner.session().back(&call(5000)).unwrap();
    let taps: Vec<f64> = runner.requests().iter().filter(|request| request["op"] == "tap").map(|request| request["y"].as_f64().unwrap()).collect();
    assert_eq!(taps, [116.0]);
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
        if request["op"] == "elements_at" {
            return Answer::Json(Value::Null);
        }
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
            if request["op"] == "elements_at" {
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
            if request["op"] == "elements_at" {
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
        if request["op"] == "elements_at" {
            return Answer::Json(Value::Null);
        }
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
    let requests = runner.requests();
    let tap = requests.iter().find(|request| request["op"] == "tap").unwrap();
    assert_eq!((tap["x"].as_f64(), tap["y"].as_f64()), (Some(38.0), Some(84.0)));
    assert!(!requests.iter().any(|request| request["op"] == "elements_at"), "what is found on the browser is not in the app's tree");
}

/// The edge of the screen cuts a button of the app off, so its middle is off the screen and a tap goes to the part that
/// shows. That part is under the browser, which fills the screen. With the phone on its side no point is asked about.
#[test]
fn a_node_that_the_screen_cuts_off_takes_no_tap_under_the_browser_that_a_service_draws() {
    const SHOP: &str = "com.example.shop";
    const SERVICE: &str = "com.apple.SafariViewService";
    let sideways = |app: &str, row: Value| {
        let nodes = json!([[0, 2, 0, 0, 0, 800, 400, "", "Shop"], [1, 4, 0, 0, 0, 800, 400], row]);
        json!({ "app": app, "orientation": 3, "scale": 3.0, "screen": [400, 800], "truncated": false, "nodes": nodes })
    };
    let runner = Runner::start(move |request, _| match request["op"].as_str().unwrap() {
        "snapshot" => {
            let mut app = sideways(SHOP, json!([2, 9, 0, 780, 100, 80, 44, "next", "Next"]));
            if request["app"].is_null() {
                app["over"] = sideways(SERVICE, json!([2, 9, 0, 16, 20, 44, 44, "Close", "Done"]));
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
    let next = shown.nodes.iter().find(|node| node.identifier.as_deref() == Some("next")).unwrap();
    let named = NodeTarget { bundle_id: Some(SHOP.into()), label: Some("Next".into()), ..target("Button", "next", next.rect) };
    let tapped = session.tap(&TapParams { point: next.rect.center(), target: Some(named) }, &call(600));
    let sent: Vec<Value> = runner.requests().into_iter().filter(|request| request["op"] == "tap").collect();
    assert_eq!((next.hittable, tapped.map_err(|failure| failure.message), sent), (false, Err("tap: the element is off the screen".to_owned()), vec![]));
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
            "snapshot" => {
                let rows = vec![
                    json!([2, 9, 0, 20, 70, 360, 40, "", "Back"]),
                    json!([2, 9, 0, 20, 300, 360, 40, "", "Buy"]),
                    json!([2, 46, 0, 0, 100, 400, 600]),
                    json!([3, 9, 0, 20, -20, 360, 130, "", "Cut off"]),
                ];
                Answer::Json(screen(SHOP, rows))
            }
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
    assert!(!hittable("Cut off"), "a row that its list cuts off takes a tap on the part that shows, which is under the banner");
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
    let runner = Runner::start(|request, count| {
        if request["op"] == "elements_at" {
            return Answer::Json(Value::Null);
        }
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
