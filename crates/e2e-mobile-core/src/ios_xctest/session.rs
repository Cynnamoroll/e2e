//! One open device behind a runner: every decision about where to tap, when to wait, and what a gesture means is here,
//! and the runner only carries it out.

use super::build::scratch;
use super::client::{Client, Effect, Link, Restart};
use super::keys::{self, Keycap, Press};
use super::protocol::Reply;
use super::tree::{self, Capture, SPRINGBOARD};
use crate::call::Call;
use crate::driver::MobileSession;
use crate::frames::{Thumbnail, wait_until_still};
use crate::ios_tree::{NO_WAY_OUT, NO_WAY_OUT_HINT, alert_button, alert_button_by_place, cancel_button, put_behind, subtree_ends};
use crate::settle::{BOUNDS_GAP, BoundsTracker, Hold, Reach, Seen, covered, in_place, wait_until_in_place};
use crate::types::*;
use crate::typing::{CALLS_KEYBOARD, Kept, incomplete, kept, may_call_keyboard, reads_like};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::Cell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// From this long on a swipe is a step through a list, not a fling: the finger slows to a stop, so that the list rests
/// where it was dragged.
const STEP_MS: u32 = 800;
/// How fast text is typed, in characters a second. Apps start to lose characters well above it.
const TYPING_RATE: u32 = 60;
/// The time between two keys for an app that lost some.
const SLOW_DELAY_MS: u32 = 40;
/// The same for backspaces: an app that falls behind catches up later, and loses none.
const ERASING_RATE: u32 = 250;
/// How many backspaces go at the rate of the text that follows them.
const FEW_BACKSPACES: usize = 12;
/// The most characters in one request. The runner cannot stop one it plays, so a cancel ends a long text within a second.
const TYPING_CHUNK: usize = 60;
/// How many backspaces are tapped on a keyboard on the screen. A selection takes any number of characters for the time
/// of these.
const TAPPED_BACKSPACES: usize = 4;
/// The most keys a text is tapped with on the keyboard on the screen. The runner types a longer one in the time of these,
/// the second or two that the keyboard is away for included, and an app sees that as its keyboard closing.
const SCREEN_TAPS: u32 = 20;
/// How often in a row a key may be somewhere else than the keyboard showed it before the runner types the rest.
const MOVED_KEYS: usize = 2;
/// What a tap on a key takes on a physical iPhone. testmanagerd answers an event some 230 ms after its lift and takes no
/// other until then, which leaves the time to read the keys again after one that changed them.
const KEY_TAP: Duration = Duration::from_millis(280);
/// What a look at the screen is counted as on a physical iPhone. A secret has one before each of its keys. On a screen
/// of two fields such a key took 0.29 s with its look, so this leaves room for a look at a fuller screen.
const LOOK: Duration = Duration::from_millis(150);
/// What tapped text takes beside its keys: the reads that show it arrived.
const AROUND_KEYS: Duration = Duration::from_secs(1);
/// How long a field may take to get the focus after a tap.
const FOCUS: Duration = Duration::from_millis(1500);
/// How long a field's value holds still once the app has taken every key.
const CAUGHT_UP: Duration = Duration::from_millis(250);
/// The same for a field that shows nothing of a text, as one does whose app is slow to take the first key.
const TAKES_NONE: Duration = Duration::from_secs(1);
/// How long an app that redraws may have no field in focus.
const REDRAWS: Duration = Duration::from_millis(300);
/// How long a field may take to show one more character before it counts as full.
const FULL: Duration = Duration::from_millis(600);
/// How many paragraphs are erased one by one before a field counts as one that cannot be emptied.
const MOST_PARAGRAPHS: usize = 12;
/// A longer text is faster to select than to erase key by key.
const MOST_BACKSPACES: usize = 200;
/// How many characters are erased from a password field that does not tell whether it is empty.
const LONGEST_SECRET: usize = 64;
/// How often everything in a password field is selected and erased before it counts as one that cannot be emptied.
const MOST_SELECTIONS: usize = 3;
/// How long an app may take to come to the front.
const LAUNCH: Duration = Duration::from_secs(20);
/// How long an app may take to answer accessibility.
const ACCESSIBLE: Duration = Duration::from_secs(15);
/// What a read of an app that does not answer accessibility yet fails with: an error of accessibility, or the runner's own
/// words for a read that gave no tree and no error.
const NOT_ACCESSIBLE: [&str; 2] = ["kAXError", "snapshot came back empty"];
/// How long WebKit takes to place a page on the screen after it was first asked about.
const WEB_PAGE: Duration = Duration::from_millis(150);
/// When to look for an alert over an app that started and is not in front.
const ALERT_AT_LAUNCH: Duration = Duration::from_millis(800);
/// When an alert or a sheet takes touches: some 100 ms after it stops moving. Accessibility says from its first frame that
/// it is in place, and iOS drops a tap until then.
const COME_IN: SettleParams = SettleParams { quiet_ms: 200, timeout_ms: 1000 };
/// How long an alert may take to come up after what the app did to ask for it.
const ALERT: Duration = Duration::from_secs(2);
/// How long a small change on the screen, such as a keyboard that leaves, may take.
const CHANGE: Duration = Duration::from_millis(1500);
/// How far a touch that is to press nothing moves: too far for a tap, and too little to scroll.
const NUDGE: f64 = 12.0;
/// How long the keyboard of a field that has only just got the focus may take to show its keys.
const KEYS: Duration = Duration::from_millis(500);
/// How long a keyboard shows before it is surely where it stays. One slid up in half a second.
const RISES: Duration = Duration::from_secs(1);
/// How long a physical iPhone drops the runner's keys for, after the first one made it put its keyboard away.
const PUTS_AWAY: Duration = Duration::from_millis(300);
/// How long after the runner's last key a physical iPhone takes to bring its keyboard back. It took 1.4 s.
const RETURNS: Duration = Duration::from_millis(2500);
/// How long after the runner's last key four taps may still set out for a field that the keyboard covers when it is up.
/// The runner plays the four as one request, with no look between them, so this is asked once, before the first. On the
/// test iPhone a look was back within 0.1 s of that key, the four taps took 0.86 s, and the keyboard was back after
/// 1.46 s. So taps that set out this late are done 0.45 s before it, which is the room for a phone that brings its
/// keyboard back sooner or taps slower. A look that takes longer gets no taps, and the fill says what is in the way.
const STAYS_AWAY: Duration = Duration::from_millis(150);
/// The longest text that is typed as a code.
const CODE_LENGTH: usize = 12;
/// How long an app may take to give the focus to the next field of a code.
const MOVES_ON: Duration = Duration::from_millis(500);
/// What is good enough to compare two frames.
const MOTION_QUALITY: f64 = 0.4;
/// The most of a recording in one answer, so that neither side holds a long one in memory.
const VIDEO_PART: usize = 4 << 20;
/// How long the runner may take to drop a recording that was read.
const DROPPED: Duration = Duration::from_secs(5);
/// How far apart the taps of several land at most. The runner sends them as one stream, 120 ms apart, where XCTest
/// can send one. Elsewhere each is an event of its own, which testmanagerd answers some 230 ms after its lift.
const TAP_EVERY: Duration = Duration::from_millis(260);
/// As long as a list goes on after a fling: one of UIKit's rests within about three seconds.
const COASTS: Duration = Duration::from_secs(3);
/// How long the banner of a notification that took a press may stay.
const BANNER_LEAVES: Duration = Duration::from_secs(1);
/// How long a system alert gets to leave after a tap on it.
const ALERT_LEAVES: Duration = Duration::from_secs(1);
/// How long the app under a system alert gets to be in front again after the alert went.
const FRONT_AGAIN: Duration = Duration::from_secs(1);
/// How long SpringBoard is not asked for a banner again after it had none. Asking takes as long as reading the app, a tenth
/// of a second on an iPhone, and a banner stays for some five seconds.
const BANNER_GAP: Duration = Duration::from_secs(1);

/// What Xcode's tools do on the Mac that holds the device, and the runner cannot.
pub trait Host: Send + Sync {
    /// Starts an app or brings it to the front. `true` when the app got the link of `params` to start with, so it is not
    /// opened once more.
    fn launch(&self, params: &AppOpenParams, bundle_id: &str, call: &Call) -> Outcome<bool>;
    /// Ends an app; one that does not run is left at that.
    fn terminate(&self, bundle_id: &str, call: &Call) -> Outcome<()>;
    fn install(&self, params: &AppInstallParams, call: &Call) -> Outcome<InstalledAppInfo>;
    fn uninstall(&self, bundle_id: &str, call: &Call) -> Outcome<bool>;
    fn list_apps(&self, call: &Call) -> Outcome<Vec<InstalledAppInfo>>;

    fn is_locked(&self, call: &Call) -> Outcome<bool> {
        Err(unsupported(call, "a simulator has no lock state to read"))
    }
}

fn unsupported(call: &Call, why: &str) -> DriverFailure {
    DriverFailure::unsupported(format!("{}: {why}", call.label()))
}

pub struct Session {
    client: Client,
    host: Arc<dyn Host>,
    /// The app the session opened last.
    app: Option<String>,
    /// The last snapshot had a web page in it.
    web: bool,
    /// Screen pixels per point.
    scale: f64,
    /// The field that the last fill saw take text which reads like its placeholder, until the next action. iOS shows that
    /// field as it shows an empty one.
    holds_text: Option<Naming>,
    /// Where the keyboard is, and since when while it may still be on its way there.
    keys: Option<(Rect, Option<Instant>)>,
    /// When the last input went out.
    acted: Option<Instant>,
    /// The input after which no keyboard comes that is not up already: a key, and a dismissal.
    settled: Option<Instant>,
    /// How the text that is being filled or typed goes in.
    typing: Typing,
    /// Where the recording that runs on the device goes once it is stopped.
    video: Option<PathBuf>,
    /// What the app that the session opened showed as it left the front, while another one is there.
    behind: Option<Vec<RawNode>>,
    /// When SpringBoard last had no banner.
    no_banner: Option<Instant>,
    /// Until when a list that this session set going may coast.
    coasts_until: Option<Instant>,
}

/// The keys that a text goes in by. iOS corrects what the keys of the screen type, as it does for a person, and leaves what
/// the runner's keys type as it is, since it takes those for a hardware keyboard's.
#[derive(Clone, Copy, Debug, Default)]
struct Typing {
    /// The runner types what comes next: the keys of the screen do not suit the text, or the runner typed a part of it,
    /// which the keyboard has left for already.
    by_runner: bool,
    /// The keys of the screen typed some of what the field holds, so it may hold something else than they typed.
    tapped: bool,
}

/// A text that is typed again because the field did not come to hold it goes in by the runner's keys: the keys of the
/// screen are no slower the second time, and what iOS made of them the first time it makes of them again.
const AGAIN: Typing = Typing { by_runner: true, tapped: false };

/// What an action does until the input goes out can be done again; what fails later cannot.
fn after_input<T>(outcome: Outcome<T>) -> Outcome<T> {
    outcome.map_err(DriverFailure::delivered)
}

/// `after_input` when some of it already went out.
fn after<T>(sent: bool, outcome: Outcome<T>) -> Outcome<T> {
    if sent { after_input(outcome) } else { outcome }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Front {
    bundle_id: String,
    pid: i64,
}

impl From<Front> for ForegroundAppInfo {
    fn from(front: Front) -> Self {
        // The runner has no process id to give when it uses public XCTest alone.
        Self { bundle_id: front.bundle_id, name: None, pid: u32::try_from(front.pid).ok().filter(|pid| *pid > 0) }
    }
}

impl Session {
    /// `start` starts the runner again. One that starts shows the home screen, so when the session has to start its runner again, the app that was open
    /// comes back to the front before the next request, which could be a tap.
    pub fn new(link: Link, scale: f64, host: Arc<dyn Host>, mut start: impl FnMut(&Call) -> Outcome<Link> + Send + 'static) -> Self {
        let starter = Arc::clone(&host);
        let restart: Restart = Box::new(move |app, call| {
            let link = start(call)?;
            if let Some(bundle_id) = app {
                let params = AppOpenParams { bundle_id: None, url: None, relaunch: false, arguments: Vec::new(), environment: Default::default() };
                starter.launch(&params, bundle_id, call)?;
                wait_for_front(&mut Client::new(link.clone(), None), bundle_id, call)?;
            }
            Ok(link)
        });
        Self {
            client: Client::new(link, Some(restart)),
            host,
            app: None,
            web: false,
            scale,
            holds_text: None,
            keys: None,
            acted: None,
            settled: None,
            typing: Typing::default(),
            video: None,
            behind: None,
            no_banner: None,
            coasts_until: None,
        }
    }

    /// A session on a runner that may still record for a run that was killed. Nobody else ends that recording, and until
    /// the runner ends it takes screenshots, which slows every read of this session.
    pub fn open(link: Link, scale: f64, host: Arc<dyn Host>, start: impl FnMut(&Call) -> Outcome<Link> + Send + 'static, call: &Call) -> Outcome<Self> {
        let mut session = Self::new(link, scale, host, start);
        session.discard_video(call)?;
        Ok(session)
    }

    /// Ends the recording on the device and drops its file. Nothing changes when this is asked twice, so it is sent again
    /// when its answer is lost.
    fn discard_video(&mut self, call: &Call) -> Outcome<()> {
        self.video = None;
        self.client.send(Effect::Read, json!({ "op": "video_discard" }), call).map(drop)
    }

    /// Forgets an app that was ended or removed, which a failure may have done all the same.
    fn forget<T>(&mut self, bundle_id: &str, outcome: Outcome<T>) -> Outcome<T> {
        let kept = outcome.as_ref().is_err_and(|failure| !failure.delivered);
        if !kept && self.app.as_deref() == Some(bundle_id) {
            self.app = None;
            self.client.restore = None;
        }
        outcome
    }

    /// Waits until an app that was ended is no longer the one in front. The device names it for a moment after its process
    /// is gone, and what is asked of the app in front in that moment goes to no process at all.
    fn wait_until_left(&mut self, bundle_id: &str, call: &Call) -> Outcome<()> {
        let left = call.until(CHANGE, BOUNDS_GAP, || {
            let front: Front = self.read(json!({ "op": "foreground_app" }), call)?;
            Ok((front.bundle_id != bundle_id).then_some(()))
        });
        after_input(left)?.ok_or_else(|| DriverFailure::engine(format!("{}: {bundle_id} was ended and stayed in front", call.label())).delivered())
    }

    fn read<T: serde::de::DeserializeOwned>(&mut self, request: Value, call: &Call) -> Outcome<T> {
        self.client.send(Effect::Read, request, call)?.read()
    }

    fn act(&mut self, request: Value, call: &Call) -> Outcome<Reply> {
        self.holds_text = None;
        self.acted = Some(Instant::now());
        self.client.send(Effect::Act, request, call)
    }

    fn capture(&mut self, app: Option<&str>, call: &Call) -> Outcome<RawSnapshot> {
        self.read_tree(json!({ "op": "snapshot", "app": app }), call)
    }

    /// Hides the nodes of the app in front that a view they are in cuts off whole, by what accessibility finds where they
    /// lie. A runner that does not answer for each of them leaves the nodes as they were read: a node that shows in one that
    /// something else was found on is told only by its own answer.
    fn hide_cut_off(&mut self, screen: &mut RawSnapshot, call: &Call) {
        let candidates = tree::outside_candidates(&screen.nodes, screen.viewport);
        if candidates.is_empty() || !asks_about(screen) {
            return;
        }
        let points: Vec<Point> = candidates.iter().map(|at| screen.nodes[*at].rect.center()).collect();
        let answers = self.elements_at(&points, call).unwrap_or_default();
        if let Some(hits) = answers.into_iter().collect::<Option<Vec<_>>>() {
            tree::hide_cut_off(&mut screen.nodes, &candidates, &hits);
        }
    }

    /// What accessibility finds at each point of the screen. No point has an answer when the runner cannot ask.
    fn elements_at(&mut self, points: &[Point], call: &Call) -> Outcome<Vec<tree::Answer>> {
        let flat: Vec<f64> = points.iter().flat_map(|point| [point.x, point.y]).collect();
        Ok(self.read::<tree::Hits>(json!({ "op": "elements_at", "points": flat }), call)?.into_answers(points.len()))
    }

    fn read_tree(&mut self, request: Value, call: &Call) -> Outcome<RawSnapshot> {
        let (capture, took) = self.read_capture(request, call)?;
        Ok(self.note(capture.into_snapshot(took)))
    }

    /// A screen that was read, with what the session knows of it: the field that a fill saw take the words of its
    /// placeholder holds them, and a keyboard that is new, or is somewhere else, may still be on its way from now.
    fn note(&mut self, mut screen: RawSnapshot) -> RawSnapshot {
        if self.holds_text.as_ref().is_some_and(|field| !keep_text(&mut screen, field)) {
            self.holds_text = None;
        }
        let frame = match screen.keyboard {
            KeyboardInfo::Visible { frame } => Some(frame),
            _ => None,
        };
        if self.keys.map(|(frame, _)| frame) != frame {
            self.keys = frame.map(|frame| (frame, Some(Instant::now())));
        }
        screen
    }

    /// The runner's answer, and how many milliseconds it took.
    fn read_capture(&mut self, request: Value, call: &Call) -> Outcome<(Capture, f64)> {
        let started = Instant::now();
        loop {
            let read = self.read::<Capture>(request.clone(), call);
            match read.and_then(|capture| self.around_popover(capture, &request, call)) {
                Ok(capture) => return Ok((capture, started.elapsed().as_secs_f64() * 1000.0)),
                // An app that just started, or is busy, does not answer accessibility yet: with an error, or with no tree at all.
                Err(failure) if NOT_ACCESSIBLE.iter().any(|said| failure.message.contains(said)) && started.elapsed() < ACCESSIBLE => {
                    call.wait(BOUNDS_GAP)?;
                }
                Err(failure) => return Err(failure),
            }
        }
    }

    /// A popover hides the screen it opened on from VoiceOver, and the user still sees that screen around it. A second read
    /// has all of it.
    fn around_popover(&mut self, capture: Capture, request: &Value, call: &Call) -> Outcome<Capture> {
        if !capture.has_popover_alone() {
            return Ok(capture);
        }
        let mut everything = request.clone();
        everything["behind"] = true.into();
        Ok(capture.with_screen_behind_popover(self.read(everything, call)?))
    }

    /// The app in front. With it comes the app that the session opened, when `behind` asks for it and it is another one
    /// that still answers.
    fn front(&mut self, behind: bool, call: &Call) -> Outcome<(RawSnapshot, Option<Capture>)> {
        let (mut capture, took) = self.read_capture(json!({ "op": "snapshot", "opened": self.app.as_ref().filter(|_| behind) }), call)?;
        let opened = capture.take_opened();
        Ok((self.note(capture.into_snapshot(took)), opened))
    }

    /// The screen as the user sees it. While a system alert is up, SpringBoard is the app in front, and its tree holds the
    /// home screen instead of the app that the alert covers.
    fn look(&mut self, call: &Call) -> Outcome<RawSnapshot> {
        let started = Instant::now();
        // An app that left the front is read once. iOS stops it a moment later, and a read that is out then gets no answer.
        let asks = self.behind.is_none();
        let (mut front, mut behind) = self.front(asks, call)?;
        let web = tree::has_web_content(&front.nodes);
        if web && !std::mem::replace(&mut self.web, web) {
            // The first read of a web page makes WebKit prepare it, and gives frames that start at the page and not the screen.
            call.wait(WEB_PAGE)?;
            let (again, newer) = self.front(asks && behind.is_none(), call)?;
            (front, behind) = (again, newer.or(behind));
        }
        self.web = web;
        let alert = if front.app_bundle_id.as_deref() == Some(SPRINGBOARD) { tree::alert(&front.nodes) } else { None };
        let Some(alert) = alert else {
            if front.app_bundle_id == self.app {
                self.behind = None;
            } else if let Some(behind) = behind {
                // It is listed as it answered. iOS stops it before a second read of what its popover hides could come back.
                self.behind = Some(behind.into_snapshot(0.0).nodes);
            }
            self.hide_cut_off(&mut front, call);
            return Ok(front);
        };
        let known = self.app.clone();
        let covered: Front = self.read(json!({ "op": "foreground_app", "app": known }), call)?;
        let under = match (known.filter(|known| *known == covered.bundle_id), behind) {
            // The app under an alert still runs, so it answers the second read that a popover of its own needs.
            (Some(app), Some(behind)) => {
                let behind = self.around_popover(behind, &json!({ "op": "snapshot", "app": app }), call)?;
                Some(self.note(behind.into_snapshot(0.0)))
            }
            (Some(app), None) => Some(self.capture(Some(&app), call)?),
            // The alert is over another app or the home screen, and the app that the session opened is behind as before.
            (None, Some(behind)) => {
                self.behind = Some(behind.into_snapshot(0.0).nodes);
                None
            }
            (None, None) => None,
        };
        let unread = under.is_none();
        if !unread {
            self.behind = None;
        }
        let mut shown = tree::over(under, front, alert);
        if unread {
            shown.truncated = true;
            shown.warnings.push("a system alert covers the app, whose own elements were not read".into());
        }
        shown.capture_ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok(shown)
    }

    /// What the app that the session opened showed as it left the front, while another one is there.
    fn behind(&self, front: &RawSnapshot) -> Option<(String, Vec<RawNode>)> {
        let app = self.app.clone().filter(|app| front.app_bundle_id.as_deref() != Some(app))?;
        self.behind.clone().map(|nodes| (app, nodes))
    }

    /// The banner of a notification, which SpringBoard draws over the app in front and lists in its own tree.
    fn banner(&mut self, call: &Call) -> Outcome<Option<Vec<RawNode>>> {
        if self.no_banner.is_some_and(|at| at.elapsed() < BANNER_GAP) {
            return Ok(None);
        }
        self.banner_now(call)
    }

    /// The same as SpringBoard lists it now, whatever it listed a moment ago.
    fn banner_now(&mut self, call: &Call) -> Outcome<Option<Vec<RawNode>>> {
        let home = self.read::<Capture>(json!({ "op": "snapshot", "app": SPRINGBOARD }), call);
        call.check()?;
        let banner = home.ok().and_then(|home| tree::banner(&home.into_snapshot(0.0).nodes));
        self.no_banner = banner.is_none().then(Instant::now);
        Ok(banner)
    }

    /// The screen, with such a banner over the app when `banner` asks for it. An alert of SpringBoard's is there already.
    fn sight(&mut self, banner: bool, call: &Call) -> Outcome<RawSnapshot> {
        let mut screen = self.look(call)?;
        // The browser of a sign in session is a service's, and its elements name it. A banner comes down over that too.
        let system = screen.app_bundle_id.as_deref() == Some(SPRINGBOARD) || screen.nodes.iter().any(|node| node.bundle_id.as_deref() == Some(SPRINGBOARD));
        if banner
            && !system
            && let Some(banner) = self.banner(call)?
        {
            tree::under_banner(&mut screen.nodes, screen.viewport, banner);
        }
        Ok(screen)
    }

    /// Whether the banner under a press is still there a second later, and still the one that `asked` listed. Another
    /// notification can take its place in the same frame, and a second press would open that one.
    fn keeps_banner(&mut self, pressed: Point, asked: &RawSnapshot, call: &Call) -> Outcome<bool> {
        let says = |banner: &[RawNode]| banner.iter().map(|node| node.label.clone()).collect::<Vec<_>>();
        let before = tree::banner(&asked.nodes).map(|banner| says(&banner));
        let gone = call.until(BANNER_LEAVES, BOUNDS_GAP, || {
            let banner = self.banner_now(call)?;
            let stays = banner.is_some_and(|banner| banner[0].rect.contains(pressed) && Some(says(&banner)) == before);
            Ok((!stays).then_some(()))
        })?;
        Ok(gone.is_none())
    }

    /// Waits until what came in takes touches. The picture only says when, so one that cannot be read is no reason not to tap.
    fn come_in(&mut self, call: &Call) -> Outcome<()> {
        match self.settle(&COME_IN, call) {
            Err(failure) if failure.code != DriverErrorCode::EngineFailure => Err(failure),
            _ => Ok(()),
        }
    }

    /// Where to act: the center the element has once it holds still, or the point as given.
    fn aim(&mut self, point: Point, target: Option<&NodeTarget>, call: &Call) -> Outcome<Point> {
        target.map_or(Ok(point), |target| self.place(target, call))
    }

    /// Where a tap reaches an element that holds still: its center, or the part of it that shows. One that something else
    /// lies over is waited for, as one that reads as covered is.
    fn place(&mut self, target: &NodeTarget, call: &Call) -> Outcome<Point> {
        self.placed(target, 1, call).map(|(point, ..)| point)
    }

    /// The same for `touches` in a row, with the screen that it was found on, and whether it never stopped.
    fn placed(&mut self, target: &NodeTarget, touches: u32, call: &Call) -> Outcome<(Point, RawSnapshot, bool)> {
        // Where the element held still when accessibility last found something else all over it.
        let mut under: Option<Rect> = None;
        loop {
            // The time may run out in a look at an element that is still under what was found over it, which is then why.
            let still_under = |failure: DriverFailure| if failure.code == DriverErrorCode::Timeout { covered(call) } else { failure };
            let again = match under.take() {
                Some(rect) => self.placed_again(target, rect, call).map_err(still_under)?,
                None => None,
            };
            let (reached, screen, moves) = match again {
                Some((reached, screen)) => (reached, screen, false),
                // It is new to this call, or no longer as it was: a look of its own tells why it takes no tap now.
                None => self.placed_now(target, touches, call)?,
            };
            if let Some(point) = reached {
                return Ok((point, screen, moves));
            }
            under = target.find(&screen.nodes, screen.app_bundle_id.as_deref()).map(|node| node.rect);
            call.wait(BOUNDS_GAP).map_err(still_under)?;
        }
    }

    /// Where a tap reaches the element once it holds still, or nowhere when accessibility finds something else all over it,
    /// with the screen that it was found on, and whether it never stopped.
    fn placed_now(&mut self, target: &NodeTarget, touches: u32, call: &Call) -> Outcome<(Option<Point>, RawSnapshot, bool)> {
        let (hold, screen, at) = self.held(target, touches, call)?;
        if hold.moves {
            // One that never stops is ahead of where it was read, and what accessibility finds on it now says nothing of there.
            return Ok((Some(ahead(&screen, at, hold.rect)), screen, true));
        }
        let reached = self.reached(target, &screen, at, false, call)?;
        Ok((reached, screen, false))
    }

    /// One more look at an element that held still at `rect` under something that accessibility found all over it: one read
    /// tells whether it is still there as it was, and then what is found on it now. Nothing when it is not, since why it
    /// takes no tap then is for a look of its own to tell.
    fn placed_again(&mut self, target: &NodeTarget, rect: Rect, call: &Call) -> Outcome<Option<(Option<Point>, RawSnapshot)>> {
        let screen = self.sight(target.bundle_id.as_deref() == Some(SPRINGBOARD), call)?;
        let is_as_it_was = |at: &usize| Seen::of(target, &screen.nodes, *at).reach == Reach::Open && in_place(&screen.nodes[*at].rect, &rect);
        let Some(at) = listed(target, &screen).filter(is_as_it_was) else { return Ok(None) };
        let reached = self.reached(target, &screen, at, true, call)?;
        Ok(Some((reached, screen)))
    }

    /// Where a tap reaches the node at `at` of a screen, by what accessibility finds on it, or nowhere.
    ///
    /// A question that the runner leaves open, for a read that failed or ran out of time, sends the tap to the point of the
    /// tree: that is all there is to go by on an Xcode that cannot ask. Not so for a node that is `under` something which
    /// was found all over it a moment ago, in the place where it still is. Accessibility answered then, so an open question
    /// says nothing of the cover, and the node stays under it until every question of a look is answered.
    fn reached(&mut self, target: &NodeTarget, screen: &RawSnapshot, at: usize, under: bool, call: &Call) -> Outcome<Option<Point>> {
        let tap = tree::tap_point(&screen.nodes, at, screen.viewport);
        if !asks_about(screen) {
            return Ok(Some(tap));
        }
        let holder = target.holder(&screen.nodes, at);
        let mut is_open = false;
        let reached = tree::reached(&screen.nodes, at, holder, tap, screen.viewport, |points| {
            let found = self.elements_at(points, call)?;
            is_open |= found.contains(&None);
            Ok(found)
        })?;
        Ok(reached.filter(|_| !(under && is_open)))
    }

    /// Where an element holds still or is heading, and whether it never stopped, with the screen that it was found on and
    /// its place among the nodes of that. More than one of the `touches` wait for it to hold still.
    fn held(&mut self, target: &NodeTarget, touches: u32, call: &Call) -> Outcome<(Hold, RawSnapshot, usize)> {
        let system = target.bundle_id.as_deref() == Some(SPRINGBOARD);
        let mut screen = self.sight(system, call)?;
        let mut read = true;
        // A row of a list that this session flung slows down on a steady course, and a touch that met it on its way would
        // only stop the list. So until a fling has ended no element is met on its way.
        let coasts_until = self.coasts_until;
        let tracker_of = |viewport| coasts_until.map_or_else(|| BoundsTracker::new(viewport), |end| BoundsTracker::after_fling(viewport, end));
        let mut tracker = tracker_of(screen.viewport).for_touches(touches);
        loop {
            let hold = wait_until_in_place(tracker, call, || {
                if !std::mem::take(&mut read) {
                    screen = self.sight(system, call)?;
                }
                // A touch goes to the part of it that shows, which is what has to stay on it while it moves.
                let seen = |at: usize| Seen { at: Some(tree::tap_point(&screen.nodes, at, screen.viewport)), ..Seen::of(target, &screen.nodes, at) };
                Ok(listed(target, &screen).map(seen))
            })?;
            let at = listed(target, &screen).expect("the wait ends on a read that lists the element");
            // One that is met on its way is touched ahead of where it was read, and the read tells only of the point as read
            // that nothing is over it. Where something is, it is read again.
            if hold.moves && !tree::takes_tap_at(&screen, at, ahead(&screen, at, hold.rect)) {
                tracker = tracker_of(screen.viewport).after_cover_ahead();
                continue;
            }
            if !hold.moves && tree::is_presented(&screen.nodes, hold.rect) {
                self.come_in(call)?;
            }
            return Ok((hold, screen, at));
        }
    }

    /// Waits for a system alert that took a tap at `pressed` to go, and for the app under it to be in front again. An alert
    /// that stays as it is, as after a tap on its text, costs the whole wait.
    fn leave_alert(&mut self, asked: &RawSnapshot, pressed: Point, call: &Call) -> Outcome<()> {
        let on_alert = |node: &RawNode| node.role == "Alert" && node.bundle_id.as_deref() == Some(SPRINGBOARD) && node.rect.contains(pressed);
        if !asked.nodes.iter().any(on_alert) {
            return Ok(());
        }
        let shown = alert_text(asked);
        let left = self.watch(ALERT_LEAVES, call, |screen| (alert_text(screen) != shown).then_some(()))?;
        if left.is_some() && asked.app_bundle_id == self.app { self.take_front_again(call) } else { Ok(()) }
    }

    /// SpringBoard stays in front for some 200 ms after an alert of its own went. A read finds the app behind it until
    /// then, so what answered the alert waits for the app to be in front, or for the next alert.
    fn take_front_again(&mut self, call: &Call) -> Outcome<()> {
        let settled = |screen: &RawSnapshot| (screen.app_bundle_id.as_deref() != Some(SPRINGBOARD) || tree::alert(&screen.nodes).is_some()).then_some(());
        self.watch(FRONT_AGAIN, call, settled).map(drop)
    }

    /// Reads the screen until `found` answers, for `limit` at most.
    fn watch<T>(&mut self, limit: Duration, call: &Call, mut found: impl FnMut(&RawSnapshot) -> Option<T>) -> Outcome<Option<T>> {
        call.until(limit, BOUNDS_GAP, || Ok(found(&self.look(call)?)))
    }

    fn touch(&mut self, point: Point, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "tap", "x": point.x, "y": point.y }), call).map(drop)
    }

    fn need_focus(&mut self, call: &Call) -> Outcome<()> {
        if self.watch(REDRAWS, call, has_focus)?.is_some() {
            return Ok(());
        }
        Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: no field has the focus", call.label()))
            .with_hint("tap the field first, or fill it"))
    }

    /// Presses backspace `erase` times, then types. The keys go to whatever has the focus, so a text that is for one `field`
    /// goes on only while that has it.
    fn enter_text(&mut self, text: &str, erase: usize, sensitive: bool, key_delay_ms: Option<u32>, field: Option<&Filled>, call: &Call) -> Outcome<()> {
        let rate = key_delay_ms.map_or(TYPING_RATE, |delay| (1000 / delay.max(1)).max(1));
        // A cancel stops the text between two requests, so a slow one is cut into shorter parts.
        let chunk = TYPING_CHUNK.min(rate as usize);
        let backspaces = "\u{8}".repeat(erase);
        let joined = format!("{backspaces}{text}");
        let mut parts = Vec::new();
        if key_delay_ms.is_none() && erase <= FEW_BACKSPACES {
            // One request ends sooner than two, even at the slower rate.
            parts.extend(split_text(&joined, chunk).into_iter().map(|part| (part, rate)));
        } else {
            parts.push((backspaces.as_str(), ERASING_RATE));
            parts.extend(split_text(text, chunk).into_iter().map(|part| (part, rate)));
        }
        let mut progress = Progress { erase, of: text.chars().count(), ..Progress::default() };
        // The keyboard left for the runner's keys, and is waited for once the last of them is in.
        let mut left = false;
        for (position, (part, rate)) in parts.into_iter().filter(|(part, _)| !part.is_empty()).enumerate() {
            let sent = position > 0;
            // The runner's keys look for the field of a secret themselves, right before each request.
            let only = field.filter(|_| sensitive && self.typing.by_runner);
            if let Some(field) = field.filter(|_| sent && only.is_none()) {
                after_input(self.need_field(field, call))?;
            }
            if self.typing.by_runner {
                let up = matches!(after(sent, self.keyboard(call))?.keyboard, KeyboardInfo::Visible { .. });
                after(sent, self.send_text(part, rate, sensitive, up, only, call))?;
                left |= up;
                continue;
            }
            progress.tapped = self.send_keys(part, rate, sensitive, field, Progress { sent, ..progress }, call)?;
            progress.keys += part.chars().count();
            self.typing.tapped |= progress.tapped;
        }
        if left { after_input(self.keyboard_back(call)) } else { Ok(()) }
    }

    /// Chooses the keys for a text before any of it is typed, and answers the screen it chose on. The keys of the screen
    /// type what there is time to tap: no more than `SCREEN_TAPS`, and a secret as long as it fits what is left of the
    /// call, since those keys look where the focus is before each one.
    fn choose(&mut self, text: &str, sensitive: bool, key_delay_ms: Option<u32>, call: &Call) -> Outcome<RawSnapshot> {
        let screen = self.keyboard(call)?;
        if !self.typing.by_runner {
            let tap = if sensitive { KEY_TAP + LOOK } else { KEY_TAP };
            let key = tap.max(Duration::from_millis(key_delay_ms.unwrap_or_default().into()));
            let fit = u32::try_from(call.remaining().saturating_sub(AROUND_KEYS).as_millis() / key.as_millis()).unwrap_or(u32::MAX);
            let before = in_focus(&screen).map_or("", |at| shown_text(&screen.nodes[at]));
            self.typing.by_runner = !keys::suit(&screen, text, before, if sensitive { fit } else { fit.min(SCREEN_TAPS) });
        }
        Ok(screen)
    }

    /// Types the start of what may be a code into a field that has others beside it, and answers how much of it. An app
    /// may have a field for each character and hand the focus on after every one: a key that comes before the next field
    /// has it is lost. So each key waits for the focus to move, until one leaves it where it was.
    ///
    /// A focus that went nowhere, along with the keyboard whose keys typed the start, ends the text: the app closed the
    /// keyboard, and the runner's keys would go on with nothing to take them.
    fn enter_code(&mut self, text: &str, key_delay_ms: Option<u32>, call: &Call) -> Outcome<usize> {
        let mut typed = 0;
        for key in text.chars() {
            let screen = after(typed > 0, self.look(call))?;
            let Some(field) = in_focus(&screen).filter(|at| has_next_in_row(&screen, *at)).map(|at| Naming::of(&screen, at)) else {
                let open = |screen: &RawSnapshot| (in_focus(screen).is_some() || matches!(screen.keyboard, KeyboardInfo::Visible { .. })).then_some(());
                // The focus may be on its way to the next box, so it gets the time of a redraw to arrive.
                if self.typing.tapped && open(&screen).is_none() && after_input(self.watch(REDRAWS, call, open))?.is_none() {
                    return Err(keyboard_left(call, false, text[..typed].chars().count(), text.chars().count()));
                }
                break;
            };
            let end = typed + key.len_utf8();
            after(typed > 0, self.enter_text(&text[typed..end], 0, false, key_delay_ms, None, call))?;
            typed = end;
            let moved = |screen: &RawSnapshot| in_focus(screen).is_none_or(|at| Naming::of(screen, at) != field).then_some(());
            if typed == text.len() || after_input(self.watch(MOVES_ON, call, moved))?.is_none() {
                break;
            }
        }
        Ok(typed)
    }

    /// The screen with the keyboard that a text is typed on. One that a field has only just called is waited for, and so
    /// is the end of its way up: accessibility says from its first frame that it is in place, and until it is, a tap on a
    /// key goes to the app under it.
    fn keyboard(&mut self, call: &Call) -> Outcome<RawSnapshot> {
        let shown = |screen: &RawSnapshot| matches!(screen.keyboard, KeyboardInfo::Visible { .. });
        let mut screen = self.look(call)?;
        if !shown(&screen) {
            // With a hardware keyboard attached none comes, and the keys that follow the first do not wait for one again.
            if self.acted.is_some() && self.settled == self.acted {
                return Ok(screen);
            }
            match self.watch(KEYS, call, |screen| shown(screen).then(|| screen.clone()))? {
                Some(came) => screen = came,
                None => {
                    self.settled = self.acted;
                    return Ok(screen);
                }
            }
        }
        let Some((frame, Some(_))) = self.keys.filter(|(_, since)| since.is_some_and(|since| since.elapsed() < RISES)) else { return Ok(screen) };
        // The picture only says when, so one that cannot be read is no reason not to type.
        if let Err(failure) = self.settle(&COME_IN, call)
            && failure.code != DriverErrorCode::EngineFailure
        {
            return Err(failure);
        }
        let screen = self.look(call)?;
        if let Some((now, since)) = &mut self.keys
            && *now == frame
        {
            *since = None;
        }
        Ok(screen)
    }

    /// Taps a key of the keyboard, and answers whether it did. The runner looks at what is at the point first, and sends
    /// nothing when that is not this key: a keyboard that left or changed since it was read has something else there, and
    /// the tap would press it. A key that shows other keys is the same on all of them, so it goes with one from `among`
    /// those that were read, which has to be there too.
    ///
    /// The key of a secret is `sensitive`: a recording marks no finger on it, since the marks would spell the secret, and a
    /// runner that can only tap in a way that the log of the test names refuses it.
    fn touch_key(&mut self, key: &Keycap, among: Option<&Keycap>, sensitive: bool, call: &Call) -> Outcome<bool> {
        let named = |key: &Keycap| json!({ "x": key.at.x, "y": key.at.y, "label": key.label, "identifier": key.identifier });
        let mut request = named(key);
        request["op"] = json!("tap_key");
        request["sensitive"] = json!(sensitive);
        if let Some(among) = among {
            request["among"] = named(among);
        }
        self.act(request, call)?.read()
    }

    /// Types with the keys of the keyboard on the screen, as a finger does, for as long as it has a key for the next
    /// character, and answers whether it tapped one. The runner types the rest, and whatever comes after it.
    ///
    /// iOS takes the runner's keys for those of a hardware keyboard: a physical iPhone puts its own keyboard away for them and
    /// brings it back a moment later, which an app sees as its keyboard closing.
    ///
    /// A keyboard that left while nothing has the focus any more ends the text: the app closed it, and no key reaches it.
    ///
    /// A secret is for its `field` alone. Each key is a request of its own, which leaves an app the time to hand the focus
    /// on between two of them, and the keyboard of the next field has the same keys in the same places. So every key of
    /// a secret looks first where the focus is.
    fn send_keys(&mut self, text: &str, rate: u32, sensitive: bool, field: Option<&Filled>, progress: Progress, call: &Call) -> Outcome<bool> {
        let mut sent = progress.sent;
        let gap = Duration::from_millis(1000 / u64::from(rate.max(1)));
        let labels =
            |screen: &RawSnapshot| -> Vec<Option<String>> { screen.nodes.iter().filter(|node| node.on_keyboard).map(|node| node.label.clone()).collect() };
        let (mut rest, mut seen, mut planes, mut up, mut held) = (text, None, 0, false, true);
        let (mut tapped, mut moved) = (progress.tapped, 0);
        let mut last: Option<Instant> = None;
        while let Some(wanted) = rest.chars().next() {
            let screen = match seen.take() {
                Some(screen) => screen,
                None => after(sent, self.keyboard(call))?,
            };
            (up, held) = (matches!(screen.keyboard, KeyboardInfo::Visible { .. }), in_focus(&screen).is_some());
            if sensitive && field.is_some_and(|field| field.find(&screen).is_none()) {
                // Nothing has the focus under a keyboard that left: the app closed it.
                let closed = tapped && !up && !held;
                return after(sent, Err(if closed { keyboard_left(call, true, 0, 0) } else { lost_focus(call) }));
            }
            let press = keys::press(&screen, wanted);
            let (key, among) = match &press {
                Press::Key(key) => (key, None),
                // The letters, the digits, and the marks behind them.
                Press::Plane(key, among) if planes < 2 => (key, among.as_ref()),
                Press::Plane(..) | Press::Missing => break,
            };
            if let (Press::Key(_), Some(last)) = (&press, last) {
                after_input(call.wait(gap.saturating_sub(last.elapsed())))?;
            }
            let touched = match after(sent, self.touch_key(key, among, sensitive, call)) {
                // The runner has no tap for a secret that leaves no trace, and its keys do: they type the rest.
                Err(failure) if sensitive && failure.code == DriverErrorCode::UnsupportedCapability => break,
                touched => touched?,
            };
            if !touched {
                // The keyboard is not as it was read, so it is read again. One that keeps a key under something else has
                // none to tap.
                moved += 1;
                if moved > MOVED_KEYS {
                    break;
                }
                continue;
            }
            self.settled = self.acted;
            (sent, tapped, moved) = (true, true, 0);
            if matches!(press, Press::Key(_)) {
                (planes, last) = (0, Some(Instant::now()));
                rest = &rest[wanted.len_utf8()..];
                seen = (keys::keeps_keys(wanted) && !sensitive).then_some(screen);
            } else {
                planes += 1;
                let before = labels(&screen);
                let other = |screen: &RawSnapshot| (labels(screen) != before).then(|| screen.clone());
                seen = after_input(self.watch(REDRAWS, call, other))?;
                if seen.is_none() {
                    break;
                }
            }
        }
        if rest.is_empty() {
            return Ok(tapped);
        }
        if tapped && !up && !held {
            let keys = progress.keys + text[..text.len() - rest.len()].chars().count();
            return Err(keyboard_left(call, sensitive, keys.saturating_sub(progress.erase), progress.of));
        }
        self.typing.by_runner = true;
        after(sent, self.send_text(rest, rate, sensitive, up, field.filter(|_| sensitive), call))?;
        if up {
            after_input(self.keyboard_back(call))?;
        }
        Ok(tapped)
    }

    /// Has the runner type, which iOS takes for a hardware keyboard. A physical iPhone whose own keyboard is `up` puts it
    /// away at the first key, drops the keys that come while it does, and brings it back once no more come. So the first
    /// key goes alone, and the text is done when the keyboard is back (`keyboard_back`).
    ///
    /// A secret is for `only` its field. An app may hand the focus on at any key, and a request plays all of its keys
    /// whatever has the focus by then. So each character is a request of its own, and looks first where the focus is.
    fn send_text(&mut self, text: &str, rate: u32, sensitive: bool, up: bool, only: Option<&Filled>, call: &Call) -> Outcome<()> {
        let gap = Duration::from_millis(1000 / u64::from(rate.max(1)));
        let mut last = Instant::now();
        for (position, part) in key_requests(text, up, only.is_some()).into_iter().enumerate() {
            let sent = position > 0;
            if up && position == 1 {
                after_input(call.wait(PUTS_AWAY))?;
            }
            if let Some(field) = only {
                if sent {
                    after_input(call.wait(gap.saturating_sub(last.elapsed())))?;
                }
                after(sent, self.need_field(field, call))?;
            }
            let typed = after(sent, self.act(json!({ "op": "type_text", "text": part, "rate": rate, "sensitive": sensitive }), call));
            self.settled = self.acted;
            typed?;
            last = Instant::now();
        }
        Ok(())
    }

    /// Waits for the keyboard that left for the runner's keys, so that it is back where the next tap or dismissal expects
    /// it. A field that lost the focus calls none.
    fn keyboard_back(&mut self, call: &Call) -> Outcome<()> {
        let back = |screen: &RawSnapshot| (matches!(screen.keyboard, KeyboardInfo::Visible { .. }) || in_focus(screen).is_none()).then_some(());
        self.watch(RETURNS, call, back).map(drop)
    }

    /// Types a text that may come to read like the placeholder of its field, the first character alone, and answers whether
    /// the field showed something else after that. Only a field that did holds the text when it shows those words.
    fn enter_watched(&mut self, text: &str, sensitive: bool, key_delay_ms: Option<u32>, field: &Filled, sent: bool, call: &Call) -> Outcome<bool> {
        let (first, rest) = text.split_at(text.chars().next().map_or(0, char::len_utf8));
        let before = after(sent, self.look(call))?;
        let before = field.find(&before).map(|found| found.value.clone());
        after(sent, self.enter_text(first, 0, sensitive, key_delay_ms, Some(field), call))?;
        let changed = |screen: &RawSnapshot| {
            let now = field.find(screen).map(|found| found.value.clone());
            (now != before).then_some(now.is_some())
        };
        let reacts = after_input(self.watch(FULL, call, changed))? == Some(true);
        after_input(self.enter_text(rest, 0, sensitive, key_delay_ms, Some(field), call))?;
        Ok(reacts)
    }

    fn need_field(&mut self, field: &Filled, call: &Call) -> Outcome<()> {
        let holds = |screen: &RawSnapshot| {
            let holds = field.find(screen).is_some();
            (holds || in_focus(screen).is_some()).then_some(holds)
        };
        if self.watch(REDRAWS, call, holds)? == Some(true) { Ok(()) } else { Err(lost_focus(call)) }
    }

    /// Taps a field until it has the focus, and answers the screen then. An app that still loads loses the first tap, and a
    /// second one on a field only moves its caret. `only` says why the text may go to the field at the point and to no
    /// other, when it may not: it is a secret, or the field never stops, so that a neighbour may have taken its tap.
    fn focus(&mut self, before: &RawSnapshot, point: Point, only: Option<&str>, call: &Call) -> Outcome<RawSnapshot> {
        let had = in_focus(before).map(|at| Naming::of(before, at));
        let aimed = app_of(before, before.nodes.iter().rposition(|node| node.rect.contains(point)));
        let wanted = field_at(before, point).map(|at| Naming::of(before, at));
        // The app may hand the focus to another field than the one at the point, as a search bar does. A field that had it
        // all along got it from no tap.
        let is_away = Cell::new(false);
        let focused = |screen: &RawSnapshot| {
            is_away.set(screen.app_bundle_id != before.app_bundle_id);
            if is_away.get() {
                return None;
            }
            let has = Naming::of(screen, in_focus(screen)?);
            let is_new = had.as_ref() != Some(&has);
            if has.app.as_deref() != aimed {
                is_away.set(is_new);
                return None;
            }
            let right = wanted.as_ref() == Some(&has);
            (is_new || right).then(|| (right, screen.clone()))
        };
        self.touch(point, call)?;
        let mut found = after_input(self.watch(FOCUS, call, focused))?;
        // Another app that came to the front gets no tap that is not for it.
        if found.is_none() && !is_away.get() {
            after_input(self.touch(point, call))?;
            found = after_input(self.watch(FOCUS, call, focused))?;
        }
        if let Some((right, screen)) = found {
            if let Some(only) = only.filter(|_| !right) {
                let why = format!("{}: a tap on the element gave another field the focus, and {only}", call.label());
                return Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, why).with_hint("fill the field that takes the focus").delivered());
            }
            return Ok(screen);
        }
        Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: a tap on the element gave no field the focus", call.label()))
            .with_hint("fill a text field")
            .delivered())
    }

    /// Empties the field that has the focus. Four taps select a paragraph, which is all that a field of one line has, and
    /// the delete key takes it. That is for a field with a point above the keyboard: four taps on one that its keyboard
    /// covers would press a key four times.
    ///
    /// The runner's backspaces are the other way, and the one for text of more paragraphs, which would take a selection
    /// for each. They go out once and take what is before the caret. `inside` says that they went already and left text,
    /// which only a selection takes then. They also take what is left by the first selection in a field that draws its
    /// own text: four taps select a word in a web page.
    ///
    /// A field that its keyboard covers has no point for the taps while the keyboard is up. A physical iPhone puts it away
    /// for the runner's backspaces, so text that they left there is selected right behind them (`erase_by_runner`). Where
    /// that did not happen the field keeps its text, and the failure says what is in the way.
    ///
    /// Command-A would select everything at once, but iOS takes it for a hardware keyboard's, hides its own keyboard for more
    /// than a second, and loses what is typed until then.
    fn clear_field(&mut self, field: &Filled, mut inside: bool, call: &Call) -> Outcome<()> {
        let (mut selections, mut erased) = (MOST_PARAGRAPHS, false);
        let covered = loop {
            let screen = after(erased, self.look(call))?;
            let Some(found) = field.find(&screen) else { return after(erased, Err(lost_focus(call))) };
            let before = shown_text(found).to_owned();
            if before.is_empty() {
                return Ok(());
            }
            let length = before.chars().count();
            let untried = selections == MOST_PARAGRAPHS && !before.contains('\n');
            let selects = inside || length > MOST_BACKSPACES || untried;
            let changed = |screen: &RawSnapshot| field.find(screen).is_none_or(|found| shown_text(found) != before).then_some(());
            let above = above_keys(found, &screen, screen.keyboard);
            let covered = above.is_none() && matches!(screen.keyboard, KeyboardInfo::Visible { .. });
            match above.filter(|_| selects) {
                Some(at) if selections > 0 => {
                    after(erased, self.erase_paragraph(at, call))?;
                    selections -= 1;
                    if after_input(self.watch(CHANGE, call, changed))?.is_none() {
                        break covered;
                    }
                }
                None if !inside || (covered && selections > 0) => {
                    let under = (covered && selections > 0).then_some(field);
                    let selected = self.erase_by_runner(length.min(MOST_BACKSPACES), &screen, under, erased, call)?;
                    // Backspaces went before these and left text, and no selection took it this time either.
                    if inside && !selected {
                        break covered;
                    }
                    // A caret at the start of the text has nothing before it.
                    let kept = after_input(self.watch(CHANGE, call, changed))?.is_none();
                    if selected {
                        selections -= 1;
                        // A selection that takes nothing takes nothing the next time.
                        if kept {
                            break covered;
                        }
                    }
                    // What a selection left has the caret behind it, where backspaces take it.
                    inside = !selected && (kept || length <= MOST_BACKSPACES);
                }
                _ => break covered,
            }
            erased = true;
        };
        let failure = DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: the field kept the text it had", call.label()));
        Err(if covered { failure.with_hint(UNDER_KEYS) } else { failure }.delivered())
    }

    /// Empties the field for a text that goes in once more, which the runner's keys type then (`AGAIN`).
    fn start_over(&mut self, field: &Filled, call: &Call) -> Outcome<()> {
        self.typing = AGAIN;
        self.clear_field(field, false, call)
    }

    fn erase_paragraph(&mut self, at: Point, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "multi_tap", "x": at.x, "y": at.y, "count": 4 }), call)?;
        // The field has the focus already, so these taps call no keyboard.
        self.settled = self.acted;
        self.send_keys("\u{8}", TYPING_RATE, false, None, Progress { sent: true, ..Progress::default() }, call).map(drop)
    }

    /// Erases with the runner's backspaces, which take what is before the caret. The keyboard on the `screen` leaves for
    /// them, so the runner types what follows too.
    ///
    /// `under` is the field when that keyboard covers it. A caret inside its text leaves text behind the backspaces, which
    /// only a selection takes, and four taps on the field press a key while the keyboard is up. It is away for a moment
    /// after the runner's last key, so the taps go then, and only as long as they all land before it is back
    /// (`STAYS_AWAY`). Answers whether they went.
    fn erase_by_runner(&mut self, backspaces: usize, screen: &RawSnapshot, under: Option<&Filled>, sent: bool, call: &Call) -> Outcome<bool> {
        let up = matches!(screen.keyboard, KeyboardInfo::Visible { .. });
        self.typing.by_runner = true;
        after(sent, self.send_text(&"\u{8}".repeat(backspaces), ERASING_RATE, false, up, None, call))?;
        let last_key = Instant::now();
        let mut selected = false;
        if let Some(field) = under.filter(|_| up) {
            let away = after_input(self.look(call))?;
            let in_time = last_key.elapsed() < STAYS_AWAY;
            let left = field.find(&away).filter(|left| in_time && !shown_text(left).is_empty());
            // A keyboard that is still up, or up again, leaves the field no point.
            if let Some(at) = left.and_then(|left| above_keys(left, &away, away.keyboard)) {
                after_input(self.erase_paragraph(at, call))?;
                selected = true;
            }
        }
        if up {
            after_input(self.keyboard_back(call))?;
        }
        Ok(selected)
    }

    /// How many characters the password field holds, and `None` once it has no focus.
    fn secret_length(&mut self, field: &Filled, call: &Call) -> Outcome<Option<usize>> {
        let capture: Capture = self.read(json!({ "op": "snapshot" }), call)?;
        let length = capture.secret_length(field.point);
        Ok(length.filter(|_| field.find(&capture.into_snapshot(0.0)).is_some()))
    }

    /// Whether the password field empties while the app catches up with the keys.
    fn secret_is_gone(&mut self, field: &Filled, call: &Call) -> Outcome<bool> {
        let gone = call.until(CHANGE, BOUNDS_GAP, || {
            let length = self.secret_length(field, call)?.ok_or_else(|| lost_focus(call))?;
            Ok((length == 0).then_some(()))
        })?;
        Ok(gone.is_some())
    }

    /// Empties the password field that has the focus, and makes sure of it before anything is typed. Backspaces do for a
    /// caret at the end; one inside the text leaves what is after it, which only a selection takes along.
    ///
    /// `sensitive` is about the text to come: a runner that cannot type it says so before the old one is gone.
    fn clear_secret(&mut self, field: &Filled, sensitive: bool, call: &Call) -> Outcome<()> {
        let length = match self.secret_length(field, call)?.ok_or_else(|| lost_focus(call))? {
            0 => LONGEST_SECRET,
            length => length.min(MOST_BACKSPACES),
        };
        let up = matches!(self.look(call)?.keyboard, KeyboardInfo::Visible { .. });
        self.send_text(&"\u{8}".repeat(length), ERASING_RATE, sensitive, up, None, call)?;
        let mut covered = false;
        after_input((|| {
            if up {
                self.keyboard_back(call)?;
            }
            for _ in 0..MOST_SELECTIONS {
                if self.secret_is_gone(field, call)? {
                    return Ok(());
                }
                let screen = self.look(call)?;
                let Some(found) = field.find(&screen).filter(|found| found.secure) else { return Err(lost_focus(call)) };
                // A field that its keyboard covers has nowhere to tap for a selection.
                let Some(at) = above_keys(found, &screen, screen.keyboard) else {
                    covered = matches!(screen.keyboard, KeyboardInfo::Visible { .. });
                    break;
                };
                self.erase_paragraph(at, call)?;
            }
            if self.secret_is_gone(field, call)? {
                return Ok(());
            }
            let failure = DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: the password field could not be emptied", call.label()));
            Err(if covered { failure.with_hint(UNDER_KEYS) } else { failure })
        })())
    }

    /// Replaces what the field that has the focus holds. An app may give the focus to the next field once this one has its
    /// text, and nothing is checked, erased, or typed again from then on.
    fn replace_text(&mut self, screen: &RawSnapshot, point: Point, params: &FillParams, call: &Call) -> Outcome<()> {
        let FillParams { text, sensitive, key_delay_ms, .. } = params;
        let slowly = Some(key_delay_ms.unwrap_or_default().max(SLOW_DELAY_MS));
        let field = Filled::of(screen, point);
        let found = field.find(screen);
        if let Some(found) = found.filter(|found| found.secure) {
            // Dots may be the placeholder or a password.
            let shows_dots = found.placeholder.as_deref().is_some_and(|text| text.chars().all(|char| char == '\u{2022}'));
            return self.replace_secret(&field, !found.hint_showing || shows_dots, params, slowly, call);
        }
        // A field that shows the words of its placeholder may hold them. No key erases them unasked, since an app may leave a
        // field on a backspace that finds it empty. Text that is typed next to them shows that they were there.
        // The field may have moved for its keyboard, which this waits for.
        let shown = self.choose(text, *sensitive, *key_delay_ms, call)?;
        let now = field.find(&shown).map(|now| (now, &shown)).or(found.map(|then| (then, screen)));
        let above = now.and_then(|(field, on)| above_keys(field, on, shown.keyboard));
        if let Some(found) = found.filter(|found| found.hint_showing && text.is_empty()) {
            // The field may hold these words as its text, so they are erased. A selection and one delete do that, where a
            // backspace for each character would be that many on a field that may be empty. Only a field that its keyboard
            // covers gets those backspaces, since no tap selects there. A box of one character, as a code has, gets no key.
            let length = found.value.as_deref().unwrap_or_default().chars().count();
            match above.filter(|_| length > 1) {
                Some(at) => self.erase_paragraph(at, call)?,
                // No tap selects in a field that its keyboard covers.
                None if length > 1 => drop(self.erase_by_runner(length.min(MOST_BACKSPACES), &shown, None, false, call)?),
                None => {}
            }
            return Ok(());
        }
        let old = found.and_then(|found| found.value.as_deref()).unwrap_or_default();
        let may_be_empty = found.is_some_and(|found| found.hint_showing);
        let erase = if may_be_empty { 0 } else { old.chars().count() };
        let mut delay = *key_delay_ms;
        let mut unsure = None;
        // Whether the field showed something else after a key, which tells text that reads like its placeholder from none.
        let mut reacts = false;
        let like_hint = found.and_then(|found| found.placeholder.as_deref()).is_some_and(|hint| reads_like(hint, text));
        let up = matches!(shown.keyboard, KeyboardInfo::Visible { .. });
        // A keyboard on the screen takes each backspace as a tap of its own, and a selection is over sooner than a few. Four
        // taps select one paragraph, at a point of the field that the keyboard leaves free.
        let few = (TAPPED_BACKSPACES + 1..=MOST_BACKSPACES).contains(&erase);
        let selects = few && up && !self.typing.by_runner && !old.contains('\n') && above.is_some();
        // Old text is erased on its own before such a text, so that the first key alone changes what the field shows.
        let at_once = !selects && erase <= MOST_BACKSPACES && (erase == 0 || !like_hint);
        // Whether text stayed behind the backspaces, which the caret was inside then.
        let mut inside = false;
        if at_once {
            // Any other old text goes by the runner's backspaces, as it always did, and the text with them: the keyboard
            // has left by then.
            self.typing.by_runner |= few && up;
            if like_hint {
                reacts = self.enter_watched(text, *sensitive, delay, &field, false, call)?;
            } else {
                self.enter_text(text, erase, *sensitive, delay, Some(&field), call)?;
            }
            match after_input(self.typed(text, old, &field, reacts, call))? {
                Typed::Whole => return Ok(()),
                Typed::Start(held) => return after_input(self.complete(text, &held, &field, params, call)),
                Typed::Nothing => return Err(takes_none(call).delivered()),
                Typed::KeptOld => inside = true,
                Typed::LostKeys => delay = slowly,
                Typed::Unsure(now) => (unsure, delay) = (Some(now), slowly),
            }
            self.typing = AGAIN;
        }
        after(at_once, self.clear_field(&field, inside, call))?;
        after_input((|| {
            loop {
                if like_hint && !reacts {
                    reacts = self.enter_watched(text, *sensitive, delay, &field, true, call)?;
                } else {
                    self.enter_text(text, 0, *sensitive, delay, Some(&field), call)?;
                }
                match self.typed(text, "", &field, reacts, call)? {
                    Typed::Whole => return Ok(()),
                    Typed::Start(held) => return self.complete(text, &held, &field, params, call),
                    // The app shows the same again, so that is the form it gives the text.
                    Typed::Unsure(now) if unsure.as_ref() == Some(&now) => return Ok(()),
                    Typed::Unsure(now) if unsure.is_none() => (unsure, delay) = (Some(now), slowly),
                    Typed::Nothing => return Err(takes_none(call)),
                    Typed::KeptOld | Typed::LostKeys if delay != slowly => delay = slowly,
                    Typed::KeptOld | Typed::LostKeys | Typed::Unsure(_) => return Err(incomplete(call.label())),
                }
                self.start_over(&field, call)?;
            }
        })())
    }

    /// Gives the field the focus and the text. Where iOS corrected what the keys of the screen typed, the field is emptied
    /// and the text goes in once more by the runner's keys, which iOS leaves as they are. A keyboard that offers words
    /// has such a text typed by the runner from the first key, so this is for the one that corrects and offers none.
    fn fill_field(&mut self, screen: RawSnapshot, point: Point, only: Option<&str>, params: &FillParams, call: &Call) -> Outcome<()> {
        let focused = field_at(&screen, point).is_some_and(|at| screen.nodes[at].focused);
        let screen = if focused { screen } else { self.focus(&screen, point, only, call)? };
        after(!focused, self.replace_text(&screen, point, params, call))?;
        let field = Filled::of(&screen, point);
        if after_input(self.is_corrected(&field, &params.text, call))? {
            // Into the emptied field, so that a form the app gives the text is not taken for the text it held before.
            after_input(self.start_over(&field, call))?;
            let screen = after_input(self.look(call))?;
            after_input(self.replace_text(&screen, point, params, call))?;
        }
        Ok(())
    }

    /// Whether iOS made something else of what the keys of the screen typed into the field, or is about to: a word it
    /// would correct at the end of the text goes in once the field loses the focus, which is after the fill. A text with
    /// no letter has no word in it, only marks that iOS may write its own way (`has_smart_marks`).
    fn is_corrected(&mut self, field: &Filled, text: &str, call: &Call) -> Outcome<bool> {
        // A line break at the end sent the text off or left the field, so nothing is typed after it.
        if !self.typing.tapped || !(has_words(text) || has_smart_marks(text)) || text.ends_with('\n') {
            return Ok(false);
        }
        let ends_in_word = has_words(text) && text.chars().next_back().is_some_and(char::is_alphanumeric);
        let corrected = |screen: &RawSnapshot| {
            let Some(found) = field.find(screen).filter(|found| !found.secure) else { return Some(false) };
            let value = found.value.as_deref().unwrap_or_default();
            // The words of a placeholder that the text reads like are what the app makes of the text. The field was seen
            // to take them, and reads as one that holds text since, so the placeholder itself is what tells here.
            let is_form = found.placeholder.as_deref() == Some(value) && reads_like(value, text);
            if value != text && !is_form {
                return Some(true);
            }
            if ends_in_word { keys::replaces_last_word(screen, text) } else { Some(false) }
        };
        Ok(self.watch(REDRAWS, call, corrected)?.unwrap_or(false))
    }

    fn replace_secret(&mut self, field: &Filled, filled: bool, params: &FillParams, slowly: Option<u32>, call: &Call) -> Outcome<()> {
        let FillParams { text, sensitive, key_delay_ms, .. } = params;
        if filled {
            self.clear_secret(field, *sensitive, call)?;
        }
        after(filled, self.choose(text, *sensitive, *key_delay_ms, call))?;
        let typed = self.enter_text(text, 0, *sensitive, *key_delay_ms, Some(field), call);
        after(filled, typed)?;
        after_input((|| {
            for last in [false, true] {
                let Some(held) = self.secret_too_short(text, field, call)? else { return Ok(()) };
                let next: String = text.chars().skip(held).take(1).collect();
                self.enter_text(&next, 0, *sensitive, slowly, Some(field), call)?;
                let changed = call.until(FULL, BOUNDS_GAP, || Ok(Some(self.secret_length(field, call)?).filter(|now| *now != Some(held))))?;
                // A field that is full takes no more, nor does one that lost the focus. Any other lost a key, and a password
                // does not tell which.
                if changed.flatten().is_none() {
                    return Ok(());
                }
                if !last {
                    self.clear_secret(field, *sensitive, call)?;
                    self.typing = AGAIN;
                    self.enter_text(text, 0, *sensitive, slowly, Some(field), call)?;
                }
            }
            Err(incomplete(call.label()))
        })())
    }

    /// Goes on with a text whose start alone the field shows. A field that is full takes not one character more, and then
    /// has all it is going to.
    fn complete(&mut self, text: &str, held: &str, field: &Filled, params: &FillParams, call: &Call) -> Outcome<()> {
        let Kept::Start(rest) = kept(held, "", text) else { return Ok(()) };
        let (next, rest) = rest.split_at(rest.chars().next().map_or(0, char::len_utf8));
        self.enter_text(next, 0, params.sensitive, params.key_delay_ms, Some(field), call)?;
        let changed = |screen: &RawSnapshot| field.find(screen).is_none_or(|found| shown_text(found) != held).then(|| field.find(screen).is_some());
        if self.watch(FULL, call, changed)? != Some(true) {
            return Ok(());
        }
        self.enter_text(rest, 0, params.sensitive, params.key_delay_ms, Some(field), call)?;
        let Typed::Unsure(now) = (match self.typed(text, "", field, false, call)? {
            Typed::Whole => return Ok(()),
            typed => typed,
        }) else {
            return Err(incomplete(call.label()));
        };
        // A key that was lost, or one of a kind that the field drops. All of the text typed anew tells.
        self.start_over(field, call)?;
        let slowly = Some(params.key_delay_ms.unwrap_or_default().max(SLOW_DELAY_MS));
        self.enter_text(text, 0, params.sensitive, slowly, Some(field), call)?;
        match self.typed(text, "", field, false, call)? {
            Typed::Whole => Ok(()),
            Typed::Unsure(again) if again == now => Ok(()),
            _ => Err(incomplete(call.label())),
        }
    }

    /// What became of the text once the app caught up with the keys. An app may well show the new text in a form of its own,
    /// which is no reason to type it again.
    ///
    /// `reacts` says that the field showed something else after a key. One that shows the words of its placeholder then holds
    /// them, as what the app made of the text, and is noted for the reads that follow.
    fn typed(&mut self, text: &str, old: &str, field: &Filled, reacts: bool, call: &Call) -> Outcome<Typed> {
        let mut last: Option<(String, Instant)> = None;
        let mut like_hint = None;
        let settled = |screen: &RawSnapshot| {
            let Some(found) = field.find(screen).filter(|found| !found.secure) else { return Some(Typed::Whole) };
            let now = shown_text(found);
            let value = found.value.as_deref().unwrap_or_default();
            if reacts && found.hint_showing && reads_like(value, text) {
                like_hint = screen.nodes.iter().position(|node| std::ptr::eq(node, found)).map(|at| Naming::of(screen, at));
                return Some(Typed::Whole);
            }
            // The text may be the words of the placeholder.
            if value == text {
                return Some(Typed::Whole);
            }
            match &last {
                Some((value, since)) if value == now => {
                    let typed = compare(now, old, text);
                    let limit = if typed == Typed::Nothing { TAKES_NONE } else { CAUGHT_UP };
                    (since.elapsed() >= limit).then_some(typed)
                }
                _ => {
                    last = Some((now.to_owned(), Instant::now()));
                    None
                }
            }
        };
        let typed = self.watch(FOCUS + TAKES_NONE, call, settled)?.unwrap_or(Typed::Whole);
        self.holds_text = like_hint;
        Ok(typed)
    }

    /// How many characters a password field holds when they are fewer than were typed. An empty one was sent off, or does
    /// not say.
    fn secret_too_short(&mut self, text: &str, field: &Filled, call: &Call) -> Outcome<Option<usize>> {
        let all = text.trim_end_matches('\n').chars().count();
        let mut last: Option<(usize, Instant)> = None;
        let settled = call.until(FOCUS, BOUNDS_GAP, || {
            let Some(held) = self.secret_length(field, call)?.filter(|held| *held < all) else { return Ok(Some(None)) };
            match last {
                Some((length, since)) if length == held => Ok((since.elapsed() >= CAUGHT_UP).then_some(Some(held).filter(|held| *held > 0))),
                _ => {
                    last = Some((held, Instant::now()));
                    Ok(None)
                }
            }
        })?;
        Ok(settled.flatten())
    }

    /// The screen with the keyboard to put away, waited for while one may still be on its way. A field that has the focus
    /// calls one. So may the last input while it is new: a screen that gives a field the focus as it comes in shows its
    /// keyboard after that, and would cover what the caller goes on to tap. Typed text and a dismissal call none.
    fn keyboard_to_dismiss(&mut self, call: &Call) -> Outcome<Option<RawSnapshot>> {
        let settled = self.acted.is_some() && self.settled == self.acted;
        let acted = self.acted.filter(|_| !settled);
        let mut last: Option<RawSnapshot> = None;
        let found = call.until(CALLS_KEYBOARD, BOUNDS_GAP, || {
            let screen = self.look(call)?;
            if matches!(screen.keyboard, KeyboardInfo::Visible { .. }) {
                return Ok(Some(Some(screen)));
            }
            let fields = |node: &RawNode| tree::takes_text(&node.role) && !node.on_keyboard && !node.rect.is_empty();
            let calls = !settled && in_focus(&screen).is_some_and(|at| fields(&screen.nodes[at]));
            let quiet = last.as_ref().is_some_and(|last| last.nodes == screen.nodes);
            let may_come = acted.is_some_and(|acted| may_call_keyboard(acted.elapsed(), quiet, screen.nodes.iter().any(fields)));
            last = Some(screen);
            Ok((!calls && !may_come).then_some(None))
        })?;
        Ok(found.flatten())
    }

    fn put_keyboard_away(&mut self, call: &Call) -> Outcome<()> {
        let Some(screen) = self.keyboard_to_dismiss(call)? else { return Ok(()) };
        let KeyboardInfo::Visible { frame } = screen.keyboard else { return Ok(()) };
        let gone = |screen: &RawSnapshot| (!matches!(screen.keyboard, KeyboardInfo::Visible { .. })).then_some(());
        let mut sent = false;
        // In a web page the first press can go to a keyboard that already counts as hidden.
        for _ in 0..2 {
            match after(sent, self.act(json!({ "op": "toggle_keyboard" }), call)) {
                Ok(_) if after_input(self.watch(CHANGE, call, gone))?.is_some() => return Ok(()),
                Ok(_) => sent = true,
                Err(failure) if failure.code == DriverErrorCode::UnsupportedCapability => break,
                Err(failure) => return Err(failure),
            }
        }
        let closes = |node: &&RawNode| {
            let label = node.label.as_deref().unwrap_or_default().to_lowercase();
            let hides = matches!(label.as_str(), "hide keyboard" | "dismiss keyboard");
            // The return key can say "done" too, and submits a form.
            let done = label == "done" && node.role == "Button" && !node.on_keyboard && (node.rect.y + node.rect.height - frame.y).abs() < 60.0;
            node.enabled && !node.rect.is_empty() && (hides || done)
        };
        if let Some(button) = screen.nodes.iter().find(closes) {
            after(sent, self.touch(button.rect.center(), call))?;
            sent = true;
            if after_input(self.watch(CHANGE, call, gone))?.is_some() {
                return Ok(());
            }
        }
        // React Native takes the focus from a field when a touch on the scroller around it ends on nothing that handles it.
        if let Some(from) = nudge_start(&screen, frame) {
            after(sent, self.stroke(from, Point { x: from.x - NUDGE, y: from.y }, 0, 100, call))?;
            sent = true;
            if after_input(self.watch(CHANGE, call, gone))?.is_some() {
                return Ok(());
            }
        }
        if let Some(from) = drag_start(&screen, frame) {
            let to = Point { x: from.x, y: screen.viewport.height - 8.0 };
            after(sent, self.stroke(from, to, 0, 300, call))?;
            sent = true;
            if after_input(self.watch(CHANGE, call, gone))?.is_some() {
                return Ok(());
            }
        }
        let failure = DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: this screen has no way to hide the keyboard", call.label()));
        after(sent, Err(failure.with_hint("press Enter, or tap an empty part of the screen")))
    }

    /// Swipes over the screen without a target.
    fn stroke(&mut self, from: Point, to: Point, hold_ms: u32, duration_ms: u32, call: &Call) -> Outcome<()> {
        // A list that coasts goes further than the step, and a row can go past between two of them.
        let slows = hold_ms == 0 && duration_ms >= STEP_MS;
        let request =
            json!({ "op": "drag", "x": from.x, "y": from.y, "toX": to.x, "toY": to.y, "holdMs": hold_ms, "durationMs": duration_ms.max(1), "slows": slows });
        self.act(request, call).map(drop)
    }

    /// The screen as a PNG, or as a JPEG of a quality from 0 to 1.
    fn image(&mut self, jpeg: Option<f64>, call: &Call) -> Outcome<Vec<u8>> {
        Ok(self.client.send(Effect::Read, json!({ "op": "screenshot", "jpeg": jpeg }), call)?.blob)
    }

    /// Ends the recording on the device and copies its file here, whole or not at all. The runner keeps the file until it
    /// is told to drop it, so all of this can be asked again.
    fn fetch_video(&mut self, path: &Path, call: &Call) -> Outcome<VideoStopResult> {
        let recorded: Recorded = self.read(json!({ "op": "video_stop" }), call)?;
        let scratch = scratch(path);
        let copied = (|| {
            let mut file = std::fs::File::create(&scratch).map_err(|error| unwritable(path, &error))?;
            let mut offset = 0;
            while offset < recorded.bytes {
                let request = json!({ "op": "video_read", "offset": offset, "length": VIDEO_PART.min(recorded.bytes - offset) });
                let part = self.client.send(Effect::Read, request, call)?.blob;
                if part.is_empty() {
                    return Err(DriverFailure::engine(format!(
                        "{}: the recording on the device ends after {offset} of {} bytes",
                        call.label(),
                        recorded.bytes
                    )));
                }
                file.write_all(&part).map_err(|error| unwritable(path, &error))?;
                offset += part.len();
            }
            drop(file);
            std::fs::rename(&scratch, path).map_err(|error| unwritable(path, &error))
        })();
        if copied.is_err() {
            let _ = std::fs::remove_file(&scratch);
        }
        copied.map(|()| VideoStopResult { path: path.to_string_lossy().into_owned(), duration_ms: recorded.duration_ms })
    }
}

/// What the runner answers to `video_stop`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recorded {
    duration_ms: f64,
    bytes: usize,
}

fn unwritable(path: &Path, error: &std::io::Error) -> DriverFailure {
    DriverFailure::engine(format!("the recording could not be written to {}: {error}", path.display()))
}

/// Where a recording goes: a file of its own in a folder that is there.
fn video_file(path: &str) -> Outcome<PathBuf> {
    let path = PathBuf::from(path);
    if !path.is_absolute() || !path.parent().is_some_and(Path::is_dir) {
        return Err(DriverFailure::invalid_argument(format!("{} is not an absolute path in a directory that exists", path.display())));
    }
    if path.is_dir() {
        return Err(DriverFailure::invalid_argument(format!("{} is a directory", path.display())));
    }
    Ok(path)
}

/// The text field at a point: the innermost, or the one with the focus around it.
fn field_at(screen: &RawSnapshot, point: Point) -> Option<usize> {
    let nodes = &screen.nodes;
    let at = nodes.iter().rposition(|node| tree::takes_text(&node.role) && node.rect.contains(point))?;
    let ends = subtree_ends(nodes);
    // Safari's address field has another inside it, which never gets the focus.
    let around = |outer: &usize| nodes[*outer].focused && tree::takes_text(&nodes[*outer].role) && at < ends[*outer];
    Some((0..at).rfind(around).unwrap_or(at))
}

/// Whether the field is one of a row of boxes that a code may be spread over: about as wide as it is high, which holds a
/// character or two, with another text field beside it on its line.
fn has_next_in_row(screen: &RawSnapshot, at: usize) -> bool {
    let first = screen.nodes[at].rect;
    let beside = |node: &RawNode| {
        let rect = node.rect;
        tree::takes_text(&node.role) && !rect.is_empty() && !rect.overlaps(&first) && (rect.center().y - first.center().y).abs() < first.height / 2.0
    };
    tree::takes_text(&screen.nodes[at].role) && first.width < first.height * 2.0 && screen.nodes.iter().any(beside)
}

/// What has the focus, other than a key of the keyboard.
fn in_focus(screen: &RawSnapshot) -> Option<usize> {
    screen.nodes.iter().rposition(|node| node.focused && !node.on_keyboard)
}

/// The app an element is of: a system alert is SpringBoard's, over the app that the screen is about.
fn app_of(screen: &RawSnapshot, at: Option<usize>) -> Option<&str> {
    at.and_then(|at| screen.nodes[at].bundle_id.as_deref()).or(screen.app_bundle_id.as_deref())
}

/// What an element is called, which it keeps while it moves and its text changes.
#[derive(Debug, PartialEq)]
struct Naming {
    app: Option<String>,
    role: String,
    identifier: Option<String>,
    label: Option<String>,
    placeholder: Option<String>,
    /// Its place among the elements of its app that are called the same.
    position: usize,
}

impl Naming {
    fn of(screen: &RawSnapshot, at: usize) -> Self {
        let nodes = &screen.nodes;
        let node = &nodes[at];
        let alike = |other: &&RawNode| {
            other.bundle_id == node.bundle_id
                && other.role == node.role
                && other.identifier == node.identifier
                && other.label == node.label
                && other.placeholder == node.placeholder
        };
        Self {
            app: app_of(screen, Some(at)).map(str::to_owned),
            role: node.role.clone(),
            identifier: node.identifier.clone(),
            label: node.label.clone(),
            placeholder: node.placeholder.clone(),
            position: nodes[..at].iter().filter(alike).count(),
        }
    }
}

/// The field that a text goes into, told from every other one for as long as it keeps the focus.
#[derive(PartialEq)]
struct Filled {
    app: Option<String>,
    /// What had the focus when the text was typed: the field, or something around it.
    holder: Option<Naming>,
    point: Point,
}

impl Filled {
    fn of(screen: &RawSnapshot, point: Point) -> Self {
        let holder = in_focus(screen);
        let app = app_of(screen, holder.or_else(|| field_at(screen, point)));
        Self { app: app.map(str::to_owned), holder: holder.map(|at| Naming::of(screen, at)), point }
    }

    /// The field on a later screen, and `None` once something else has the focus, or nothing.
    fn find<'a>(&self, screen: &'a RawSnapshot) -> Option<&'a RawNode> {
        if Self::of(screen, self.point) == *self { active_field(screen, self.point) } else { None }
    }
}

/// Marks the field that was seen to take the text it shows, and answers whether it still shows the words of its
/// placeholder. One that shows other words, or is gone, may be empty the next time it shows them.
fn keep_text(screen: &mut RawSnapshot, field: &Naming) -> bool {
    let shows = |at: &usize| screen.nodes[*at].hint_showing && screen.nodes[*at].value.is_some() && Naming::of(screen, *at) == *field;
    let found = (0..screen.nodes.len()).find(shows);
    found.map(|at| screen.nodes[at].hint_showing = false).is_some()
}

fn takes_none(call: &Call) -> DriverFailure {
    DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: the field took none of the text", call.label()))
        .with_hint("check what the field accepts, and fill it with that")
}

/// Whether the field at a point is the one a text is for. A secret goes to that alone, and only while it still hides it.
fn is_meant(screen: &RawSnapshot, point: Point, params: &FillParams) -> bool {
    let Some(target) = &params.target else { return true };
    let nodes = &screen.nodes;
    let Some(found) = target.find(nodes, screen.app_bundle_id.as_deref()).filter(|found| found.rect.contains(point)) else { return false };
    if !params.sensitive {
        return true;
    }
    let Some(field) = field_at(screen, point) else { return !tree::takes_text(&target.role) };
    let ends = subtree_ends(nodes);
    let holds = |outer: usize, inner: usize| (outer..ends[outer]).contains(&inner);
    let is_same = nodes.iter().position(|node| std::ptr::eq(node, found)).is_some_and(|at| holds(at, field) || holds(field, at));
    (is_same || !tree::takes_text(&target.role)) && (nodes[field].secure || target.role != "SecureTextField")
}

/// Where a part of a text stands in the whole of it, for a failure that says how much was typed.
#[derive(Clone, Copy, Default)]
struct Progress {
    /// The keys that went out before this part, the backspaces among them.
    keys: usize,
    /// How many backspaces come before the text.
    erase: usize,
    /// How many characters the text has.
    of: usize,
    /// A key before this part was tapped on the keyboard on the screen.
    tapped: bool,
    /// Input went out before this part: a key of the text, or the taps that selected what it replaces.
    sent: bool,
}

/// What helps a fill that could not empty a field under its keyboard: the caret is inside the old text there, and no
/// tap selects what is behind it.
const UNDER_KEYS: &str = "scroll the field out from under its keyboard first";

/// Whether a text has anything in it that iOS corrects: it has a letter. A number, a date or a code has none.
fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

/// Whether a text has marks that iOS writes another way when the keys of the screen type them, with a letter beside
/// them or without: a straight quote becomes a typographic one, two spaces a full stop and a space, two hyphens a dash,
/// and three full stops one character. The test iPhone did the first two in a field with autocorrection off as well,
/// and what it made of them reads like the text that was typed.
fn has_smart_marks(text: &str) -> bool {
    text.contains(['\'', '"']) || ["  ", "--", "..."].iter().any(|marks| text.contains(marks))
}

/// The failure of a text that the app closed the keyboard on. How long a secret is, and how much of it the app took, is
/// not for a report.
fn keyboard_left(call: &Call, sensitive: bool, typed: usize, of: usize) -> DriverFailure {
    let (when, hint) = if sensitive {
        ("before all of the text was typed".to_owned(), "check what the app does with a part of the text, such as submit the form")
    } else {
        (format!("after {typed} of {of} characters, and the rest was not typed"), "check what the app does once it has that much, such as submit the form")
    };
    DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: the app closed the keyboard {when}", call.label())).with_hint(hint).delivered()
}

fn lost_focus(call: &Call) -> DriverFailure {
    DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: the field lost the focus while its text was replaced", call.label()))
}

/// The field that has the focus. A field may move as the keyboard comes up, so the point it was tapped at comes second.
fn active_field(screen: &RawSnapshot, point: Point) -> Option<&RawNode> {
    screen.nodes.iter().rfind(|node| node.focused && tree::takes_text(&node.role)).or_else(|| field_at(screen, point).map(|at| &screen.nodes[at]))
}

/// What a field holds; a placeholder is nothing.
fn shown_text(field: &RawNode) -> &str {
    field.value.as_deref().filter(|_| !field.hint_showing).unwrap_or_default()
}

/// The middle of the part of a field that shows above the `keyboard`, and `None` for a field that the keyboard covers:
/// a tap there would press a key. What shows is what the screen that the field was read `on` and the scrollers around
/// it there leave of it: the middle of a field that a scroller cuts off is beside the scroller, on something else.
fn above_keys(field: &RawNode, on: &RawSnapshot, keyboard: KeyboardInfo) -> Option<Point> {
    let shown = tree::shown_rect(&on.nodes, field.index as usize, on.viewport);
    let bottom = match keyboard {
        KeyboardInfo::Visible { frame } if frame.overlaps(&shown) => frame.y,
        _ => shown.y + shown.height,
    };
    let above = Rect { height: bottom - shown.y, ..shown };
    (!above.is_empty()).then(|| above.center())
}

/// What a field that should hold `text` alone has in it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Typed {
    /// All of the text, or what the app made of it.
    Whole,
    /// The start of the text, which this is.
    Start(String),
    /// The end of the old text after it, or the old text alone.
    KeptOld,
    /// Only some of the text, or all of it in another order.
    LostKeys,
    Nothing,
    /// This, which is either the form the app gives the text or what is left of it.
    Unsure(String),
}

fn compare(now: &str, old: &str, text: &str) -> Typed {
    // A line break at the end sends the text off, or leaves the field.
    let (typed, text) = (text, text.trim_end_matches('\n'));
    if now == text {
        return Typed::Whole;
    }
    if now.is_empty() {
        return if text.len() < typed.len() || text.trim().is_empty() { Typed::Whole } else { Typed::Nothing };
    }
    if now.strip_prefix(text).is_some_and(|rest| old.ends_with(rest)) {
        return Typed::KeptOld;
    }
    match kept(now, old, text) {
        Kept::Whole => Typed::Whole,
        Kept::Unsure => Typed::Unsure(now.to_owned()),
        Kept::Old => Typed::KeptOld,
        Kept::Start(_) => Typed::Start(now.to_owned()),
        Kept::Part => Typed::LostKeys,
    }
}

/// Everything the alert on the screen says, since the next one may have the same title. Empty when none is up.
fn alert_text(screen: &RawSnapshot) -> Vec<(&str, Option<&str>)> {
    let nodes = &screen.nodes;
    let alert = tree::question(nodes).map(|at| &nodes[at..subtree_ends(nodes)[at]]).unwrap_or_default();
    alert.iter().map(|node| (node.role.as_str(), node.label.as_deref())).collect()
}

/// Where the target is in the nodes of a screen.
fn listed(target: &NodeTarget, screen: &RawSnapshot) -> Option<usize> {
    let found = target.find(&screen.nodes, screen.app_bundle_id.as_deref())?;
    screen.nodes.iter().position(|node| std::ptr::eq(node, found))
}

/// Where a touch goes on the node at `at` of a screen once it is at `there`: the point of it that a tap aims at, moved as
/// the node has moved since it was read.
fn ahead(screen: &RawSnapshot, at: usize, there: Rect) -> Point {
    let (tap, read) = (tree::tap_point(&screen.nodes, at, screen.viewport), screen.nodes[at].rect);
    Point { x: tap.x + there.x - read.x, y: tap.y + there.y - read.y }
}

/// Whether accessibility can be asked what lies at a point of this screen. A point is asked about as the app has it, which
/// is as the screen has it only while it stands upright, and the frames of the home screen are turned once read.
fn asks_about(screen: &RawSnapshot) -> bool {
    screen.orientation == Orientation::Portrait && screen.app_bundle_id.as_deref() != Some(SPRINGBOARD)
}

fn has_focus(screen: &RawSnapshot) -> Option<()> {
    let shown = matches!(screen.keyboard, KeyboardInfo::Visible { .. });
    (shown || in_focus(screen).is_some()).then_some(())
}

/// Waits until the app is in front, or behind nothing but a system alert.
fn wait_for_front(client: &mut Client, bundle_id: &str, call: &Call) -> Outcome<Front> {
    let started = Instant::now();
    let front = call.until(LAUNCH, Duration::from_millis(15), || {
        let front: Front = client.send(Effect::Read, json!({ "op": "foreground_app" }), call)?.read()?;
        if front.bundle_id == bundle_id {
            return Ok(Some(front));
        }
        // SpringBoard is in front while the app opens too, when the app already says it is in the foreground.
        if front.bundle_id != SPRINGBOARD || started.elapsed() <= ALERT_AT_LAUNCH {
            return Ok(None);
        }
        // Neither may answer while the two change places, which is no alert.
        let screen = client.send(Effect::Read, json!({ "op": "snapshot" }), call).and_then(|reply| reply.read::<Capture>());
        let covered: Front = client.send(Effect::Read, json!({ "op": "foreground_app", "app": bundle_id }), call)?.read()?;
        let alert = screen.is_ok_and(|screen| tree::alert(&screen.into_snapshot(0.0).nodes).is_some());
        Ok(Some(covered).filter(|covered| alert && covered.bundle_id == bundle_id))
    })?;
    front.ok_or_else(|| {
        DriverFailure::new(DriverErrorCode::AppNotOpen, format!("{}: {bundle_id} started and did not come to the front", call.label()))
            .with_hint("the app may have crashed as it started")
    })
}

/// The requests that the runner types a text in. The first key goes `alone` for a keyboard that leaves at it. When there is
/// a look before `each`, so does every character, and the backspaces before the text go as one: they spell nothing.
fn key_requests(text: &str, alone: bool, each: bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(key) = rest.chars().next().map(char::len_utf8) {
        let backspaces = rest.len() - rest.trim_start_matches('\u{8}').len();
        let end = match (alone && parts.is_empty(), each) {
            (true, _) => key,
            (false, true) => key.max(backspaces),
            (false, false) => rest.len(),
        };
        let (part, after) = rest.split_at(end);
        parts.push(part);
        rest = after;
    }
    parts
}

/// Splits text into parts of `most` characters or fewer, after a space when there is one, so that no accent or joined emoji
/// is torn from its letter.
fn split_text(text: &str, most: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some((limit, _)) = rest.char_indices().nth(most) {
        let at = rest[..limit].rfind(char::is_whitespace).map_or(limit, |space| space + rest[space..].chars().next().map_or(1, char::len_utf8));
        let (part, after) = rest.split_at(at);
        parts.push(part);
        rest = after;
    }
    if !rest.is_empty() {
        parts.push(rest);
    }
    parts
}

/// The size of a PNG, from its header.
fn image_size(data: &[u8]) -> Option<(u32, u32)> {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let word = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    Some((word(16)?, word(20)?))
}

/// Says whether a point is free for a touch that is to press nothing: in a scroller, on no control.
fn free_points(screen: &RawSnapshot) -> impl Fn(Point) -> bool {
    let nodes = &screen.nodes;
    let scrollers: Vec<Rect> = nodes.iter().filter(|node| node.scrollable && !node.on_keyboard).map(|node| node.rect).collect();
    let control =
        |node: &&RawNode| !node.on_keyboard && (tree::takes_text(&node.role) || matches!(node.role.as_str(), "Button" | "Switch" | "Slider" | "Link"));
    let controls: Vec<Rect> = nodes.iter().filter(control).map(|node| node.rect).collect();
    move |point: Point| scrollers.iter().any(|rect| rect.contains(point)) && !controls.iter().any(|rect| rect.contains(point))
}

/// A free point to start a drag from that pushes the keyboard down, as near above it as there is one.
fn drag_start(screen: &RawSnapshot, keyboard: Rect) -> Option<Point> {
    let free = free_points(screen);
    (1..12)
        .map(|step| keyboard.y - 16.0 * f64::from(step))
        .take_while(|y| *y > screen.viewport.height * 0.15)
        .flat_map(|y| [0.5, 0.25, 0.75, 0.1, 0.9].map(|x| Point { x: screen.viewport.width * x, y }))
        .find(|point| free(*point))
}

/// A free point for a short touch sideways, both ends of it, as near the middle of what shows above the keyboard as there
/// is one: what rides on the keyboard, such as the field of a chat, is next to it.
fn nudge_start(screen: &RawSnapshot, keyboard: Rect) -> Option<Point> {
    let free = free_points(screen);
    let (top, bottom) = (screen.viewport.height * 0.15, keyboard.y - 24.0);
    let middle = (top + bottom) / 2.0;
    (0..12)
        .map(|step| 24.0 * f64::from(step))
        .flat_map(|away| [middle - away, middle + away])
        .filter(|y| (top..bottom).contains(y))
        .flat_map(|y| [0.5, 0.35, 0.65, 0.2, 0.8].map(|x| Point { x: screen.viewport.width * x, y }))
        .find(|point| free(*point) && free(Point { x: point.x - NUDGE, y: point.y }))
}

impl MobileSession for Session {
    /// The runner stays, so the next session on the device starts in a millisecond; it ends itself when none comes. A
    /// recording that nobody stopped would go on in it, and the next session ends one that is still there.
    fn close(&mut self, call: &Call) -> Outcome<()> {
        if self.video.is_some() {
            let _ = self.discard_video(&call.cleanup(DROPPED));
        }
        Ok(())
    }

    fn open_app(&mut self, params: &AppOpenParams, call: &Call) -> Outcome<ForegroundAppInfo> {
        let Some(bundle_id) = params.bundle_id.as_deref() else {
            let url = params.url.as_deref().ok_or_else(|| DriverFailure::invalid_argument(format!("{}: bundleId or url is needed", call.label())))?;
            self.act(json!({ "op": "open_url", "url": url }), call)?;
            // The app that takes the link is not known before it is in front.
            let front: Front = after_input(self.read(json!({ "op": "foreground_app" }), call))?;
            return Ok(front.into());
        };
        let fresh = params.relaunch || !params.arguments.is_empty() || !params.environment.is_empty();
        let mut acted = false;
        let mut linked = false;
        if fresh || params.url.is_none() {
            linked = self.host.launch(params, bundle_id, call)?;
            acted = true;
        }
        if let Some(url) = params.url.as_deref().filter(|_| !linked) {
            let opened = self.act(json!({ "op": "open_url", "url": url, "app": bundle_id }), call);
            after(acted, opened)?;
        }
        self.app = Some(bundle_id.to_owned());
        self.behind = None;
        self.client.restore.clone_from(&self.app);
        let front = after_input(wait_for_front(&mut self.client, bundle_id, call))?;
        // An app answers accessibility once its first screen is up, and loses a tap that comes before.
        after_input(self.read_tree(json!({ "op": "snapshot", "levels": 2 }), call))?;
        // A first screen may give a field the focus as it comes in, and its keyboard shows after that.
        self.acted = Some(Instant::now());
        Ok(front.into())
    }

    fn close_app(&mut self, bundle_id: &str, call: &Call) -> Outcome<()> {
        let ended = self.host.terminate(bundle_id, call);
        // A runner that has to start again for the wait would bring back the app it still has to restore.
        self.forget(bundle_id, ended)?;
        self.wait_until_left(bundle_id, call)
    }

    fn install_app(&mut self, params: &AppInstallParams, call: &Call) -> Outcome<InstalledAppInfo> {
        self.host.install(params, call)
    }

    fn uninstall_app(&mut self, bundle_id: &str, call: &Call) -> Outcome<bool> {
        let removed = self.host.uninstall(bundle_id, call);
        self.forget(bundle_id, removed)
    }

    fn list_apps(&mut self, call: &Call) -> Outcome<Vec<InstalledAppInfo>> {
        self.host.list_apps(call)
    }

    fn clear_app_data(&mut self, _bundle_id: &str, call: &Call) -> Outcome<()> {
        Err(unsupported(call, "an iPhone gives no access to an app's data; reinstall the app instead"))
    }

    fn foreground_app(&mut self, call: &Call) -> Outcome<Option<ForegroundAppInfo>> {
        let mut front: Front = self.read(json!({ "op": "foreground_app" }), call)?;
        if front.bundle_id == SPRINGBOARD {
            // An alert puts SpringBoard in front of the app. An app that leaves for the home screen says for a moment that it is
            // still there, so the alert decides.
            let known = self.app.clone();
            if known.is_none() || tree::alert(&self.capture(None, call)?.nodes).is_none() {
                return Ok(None);
            }
            front = self.read(json!({ "op": "foreground_app", "app": known }), call)?;
            if front.bundle_id == SPRINGBOARD {
                return Ok(None);
            }
        }
        Ok(Some(front.into()))
    }

    fn snapshot(&mut self, params: &SnapshotParams, call: &Call) -> Outcome<RawSnapshot> {
        let mut screen = self.sight(true, call)?;
        let behind = self.behind(&screen);
        if params.interactive_only {
            tree::keep_interactive(&mut screen.nodes);
        }
        if let Some((app, mut nodes)) = behind {
            if params.interactive_only {
                tree::keep_interactive(&mut nodes);
            }
            put_behind(&mut screen.nodes, nodes, &app);
        }
        Ok(screen)
    }

    /// An iPhone has no way to fix its status bar, and shows its own.
    fn screenshot(&mut self, _params: &ScreenshotParams, call: &Call) -> Outcome<ScreenshotResult> {
        let data = self.image(None, call)?;
        let (width, height) = image_size(&data).ok_or_else(|| DriverFailure::engine(format!("{}: the runner sent no image", call.label())))?;
        Ok(ScreenshotResult { data, width, height, scale: self.scale })
    }

    fn settle(&mut self, params: &SettleParams, call: &Call) -> Outcome<SettleResult> {
        wait_until_still(params, call, || Thumbnail::from_jpeg(&self.image(Some(MOTION_QUALITY), call)?))
    }

    fn tap(&mut self, params: &TapParams, call: &Call) -> Outcome<()> {
        let Some(system) = params.target.as_ref().filter(|target| target.bundle_id.as_deref() == Some(SPRINGBOARD)) else {
            let point = self.aim(params.point, params.target.as_ref(), call)?;
            return self.touch(point, call);
        };
        let (point, asked, _) = self.placed(system, 1, call)?;
        self.touch(point, call)?;
        // iOS takes no press on a banner that is still coming in, so one that stayed where it was is pressed once more.
        // Nothing else of SpringBoard's is asked about: an alert button would pay for a read of the home screen.
        if tree::is_on_banner(&asked, point) && after_input(self.keeps_banner(point, &asked, call))? {
            after_input(self.touch(point, call))?;
        }
        after_input(self.leave_alert(&asked, point, call))
    }

    fn multi_tap(&mut self, params: &MultiTapParams, call: &Call) -> Outcome<()> {
        let count = params.count.max(1);
        let point = match &params.target {
            Some(target) => self.placed(target, count, call)?.0,
            None => params.point,
        };
        // The runner taps on after the call is over, under whatever the test does next, and answers nothing until it is done.
        let (needs, left) = (TAP_EVERY * count, call.remaining());
        if needs > left {
            let short =
                format!("{}: {count} taps can take {} ms on this device, and {} ms of the timeout are left", call.label(), needs.as_millis(), left.as_millis());
            return Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, short).with_hint("raise the timeout"));
        }
        self.act(json!({ "op": "multi_tap", "x": point.x, "y": point.y, "count": count }), call).map(drop)
    }

    fn long_press(&mut self, params: &LongPressParams, call: &Call) -> Outcome<()> {
        let point = self.aim(params.point, params.target.as_ref(), call)?;
        self.act(json!({ "op": "long_press", "x": point.x, "y": point.y, "holdMs": params.duration_ms }), call).map(drop)
    }

    fn swipe(&mut self, params: &SwipeParams, call: &Call) -> Outcome<()> {
        let outcome = self.stroke(params.from, params.to, 0, params.duration_ms, call);
        self.coasts_until = Some(Instant::now() + COASTS);
        outcome
    }

    fn drag(&mut self, params: &DragParams, call: &Call) -> Outcome<()> {
        let from = self.aim(params.from, params.target.as_ref(), call)?;
        let outcome = self.stroke(from, params.to, params.hold_ms, params.duration_ms, call);
        self.coasts_until = Some(Instant::now() + COASTS);
        outcome
    }

    fn fill(&mut self, params: &FillParams, call: &Call) -> Outcome<()> {
        let (point, moves) = match &params.target {
            Some(target) => self.placed(target, 1, call).map(|(point, _, moves)| (point, moves))?,
            None => (params.point, false),
        };
        let only = match (params.sensitive, moves) {
            (true, _) => Some("a secret goes to no other field"),
            (false, true) => Some("the element never stops, so the field that took the tap may not be it"),
            (false, false) => None,
        };
        let screen = self.look(call)?;
        if !is_meant(&screen, point, params) {
            let why = format!("{}: another element took the place of the field, or it no longer hides its text", call.label());
            return Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, why).with_hint("wait until the form is ready before the fill"));
        }
        self.typing = Typing::default();
        self.fill_field(screen, point, only, params, call)
    }

    fn type_text(&mut self, params: &TypeParams, call: &Call) -> Outcome<()> {
        if params.text.is_empty() {
            return Ok(());
        }
        self.need_focus(call)?;
        let TypeParams { text, sensitive, key_delay_ms } = params;
        self.typing = Typing::default();
        let screen = self.choose(text, *sensitive, *key_delay_ms, call)?;
        // A secret is for the field that has the focus as its first key goes out.
        let holds = |at: &usize| *sensitive && tree::takes_text(&screen.nodes[*at].role);
        let field = in_focus(&screen).filter(holds).map(|at| Filled::of(&screen, screen.nodes[at].rect.center()));
        let is_code = !sensitive && (2..=CODE_LENGTH).contains(&text.len()) && text.chars().all(|char| char.is_ascii_alphanumeric());
        let typed = if is_code { self.enter_code(text, *key_delay_ms, call)? } else { 0 };
        after(typed > 0, self.enter_text(&text[typed..], 0, *sensitive, *key_delay_ms, field.as_ref(), call))
    }

    fn press_key(&mut self, params: &PressKeyParams, call: &Call) -> Outcome<()> {
        let key = match params.key {
            Key::Enter => "\n",
            Key::Backspace => "\u{8}",
            _ => return self.act(json!({ "op": "press_key", "key": params.key }), call).map(drop),
        };
        self.need_focus(call)?;
        self.send_keys(key, TYPING_RATE, false, None, Progress::default(), call).map(drop)
    }

    fn dismiss_keyboard(&mut self, call: &Call) -> Outcome<()> {
        self.put_keyboard_away(call)?;
        self.settled = self.acted;
        Ok(())
    }

    /// Presses the navigation bar's back button, or swipes from the left edge where there is none. A screen inside another
    /// has a bar of its own, and the last one is of the screen in front.
    fn back(&mut self, call: &Call) -> Outcome<()> {
        // UIKit drops a tap on the button, and a swipe from the edge, while an alert that was just answered still leaves or a
        // screen still comes in. Accessibility lists the button all the while as if it took one.
        self.come_in(call)?;
        let screen = self.look(call)?;
        let nodes = &screen.nodes;
        let named = nodes.iter().rfind(|node| node.identifier.as_deref() == Some("BackButton") && node.hittable);
        let leading = || {
            let bar = nodes.iter().rposition(|node| node.role == "NavigationBar" && !node.rect.is_empty())?;
            nodes[bar..subtree_ends(nodes)[bar]]
                .iter()
                .find(|node| node.role == "Button" && node.hittable && node.rect.center().x < screen.viewport.width / 4.0)
        };
        if let Some(button) = named.or_else(leading) {
            return self.touch(button.rect.center(), call);
        }
        let y = screen.viewport.height / 2.0;
        self.stroke(Point { x: 1.0, y }, Point { x: screen.viewport.width * 0.8, y }, 0, 250, call)
    }

    fn home(&mut self, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "home" }), call)?;
        // The app stays in front until it has shrunk into its icon. iOS takes no home press under a system alert, which puts
        // SpringBoard in front as the home screen does.
        let left = call.until(CHANGE, BOUNDS_GAP, || Ok(self.foreground_app(call)?.is_none().then_some(())));
        if after_input(left)?.is_some() {
            self.client.restore = None;
            return Ok(());
        }
        Err(DriverFailure::engine(format!("{}: the app stayed in front", call.label())).with_hint("answer the system alert first, if one is up").delivered())
    }

    fn press_button(&mut self, button: HardwareButton, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "press_button", "button": button }), call).map(drop)
    }

    fn alert(&mut self, action: AlertAction, call: &Call) -> Outcome<()> {
        let up = |screen: &RawSnapshot| tree::question(&screen.nodes).map(|at| (at, screen.clone()));
        let Some((at, screen)) = self.watch(ALERT, call, up)? else {
            return Err(DriverFailure::new(DriverErrorCode::ElementNotFound, format!("{}: no alert is on the screen", call.label())).retryable());
        };
        let alert = &screen.nodes[at..subtree_ends(&screen.nodes)[at]];
        let buttons: Vec<&RawNode> = alert.iter().filter(|node| node.role == "Button" && node.enabled && !node.rect.is_empty()).collect();
        let labels: Vec<&str> = buttons.iter().map(|button| button.label.as_deref().unwrap_or_default()).collect();
        let shown = alert_text(&screen);
        // Each button of a sheet is one of its actions unless it cancels it, so neither a name that refuses nor a place among
        // them is what dismisses one. A tap beside it does, where there is room for one.
        let sheet = action == AlertAction::Dismiss && (screen.nodes[at].role == "Sheet" || tree::beside_popover(&screen.nodes, at).is_some());
        let named = if sheet { cancel_button(&labels) } else { alert_button(&labels, action) };
        let (placed, tap) = if sheet && named.is_none() {
            self.come_in(call)?;
            (None, "a tap beside it".to_owned())
        } else {
            // The label decides, since iOS puts the button that agrees on either side. In a language that is not known here,
            // the place of the button does.
            let frames: Vec<Rect> = buttons.iter().map(|button| button.rect).collect();
            let Some(chosen) = named.or_else(|| alert_button_by_place(&frames, action)) else {
                return Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: the alert has no button", call.label())));
            };
            let target = NodeTarget {
                role: buttons[chosen].role.clone(),
                identifier: buttons[chosen].identifier.clone(),
                label: buttons[chosen].label.clone(),
                rect: buttons[chosen].rect,
                parent: None,
                secure: false,
                bundle_id: None,
                content: None,
                by_identifier: false,
            };
            // An alert grows as it appears, and a tap on its first frame misses the button.
            (Some(self.place(&target, call)?), format!("a tap on \"{}\"", labels[chosen]))
        };
        // Another alert may offer the same button for something else.
        let now = self.look(call)?;
        if alert_text(&now) != shown {
            let why = format!("{}: the alert went away before {tap}", call.label());
            return Err(DriverFailure::new(DriverErrorCode::ElementNotFound, why).retryable());
        }
        // A sheet grows as it appears too, so what is beside it is looked for where it is now.
        let beside = || tree::question(&now.nodes).and_then(|at| tree::beside_popover(&now.nodes, at));
        let Some(point) = placed.or_else(beside) else {
            let why = format!("{}: {NO_WAY_OUT}", call.label());
            return Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, why).with_hint(NO_WAY_OUT_HINT));
        };
        // iOS drops a touch on a system alert that has just come up, so one that stayed as it was is tapped once more.
        for again in [false, true] {
            after(again, self.touch(point, call))?;
            let gone = |screen: &RawSnapshot| (alert_text(screen) != shown).then_some(());
            if after_input(self.watch(CHANGE, call, gone))?.is_some() {
                let over_app = screen.nodes[at].bundle_id.as_deref() == Some(SPRINGBOARD) && screen.app_bundle_id == self.app;
                return if over_app { after_input(self.take_front_again(call)) } else { Ok(()) };
            }
        }
        Err(DriverFailure::engine(format!("{}: the alert stayed after {tap}", call.label())).delivered())
    }

    fn is_locked(&mut self, call: &Call) -> Outcome<bool> {
        self.host.is_locked(call)
    }

    fn set_permission(&mut self, _params: &PermissionParams, call: &Call) -> Outcome<()> {
        Err(unsupported(call, "an iPhone's permissions change only in Settings, or by answering the prompt"))
    }

    fn set_location(&mut self, params: &LocationParams, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "set_location", "latitude": params.latitude, "longitude": params.longitude }), call).map(drop)
    }

    fn clear_location(&mut self, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "clear_location" }), call).map(drop)
    }

    fn set_appearance(&mut self, appearance: Appearance, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "set_appearance", "dark": appearance == Appearance::Dark }), call).map(drop)
    }

    fn set_orientation(&mut self, orientation: Orientation, call: &Call) -> Outcome<()> {
        let raw = match orientation {
            Orientation::Portrait => 1,
            Orientation::PortraitUpsideDown => 2,
            Orientation::LandscapeLeft => 3,
            Orientation::LandscapeRight => 4,
        };
        self.act(json!({ "op": "set_orientation", "orientation": raw }), call).map(drop)
    }

    fn clear_keychain(&mut self, call: &Call) -> Outcome<()> {
        Err(unsupported(call, "an iPhone's keychain cannot be cleared"))
    }

    fn read_clipboard(&mut self, call: &Call) -> Outcome<String> {
        self.read(json!({ "op": "clipboard_read" }), call)
    }

    fn write_clipboard(&mut self, text: &str, call: &Call) -> Outcome<()> {
        self.act(json!({ "op": "clipboard_write", "text": text }), call).map(drop)
    }

    /// The runner records, since nothing on the Mac sees a phone's screen: it encodes screenshots as it takes them.
    fn start_video(&mut self, params: &VideoStartParams, call: &Call) -> Outcome<()> {
        if self.video.is_some() {
            return Err(DriverFailure::invalid_argument("a recording already runs").with_hint("stop it first"));
        }
        let path = video_file(&params.path)?;
        let started = self.act(json!({ "op": "video_start", "showTouches": params.show_touches }), call);
        // One that may run is stopped like one that does.
        if started.as_ref().map_or_else(|failure| failure.delivered, |_| true) {
            self.video = Some(path);
        }
        started.map(drop)
    }

    fn stop_video(&mut self, call: &Call) -> Outcome<VideoStopResult> {
        let path = self.video.clone().ok_or_else(|| DriverFailure::invalid_argument("no recording runs"))?;
        match self.fetch_video(&path, call) {
            // Its file can take longer than the call, and then the next one asks for it again.
            Err(failure) if matches!(failure.code, DriverErrorCode::Timeout | DriverErrorCode::Cancelled) => Err(failure),
            fetched => {
                let _ = self.discard_video(&call.cleanup(DROPPED));
                fetched.map_err(DriverFailure::delivered)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_with_a_look_before_each_key_is_a_request_for_each_character() {
        assert_eq!(key_requests("\u{ef}ab", true, true), ["\u{ef}", "a", "b"]);
        assert_eq!(key_requests("\u{ef}ab", false, true), ["\u{ef}", "a", "b"]);
        assert_eq!(key_requests("\u{8}\u{8}\u{8}ab", true, true), ["\u{8}", "\u{8}\u{8}", "a", "b"]);
        assert_eq!(key_requests("\u{8}\u{8}ab", false, true), ["\u{8}\u{8}", "a", "b"]);
        assert_eq!(key_requests("abc", true, false), ["a", "bc"]);
        assert_eq!(key_requests("abc", false, false), ["abc"]);
        assert_eq!(key_requests("", true, true), [""; 0]);
    }

    #[test]
    fn long_text_is_split_after_a_space_and_loses_nothing() {
        assert_eq!(split_text("one two three", 5), ["one ", "two ", "three"]);
        assert_eq!(split_text("abcdefgh", 3), ["abc", "def", "gh"]);
        let family = "ab \u{1f469}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        assert_eq!(split_text(family, 6), ["ab ", &family[3..]]);
        assert_eq!(split_text("", 5), [""; 0]);
    }

    #[test]
    fn a_field_keeps_old_text_only_when_its_end_is_still_there() {
        assert_eq!([compare("newtext", "old text", "new"), compare("old", "old", "new")], [Typed::KeptOld, Typed::KeptOld]);
        assert_eq!([compare("new", "old", "new"), compare("", "old", "new\n"), compare("new", "", "new\n")], [Typed::Whole, Typed::Whole, Typed::Whole]);
        assert_eq!([compare("", "old", "new"), compare("", "", "123")], [Typed::Nothing, Typed::Nothing], "the field dropped every key");
        // The app formats what was typed.
        assert_eq!(compare("(555) 123", "777", "555123"), Typed::Whole);
        assert_eq!((compare("tster", "", "tester"), compare("test", "", "tester")), (Typed::LostKeys, Typed::Start("test".into())));
        assert_eq!(compare("ada", "", "Ada"), Typed::Unsure("ada".into()));
    }

    #[test]
    fn the_size_of_an_image_is_in_its_header() {
        let png = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &1206u32.to_be_bytes(), &2622u32.to_be_bytes()].concat();
        assert_eq!(image_size(&png), Some((1206, 2622)));
        assert_eq!(image_size(&png[..20]), None);
        assert_eq!(image_size(b""), None);
    }
}
