//! Touches, keys, and text.

use super::protocol::{Arguments, Bounds, KeyGoal, Node, Operation, Reader, Refusal, Tree, bits};
use super::tree::{Geometry, alert_button, app_of, clear_of_app, is_covered_at, notifications, shown_beside, shown_nodes};
use super::{AndroidSession, SETTLE_SLICE, confirm};
use crate::call::Call;
use crate::settle::{BOUNDS_GAP, BoundsTracker, GoingOn, Placement, Reach, Seen, covered, in_place, wait_until_in_place};
use crate::types::*;
use crate::typing::{CALLS_KEYBOARD, Kept, REACTS, is_form_of, kept, may_call_keyboard};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

/// A screen where nothing was drawn for this long is not in the middle of a move.
pub(super) const STILL: Duration = Duration::from_millis(100);

/// Frames that look the same say nothing of a move for this long after the picture last changed. `UNSEEN_MS` of `Screen.java`
/// is the same limit.
const UNSEEN: Duration = Duration::from_millis(200);

/// A screen that draws on for longer than any transition has an animation of its own. A dialog takes some 450 ms to come in, and
/// Android tells where it ended up a few frames after the last one, so a wait cut short finds it where it was.
const STOPS_DRAWING: SettleParams = SettleParams { quiet_ms: 64, timeout_ms: 1_000 };

/// As long as a list goes on after a fling: Android's scrollers end the fastest one within about two and a half seconds.
const COASTS: Duration = Duration::from_millis(2_500);

/// Since when every look at the screen found it drawing, with the same windows on it and the same views in them. One that
/// draws on for longer than any transition has an animation of its own, and a touch that waited for it to stop would wait as
/// long every time.
#[derive(Debug, Default)]
pub(super) struct Drawing {
    /// Kept by a digest of the windows and their views.
    frames: GoingOn<u64>,
    /// Until when a list that this session set going may coast. What is drawn until then may be that list.
    coasts_until: Option<Instant>,
}

impl Drawing {
    /// As long as any transition takes.
    const LONGEST: Duration = Duration::from_millis(STOPS_DRAWING.timeout_ms as u64);

    /// Takes a finger that this session moved over the screen. A list it flung draws until it rests, for longer than a
    /// transition takes, and creeps at the end: a tap then only stops it. So the time starts over, and the screen draws on by
    /// itself no sooner than a fling ends.
    pub(super) fn flung(&mut self, now: Instant) {
        *self = Self { frames: GoingOn::default(), coasts_until: Some(now + COASTS) };
    }

    /// Takes what a tree shows. A window that came or went may be on its way, and so may a view that came into one: what an
    /// app shows once its spinner is done slides or fades in while the screen draws as before. So the time starts over with
    /// either.
    pub(super) fn note(&mut self, tree: &Tree, now: Instant) {
        let mut shown = DefaultHasher::new();
        for window in &tree.windows {
            window.id.hash(&mut shown);
            window.nodes.iter().for_each(|node| node.view.hash(&mut shown));
        }
        let draws = tree.quiet_ms.is_some_and(|quiet| quiet < STOPS_DRAWING.quiet_ms);
        self.frames.note(draws, shown.finish(), now, Self::LONGEST);
    }

    /// Takes the answer of a wait for the screen that began at `started`: one that saw it still ends the time, and one that
    /// did not watched it draw all the while, however long that was. Nobody watched before it began, so the look before it
    /// has to be as near to its beginning as to any other look.
    fn waited(&mut self, result: &SettleResult, started: Instant) {
        let now = Instant::now();
        self.frames.hold(!result.settled, now, Self::LONGEST + now.saturating_duration_since(started));
    }

    fn goes_on(&self, now: Instant) -> bool {
        self.coasts_until.is_none_or(|end| now >= end) && self.frames.lasted(Self::LONGEST, now)
    }
}

/// How long an element may be missing before it counts as gone. A window that comes in can drop its elements for a moment, and
/// an answer with time to spare lets the engine look for the element anew.
const GONE: Duration = Duration::from_secs(1);

/// Within the time Android takes two taps for a double tap, and past the 40 ms under which it ignores the second.
pub(super) const DOUBLE_TAP_MS: u32 = 80;

/// A swipe of just this length is a step through a list, not a fling, unless its caller chose the length.
const STEP_MS: u32 = 800;

/// What such a step takes. The finger slows down to a stop, so the list stays where it was dragged. At full speed to the end it
/// coasts on for longer than half a second.
const STEP_PACE_MS: u32 = 400;

/// How long a drop target has to notice what is over it.
pub(super) const REST_BEFORE_DROP_MS: u32 = 100;

/// How far past the place of its drop a carried element goes before it comes back to it, in pixels. A list gives a row the
/// place of another only once the row has gone past that one, by as little as a pixel, and a row that stops right on the
/// other has not.
const PAST_DROP: f64 = 4.0;

/// How long a field may take to get the focus after a tap on it.
pub(super) const FOCUS: Duration = Duration::from_secs(2);

/// How long a field may take to show the text it was given.
pub(super) const SHOWS: Duration = Duration::from_secs(1);

/// The keys sent in one request, so a cancelled call stops inside a long text.
pub(super) const KEYS_AT_ONCE: usize = 32;

/// How long an app that redraws may have no focus for.
const FOCUS_MOVES: Duration = Duration::from_millis(300);
const KEYBOARD_OPENS: Duration = Duration::from_secs(5);

const KEYBOARD_CLOSES: Duration = Duration::from_secs(2);
/// Android starts the app that asks for a permission first, which a busy device takes seconds for.
const ALERT_APPEARS: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(32);

/// How long System UI drops the touches on a notification that came in over an app, so that one which slides in under a finger
/// is not opened by accident: `touch_acceptance_delay` of its `config.xml`.
const TAKES_TOUCHES: Duration = Duration::from_millis(700);

/// `KeyEvent.KEYCODE_*`.
pub mod keycode {
    pub const HOME: i32 = 3;
    pub const BACK: i32 = 4;
    pub const DPAD_UP: i32 = 19;
    pub const DPAD_DOWN: i32 = 20;
    pub const DPAD_LEFT: i32 = 21;
    pub const DPAD_RIGHT: i32 = 22;
    pub const DPAD_CENTER: i32 = 23;
    pub const VOLUME_UP: i32 = 24;
    pub const VOLUME_DOWN: i32 = 25;
    pub const POWER: i32 = 26;
    pub const A: i32 = 29;
    pub const TAB: i32 = 61;
    pub const ENTER: i32 = 66;
    pub const DEL: i32 = 67;
    pub const MENU: i32 = 82;
    pub const MEDIA_PLAY_PAUSE: i32 = 85;
    pub const MEDIA_STOP: i32 = 86;
    pub const MEDIA_NEXT: i32 = 87;
    pub const MEDIA_PREVIOUS: i32 = 88;
    pub const MEDIA_REWIND: i32 = 89;
    pub const MEDIA_FAST_FORWARD: i32 = 90;
    pub const ESCAPE: i32 = 111;
    pub const FORWARD_DEL: i32 = 112;
    pub const MEDIA_PLAY: i32 = 126;
    pub const MEDIA_PAUSE: i32 = 127;
    pub const SLEEP: i32 = 223;
    pub const WAKEUP: i32 = 224;
}

/// `KeyEvent.META_CTRL_ON | META_CTRL_LEFT_ON`.
pub(super) const CTRL: i32 = 0x1000 | 0x2000;

fn key_code(key: Key) -> i32 {
    match key {
        Key::Enter => keycode::ENTER,
        Key::Backspace => keycode::DEL,
        Key::Delete => keycode::FORWARD_DEL,
        Key::Tab => keycode::TAB,
        Key::Escape => keycode::ESCAPE,
        Key::ArrowUp => keycode::DPAD_UP,
        Key::ArrowDown => keycode::DPAD_DOWN,
        Key::ArrowLeft => keycode::DPAD_LEFT,
        Key::ArrowRight => keycode::DPAD_RIGHT,
    }
}

fn button_code(button: HardwareButton) -> i32 {
    match button {
        HardwareButton::VolumeUp => keycode::VOLUME_UP,
        HardwareButton::VolumeDown => keycode::VOLUME_DOWN,
        HardwareButton::Power => keycode::POWER,
    }
}

fn remote_code(key: RemoteKey) -> i32 {
    match key {
        RemoteKey::Up => keycode::DPAD_UP,
        RemoteKey::Down => keycode::DPAD_DOWN,
        RemoteKey::Left => keycode::DPAD_LEFT,
        RemoteKey::Right => keycode::DPAD_RIGHT,
        RemoteKey::Select => keycode::DPAD_CENTER,
        RemoteKey::Back => keycode::BACK,
        RemoteKey::Menu => keycode::MENU,
        RemoteKey::Home => keycode::HOME,
        RemoteKey::Play => keycode::MEDIA_PLAY,
        RemoteKey::Pause => keycode::MEDIA_PAUSE,
        RemoteKey::PlayPause => keycode::MEDIA_PLAY_PAUSE,
        RemoteKey::Stop => keycode::MEDIA_STOP,
        RemoteKey::Rewind => keycode::MEDIA_REWIND,
        RemoteKey::FastForward => keycode::MEDIA_FAST_FORWARD,
        RemoteKey::Next => keycode::MEDIA_NEXT,
        RemoteKey::Previous => keycode::MEDIA_PREVIOUS,
    }
}

/// Milliseconds of a wait on the device, which never outlasts the call.
pub(super) fn millis(limit: Duration, call: &Call) -> u32 {
    limit.min(call.remaining()).as_millis() as u32
}

/// What one read of the screen says of a target.
pub(super) struct Sighting {
    /// Its box and whether a tap there reaches it, when it is there.
    seen: Option<Seen>,
    /// Whether nothing on the screen moved.
    quiet: bool,
    /// Its view, when it is a text field.
    view: Option<u32>,
    /// The pixel a tap goes to when that is not the center of the box.
    beside: Option<Point>,
    tree: Tree,
    /// Which node of a snapshot of that tree it is.
    listed: Option<u32>,
}

impl Sighting {
    /// Whether something takes a touch at `at`, in pixels, that is meant for the target: what the tree says of a tap at its
    /// center, for another point of it.
    fn is_covered_at(&self, at: Point) -> bool {
        self.listed.is_some_and(|node| is_covered_at(&self.tree, node, (at.x as i32, at.y as i32)))
    }
}

/// A screen on which an element is looked for before input goes to it.
pub(super) trait Screen {
    fn read_tree(&mut self, call: &Call) -> Outcome<Tree>;

    /// The measures of the last tree.
    fn geometry(&self) -> Geometry;

    /// Whether nothing on the screen moved when the tree was read.
    fn is_quiet(&self, tree: &Tree) -> bool;

    fn wait_still(&mut self, params: &SettleParams, call: &Call) -> Outcome<SettleResult>;

    /// When this session last changed something, by whatever way.
    fn changed_at(&mut self) -> &mut Instant;

    /// What the looks at the screen say of how long it has drawn. `None` for a screen that nothing watches.
    fn drawing(&mut self) -> Option<&mut Drawing> {
        None
    }

    /// Adds to a failure what the session knows about it.
    fn explained(&self, failure: DriverFailure) -> DriverFailure {
        failure
    }

    /// Notes that the screen may be about to change, so the next settle and the next aim do not trust how still it was.
    fn changing<T>(&mut self, change: impl FnOnce(&mut Self) -> Outcome<T>) -> Outcome<T> {
        let outcome = change(self);
        *self.changed_at() = Instant::now();
        outcome.map_err(|failure| self.explained(failure))
    }

    /// The measures of the display that is on.
    fn current_geometry(&mut self, _call: &Call) -> Outcome<Geometry> {
        Ok(self.geometry())
    }

    /// Where to act, in pixels: where a tap reaches the target, or the point as given.
    fn aim(&mut self, point: Point, target: Option<&NodeTarget>, call: &Call) -> Outcome<Point> {
        self.aim_for(point, target, 1, call)
    }

    /// The same for `touches` in a row, which all go to that one point.
    fn aim_for(&mut self, point: Point, target: Option<&NodeTarget>, touches: u32, call: &Call) -> Outcome<Point> {
        match target {
            Some(target) => Ok(self.aim_at(target, touches, call)?.0),
            None => Ok(self.current_geometry(call)?.pixels(point)),
        }
    }

    /// What tells whether an element holds still. A row of a list that this session flung slows down on a steady course, and
    /// a touch that met it on its way would only stop the list. So until a fling has ended no element is met on its way, and
    /// one that creeps is still on its way.
    fn tracker(&mut self, viewport: ViewportSize) -> BoundsTracker {
        let coasts_until = self.drawing().and_then(|drawing| drawing.coasts_until);
        coasts_until.map_or_else(|| BoundsTracker::new(viewport), |end| BoundsTracker::after_fling(viewport, end))
    }

    /// Where a tap reaches the target, in pixels. A control can be listed while it still slides in, so its box has to hold
    /// still first: one read tells on a screen where nothing moves. On any other, boxes that agree are not enough, since a
    /// window that comes in keeps its old ones for a while, and a list that coasts its last pixel takes a tap as a stop. So
    /// the screen has to stop drawing too, unless it is known to draw on by itself. There a text field comes with its view:
    /// one that never stops, or that was read where it turns back, is somewhere else by the time a touch goes out that
    /// something was asked about first. More than one of the `touches` wait for the control to hold still.
    fn aim_at(&mut self, target: &NodeTarget, touches: u32, call: &Call) -> Outcome<(Point, Option<Followed>)> {
        let began = Instant::now();
        let mut read = self.place_of(target, call)?;
        let viewport = self.geometry().viewport();
        let now = Instant::now();
        if read.quiet
            && let Placement::Still(rect) = BoundsTracker::new(viewport).observe(read.seen, now, now, true)
        {
            return Ok((read.beside.unwrap_or_else(|| self.geometry().pixels(rect.center())), None));
        }
        let mut missing: Option<Instant> = read.seen.is_none().then(Instant::now);
        // The read that found the screen in motion is the first of the two that tell whether the element is.
        let mut first = self.tracker(viewport).for_touches(touches);
        first.observe(read.seen, began, now, false);
        call.wait(BOUNDS_GAP.saturating_sub(now.elapsed()))?;
        let mut tracker = Some(first);
        loop {
            let held = wait_until_in_place(tracker.take().unwrap_or_else(|| self.tracker(viewport).for_touches(touches)), call, || {
                read = self.place_of(target, call)?;
                if read.seen.is_some() {
                    missing = None;
                } else if missing.get_or_insert_with(Instant::now).elapsed() >= GONE {
                    return Err(DriverFailure::new(DriverErrorCode::ElementNotFound, format!("{}: the element is gone from the screen", call.label())));
                }
                Ok(read.seen)
            })?;
            let center = self.geometry().pixels(held.rect.center());
            // One that is met on its way is touched ahead of where it was read: at its center, or at the clear point that was
            // read beside what is over its center, moved as it has moved since.
            let moved = |(beside, seen): (Point, Seen)| {
                let by = self.geometry().pixels(Point { x: held.rect.x - seen.rect.x, y: held.rect.y - seen.rect.y });
                Point { x: beside.x + by.x, y: beside.y + by.y }
            };
            let ahead = read.beside.zip(read.seen).map_or(center, moved);
            // The read tells only of the point as read that nothing is over it. Where something is ahead, it is read again.
            if held.moves && read.is_covered_at(ahead) {
                tracker = Some(self.tracker(viewport).after_cover_ahead());
                continue;
            }
            // The device taps a field that it finds by its view where the box of the field is by then. So it is told how far
            // from the center of the box the point is: the center may be the one part of the field that something is over.
            let followed = |at: Point| read.view.map(|view| Followed { view, off: Point { x: at.x - center.x, y: at.y - center.y } });
            // One that never stops is gone from there by the time the screen was watched.
            if held.moves {
                return Ok((ahead, followed(ahead)));
            }
            if self.drawing().is_some_and(|drawing| drawing.goes_on(Instant::now())) {
                let at = read.beside.unwrap_or(center);
                return Ok((at, followed(at)));
            }
            self.wait_still(&STOPS_DRAWING, call)?;
            let now = self.place_of(target, call)?;
            if now.seen.is_some_and(|seen| seen.reach == Reach::Open && in_place(&held.rect, &seen.rect)) {
                return Ok((now.beside.unwrap_or_else(|| self.geometry().pixels(held.rect.center())), None));
            }
        }
    }

    /// What a read of the screen says of the target.
    fn place_of(&mut self, target: &NodeTarget, call: &Call) -> Outcome<Sighting> {
        let tree = self.read_tree(call)?;
        let quiet = self.is_quiet(&tree);
        if let Some(drawing) = self.drawing() {
            drawing.note(&tree, Instant::now());
        }
        let (nodes, beside) = shown_beside(&tree, &self.geometry());
        let found = target.find(&nodes, app_of(&tree.windows));
        let view = found.filter(|node| node.editable == Some(true)).and_then(|node| node.view_id);
        let listed = found.map(|node| node.index);
        let place = found.and_then(|found| nodes.iter().position(|node| std::ptr::eq(node, found)));
        let beside = place.and_then(|place| beside[place]).map(|(x, y)| Point { x: f64::from(x), y: f64::from(y) });
        // Whether a touch stays on one that moves is reckoned from where the touch goes.
        let at = beside.map(|beside| self.geometry().units(beside));
        let seen = place.map(|place| Seen { at, ..Seen::of(target, &nodes, place) });
        Ok(Sighting { seen, quiet, view, beside, tree, listed })
    }

    /// Waits for an alert, and answers where the button is that `action` means.
    fn aim_at_alert(&mut self, action: AlertAction, call: &Call) -> Outcome<Point> {
        let button = call.until(ALERT_APPEARS, POLL, || {
            let nodes = shown_nodes(&self.read_tree(call)?, &self.geometry());
            Ok(alert_button(&nodes, action).map(|button| NodeTarget {
                role: button.role.clone(),
                identifier: button.identifier.clone(),
                label: button.label.clone(),
                rect: button.rect,
                parent: None,
                secure: false,
                bundle_id: None,
                content: None,
                by_identifier: false,
            }))
        })?;
        let button = button.ok_or_else(|| {
            DriverFailure::new(DriverErrorCode::ElementNotFound, format!("{}: no alert is up", call.label()))
                .with_hint("a dialog an app draws itself is not an alert: tap its button")
        })?;
        Ok(self.aim_at(&button, 1, call)?.0)
    }
}

/// A text field that the device finds by its view at the moment its tap goes out.
pub(super) struct Followed {
    view: u32,
    /// How far from the center of its box the tap goes, in pixels.
    off: Point,
}

/// The notifications on the screen, and when the session first saw each. Android does not say when one came in, and it came
/// in no later than that.
#[derive(Default)]
pub(super) struct Notifications(Vec<(u32, Bounds, Instant)>);

impl Notifications {
    /// Takes what a tree shows. A notification that was there before keeps its time.
    pub(super) fn see(&mut self, tree: &Tree, now: Instant) {
        let before = std::mem::take(&mut self.0);
        let since = |view: u32| before.iter().find(|(seen, ..)| *seen == view).map_or(now, |(.., since)| *since);
        self.0 = notifications(tree).map(|(view, bounds)| (view, bounds, since(view))).collect();
    }

    /// How much longer a touch at a point, in pixels, may be dropped.
    fn drops_for(&self, at: Point, now: Instant) -> Option<Duration> {
        let holds = |bounds: &Bounds| (bounds.left..bounds.right).contains(&(at.x as i32)) && (bounds.top..bounds.bottom).contains(&(at.y as i32));
        let (.., since) = self.0.iter().find(|(_, bounds, _)| holds(bounds))?;
        Some(TAKES_TOUCHES.saturating_sub(now.saturating_duration_since(*since))).filter(|left| !left.is_zero())
    }
}

/// The view of the target, if it is a field that has the focus and nothing else looks the same.
fn focused_target(target: &NodeTarget, nodes: &[RawNode], app: Option<&str>) -> Option<u32> {
    let is_only = nodes.iter().filter(|node| target.is_like(node, app)).count() == 1;
    target.find(nodes, app).filter(|field| is_only && field.focused && field.enabled && field.editable == Some(true))?.view_id
}

/// The field that has the focus, unless it hides its text.
pub(super) fn focused_field(tree: &Tree) -> Option<&Node> {
    let mut nodes = tree.windows.iter().flat_map(|window| &window.nodes);
    nodes.find(|node| node.has(bits::FOCUSED) && node.has(bits::EDITABLE) && !node.has(bits::PASSWORD))
}

/// What the field behind a view shows; a hint is nothing. `None` when it is gone, hides its text now, or leaves it to its children.
pub(super) fn shown_in(tree: &Tree, view: u32) -> Option<&str> {
    let nodes = tree.windows.iter().find_map(|window| window.nodes.iter().position(|node| node.view == view).map(|at| &window.nodes[at..]))?;
    let (field, others) = nodes.split_first()?;
    let shown = field.text.as_deref().filter(|_| !field.has(bits::HINT_SHOWING)).unwrap_or_default();
    let is_told_by_children = shown.is_empty() && others.iter().take_while(|node| node.depth > field.depth).any(|node| node.text.is_some());
    (field.has(bits::EDITABLE) && !field.has(bits::PASSWORD) && !is_told_by_children).then_some(shown)
}

/// Whether a field is up that a keyboard may come for.
fn shows_field(tree: &Tree) -> bool {
    tree.windows.iter().flat_map(|window| &window.nodes).any(|node| node.has(bits::EDITABLE) && node.has(bits::VISIBLE) && node.has(bits::ENABLED))
}

/// Whether a field that held `old` took the text, in whatever form the app gives it. One that is full keeps its start.
pub(super) fn took(shown: &str, old: &str, text: &str) -> bool {
    // A line break at the end may have sent the text off.
    let expected = text.trim_end_matches('\n');
    if shown.is_empty() {
        return expected.len() < text.len() || expected.trim().is_empty();
    }
    if expected.is_empty() {
        // A masked field such as currency can render "$0.00" when cleared; only unchanged text means clear was ignored.
        return !old.is_empty() && shown != old;
    }
    match kept(shown, old, expected) {
        Kept::Whole | Kept::Unsure | Kept::Start(_) => true,
        Kept::Old => (is_form_of(shown, expected) && matches!(kept(shown, "", expected), Kept::Whole | Kept::Unsure)) || is_form_of(expected, shown),
        Kept::Part => false,
    }
}

impl Screen for AndroidSession {
    fn read_tree(&mut self, call: &Call) -> Outcome<Tree> {
        let tree = self.agent.tree(false, call)?;
        self.measure(tree.display);
        self.notifications.see(&tree, Instant::now());
        Ok(tree)
    }

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn is_quiet(&self, tree: &Tree) -> bool {
        let since_change = self.changed_at.elapsed();
        let lasted = |ms: Option<u32>| ms.map(|ms| Duration::from_millis(ms.into()));
        let drew_nothing = since_change >= STILL && lasted(tree.quiet_ms).is_some_and(|quiet| quiet >= STILL);
        // A picture as old as the last change says that what it leads to did not show yet.
        drew_nothing || lasted(tree.unseen_ms).is_some_and(|unseen| unseen >= UNSEEN && unseen < since_change)
    }

    fn wait_still(&mut self, params: &SettleParams, call: &Call) -> Outcome<SettleResult> {
        let started = Instant::now();
        let limit = Duration::from_millis(params.timeout_ms.into());
        let (mut frames, mut first) = (0, true);
        loop {
            let left = limit.saturating_sub(started.elapsed()).min(call.remaining());
            let idle = self.changed_at.elapsed().as_millis().min(i32::MAX as u128) as u32;
            let arguments = Arguments::default().count(params.quiet_ms).count(left.min(SETTLE_SLICE).as_millis() as u32).count(idle);
            // Only the first slice starts to look anew.
            let arguments = arguments.flag(first);
            first = false;
            let answer = self.agent.request(Operation::Settle, &arguments, call)?;
            let step = Reader::new(&answer).settled()?;
            frames += step.frames;
            if step.settled || started.elapsed() >= limit {
                let result = SettleResult { settled: step.settled, waited_ms: started.elapsed().as_secs_f64() * 1000.0, frames };
                self.drawing.waited(&result, started);
                return Ok(result);
            }
            call.check()?;
        }
    }

    fn changed_at(&mut self) -> &mut Instant {
        &mut self.changed_at
    }

    fn drawing(&mut self) -> Option<&mut Drawing> {
        Some(&mut self.drawing)
    }

    /// It is read again when another display may have come on.
    fn current_geometry(&mut self, call: &Call) -> Outcome<Geometry> {
        if self.display_switched {
            self.read_tree(call)?;
        }
        Ok(self.geometry)
    }
}

impl AndroidSession {
    fn touch(&mut self, at: Point, count: u32, interval_ms: u32, hold_ms: u32, call: &Call) -> Outcome<()> {
        let arguments = Arguments::default().float(at.x).float(at.y).count(count).count(interval_ms).count(hold_ms);
        self.agent.request(Operation::Touch, &arguments, call).map(drop)
    }

    /// A tap on a notification waits until System UI takes it, and aims again, since the notification leaves by itself.
    pub(super) fn tap_at(&mut self, params: &TapParams, call: &Call) -> Outcome<()> {
        let mut at = self.aim(params.point, params.target.as_ref(), call)?;
        if let Some(left) = self.notifications.drops_for(at, Instant::now()) {
            call.wait(left)?;
            at = self.aim(params.point, params.target.as_ref(), call)?;
        }
        self.touch(at, 1, 0, 0, call)
    }

    pub(super) fn tap_times(&mut self, params: &MultiTapParams, call: &Call) -> Outcome<()> {
        let at = self.aim_for(params.point, params.target.as_ref(), params.count, call)?;
        self.touch(at, params.count, DOUBLE_TAP_MS, 0, call)
    }

    pub(super) fn press_at(&mut self, params: &LongPressParams, call: &Call) -> Outcome<()> {
        let at = self.aim(params.point, params.target.as_ref(), call)?;
        self.touch(at, 1, 0, params.duration_ms, call)
    }

    pub(super) fn hover_at(&mut self, point: Point, call: &Call) -> Outcome<()> {
        let at = self.current_geometry(call)?.pixels(point);
        self.agent.request(Operation::Hover, &Arguments::default().float(at.x).float(at.y), call).map(drop)
    }

    fn move_finger(&mut self, from: Point, to: Point, [hold, duration, rest]: [u32; 3], slows: bool, past: f64, call: &Call) -> Outcome<()> {
        let to = self.geometry.pixels(to);
        let arguments =
            Arguments::default().float(from.x).float(from.y).float(to.x).float(to.y).count(hold).count(duration).count(rest).flag(slows).float(past);
        self.agent.request(Operation::Drag, &arguments, call).map(drop)
    }

    pub(super) fn swipe_between(&mut self, params: &SwipeParams, call: &Call) -> Outcome<()> {
        let from = self.current_geometry(call)?.pixels(params.from);
        let is_step = params.duration_ms == STEP_MS;
        let duration = if is_step { STEP_PACE_MS } else { params.duration_ms };
        self.move_finger(from, params.to, [0, duration, 0], is_step, 0.0, call)
    }

    pub(super) fn drag_between(&mut self, params: &DragParams, call: &Call) -> Outcome<()> {
        let from = self.aim(params.from, params.target.as_ref(), call)?;
        self.move_finger(from, params.to, [params.hold_ms, params.duration_ms, REST_BEFORE_DROP_MS], false, PAST_DROP, call)
    }

    pub(super) fn fill_field(&mut self, params: &FillParams, call: &Call) -> Outcome<()> {
        if let Some(target) = &params.target
            && self.bind_focused(target, params.sensitive, call)?
        {
            return self.replace_text(params, call).map_err(DriverFailure::delivered);
        }
        let (at, followed) = match &params.target {
            Some(target) => self.aim_at(target, 1, call)?,
            None => (self.aim(params.point, None, call)?, None),
        };
        let app = params.target.as_ref().and_then(|target| target.bundle_id.as_deref()).unwrap_or_default();
        // The device finds a field on a screen that draws on by its view, at the moment its tap goes out.
        let (view, off) = followed.map_or((0, Point::default()), |field| (field.view as i32, field.off));
        let arguments =
            Arguments::default().float(at.x).float(at.y).count(millis(FOCUS, call)).flag(params.sensitive).int(view).float(off.x).float(off.y).text(app);
        self.agent.request(Operation::Focus, &arguments, call)?;
        // The tap that gave the field its focus may already have gone out.
        self.replace_text(params, call).map_err(DriverFailure::delivered)
    }

    /// Whether the target has the focus already. It then takes the text without a tap, which something over it, such as the
    /// keyboard, may be in the way of. What the app itself has over it has to go first, as for a tap: one that a tap reaches
    /// beside what lies over its center is clear here too. Of several that look the same, none is known to be the target.
    fn bind_focused(&mut self, target: &NodeTarget, sensitive: bool, call: &Call) -> Outcome<bool> {
        let mut is_covered = false;
        let found = call.until(Duration::MAX, POLL, || {
            let tree = self.read_tree(call)?;
            let Some(view) = focused_target(target, &shown_nodes(&tree, &self.geometry), app_of(&tree.windows)) else { return Ok(Some(None)) };
            let clear = clear_of_app(&tree, view).map(|(x, y)| Point { x: f64::from(x), y: f64::from(y) });
            is_covered = clear.is_none();
            Ok(clear.map(|at| Some((view, at))))
        });
        let found = found.map_err(|failure| if is_covered && failure.code == DriverErrorCode::Timeout { covered(call) } else { failure })?;
        let Some((view, at)) = found.flatten() else { return Ok(false) };
        let arguments = Arguments::default().int(view as i32).float(at.x).float(at.y).flag(sensitive);
        match self.agent.attempt(Operation::Bind, &arguments, call)? {
            Ok(_) => Ok(true),
            Err((Refusal::NoField, _)) => Ok(false),
            Err((_, failure)) => Err(failure),
        }
    }

    fn replace_text(&mut self, params: &FillParams, call: &Call) -> Outcome<()> {
        let whole = if params.key_delay_ms.is_none() { params.text.as_str() } else { "" };
        // A secret is bound to its field by the device, and what it shows is never read.
        let before = if params.sensitive || params.key_delay_ms.is_some() { None } else { self.read_tree(call).ok() };
        let before = before.as_ref().and_then(focused_field).map(|field| (field.view, field.text.as_deref().filter(|_| !field.has(bits::HINT_SHOWING))));
        match self.agent.attempt(Operation::SetText, &Arguments::default().flag(params.sensitive).text(whole), call)? {
            Ok(_) if params.key_delay_ms.is_none() => {
                return before.map_or(Ok(()), |(view, old)| self.confirm_text(view, old.unwrap_or_default(), &params.text, call));
            }
            Ok(_) => {}
            // Some fields take only what a keyboard sends. The keys that empty one go to whatever has the focus, so a secret stops.
            Err((Refusal::TextRefused, _)) if !params.sensitive => {
                self.agent.key(keycode::A, CTRL, KeyGoal::FilledApp, call)?;
                self.agent.key(keycode::DEL, 0, KeyGoal::FilledApp, call)?;
            }
            Err((_, failure)) => return Err(failure),
        }
        let goal = if params.sensitive { KeyGoal::SecretField } else { KeyGoal::FilledApp };
        self.keys(&params.text, goal, params.key_delay_ms, call)
    }

    /// Android takes the text for the field, and the app's own filter or watcher may still drop it or put the old one back.
    fn confirm_text(&mut self, view: u32, old: &str, text: &str, call: &Call) -> Outcome<()> {
        let shows = call.until(SHOWS, POLL, || match self.read_tree(call) {
            Ok(tree) => Ok(shown_in(&tree, view).is_none_or(|shown| took(shown, old, text)).then_some(())),
            // The text is in, and a screen that cannot be read says nothing against that.
            Err(failure) if failure.code == DriverErrorCode::EngineFailure => Ok(Some(())),
            Err(failure) => Err(failure),
        })?;
        shows.ok_or_else(|| {
            DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: the field did not keep the text it was given", call.label()))
                .with_hint("check what the field accepts, and fill it with that")
        })
    }

    pub(super) fn type_into_focus(&mut self, params: &TypeParams, call: &Call) -> Outcome<()> {
        if params.sensitive {
            return Err(DriverFailure::unsupported(format!(
                "{}: a secret goes only into a field that is named, and never to whatever has the focus",
                call.label()
            ))
            .with_hint("fill the field instead of typing into it"));
        }
        if params.text.is_empty() {
            return Ok(());
        }
        self.need_focus(call)?;
        self.keys(&params.text, KeyGoal::Focus, params.key_delay_ms, call)
    }

    /// Refuses to type when nothing would take the keys, which Android drops without a word. A field that hides from
    /// accessibility shows by its keyboard alone.
    fn need_focus(&mut self, call: &Call) -> Outcome<()> {
        let takes_keys = call.until(FOCUS_MOVES, POLL, || {
            let focused = |node: &Node| node.has(bits::FOCUSED) && node.has(bits::EDITABLE);
            let is_ready = self.keyboard_shown(call)? || self.read_tree(call)?.windows.iter().flat_map(|window| &window.nodes).any(focused);
            Ok(is_ready.then_some(()))
        })?;
        takes_keys.ok_or_else(|| {
            DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: no field has the focus", call.label()))
                .with_hint("tap the field first, or fill it")
        })
    }

    /// Types with keys, and pastes what no key types. A paste goes over the clipboard, which a secret must not.
    fn keys(&mut self, text: &str, goal: KeyGoal, delay_ms: Option<u32>, call: &Call) -> Outcome<()> {
        let size = match delay_ms {
            Some(_) => 1,
            None if text.is_ascii() => KEYS_AT_ONCE,
            None => usize::MAX,
        };
        let mut typed = false;
        for (at, run) in runs(text, size).enumerate() {
            let sent = match delay_ms {
                Some(delay) if at > 0 => call.wait(Duration::from_millis(delay.into())),
                _ => Ok(()),
            };
            let sent = sent.and_then(|()| self.type_or_paste(run, goal, call));
            sent.map_err(|failure| if typed { failure.delivered() } else { failure })?;
            typed = true;
        }
        Ok(())
    }

    fn type_or_paste(&mut self, text: &str, goal: KeyGoal, call: &Call) -> Outcome<()> {
        match self.agent.attempt(Operation::Type, &Arguments::default().int(goal as i32).text(text), call)? {
            Ok(_) => Ok(()),
            Err((Refusal::Unspellable, _)) if goal == KeyGoal::SecretField => Err(DriverFailure::invalid_argument(format!(
                "{}: no key types some characters of this secret, and a secret is never put on the clipboard",
                call.label()
            ))
            .with_hint("fill the field instead of typing into it")),
            Err((Refusal::Unspellable, _)) => self.agent.request(Operation::Paste, &Arguments::default().int(goal as i32).text(text), call).map(drop),
            Err((_, failure)) => Err(failure),
        }
    }

    /// Enter also presses a button that has the focus, as on a TV, and an app may listen for it with no field on the screen.
    pub(super) fn press(&mut self, key: Key, call: &Call) -> Outcome<()> {
        if key == Key::Backspace {
            self.need_focus(call)?;
        }
        self.agent.key(key_code(key), 0, KeyGoal::Focus, call)
    }

    pub(super) fn press_hardware(&mut self, button: HardwareButton, call: &Call) -> Outcome<()> {
        if self.is_tv() {
            return Err(DriverFailure::unsupported(format!("{}: a TV has no hardware buttons; press its remote's", call.label())));
        }
        self.agent.key(button_code(button), 0, KeyGoal::Focus, call)
    }

    pub(super) fn press_on_remote(&mut self, key: RemoteKey, call: &Call) -> Outcome<()> {
        if !self.is_tv() {
            return Err(DriverFailure::unsupported(format!("{}: the device is not an Android TV", call.label())));
        }
        self.agent.key(remote_code(key), 0, KeyGoal::Focus, call)
    }

    fn keyboard_shown(&mut self, call: &Call) -> Outcome<bool> {
        let answer = self.agent.request(Operation::Keyboard, &Arguments::default(), call)?;
        Reader::new(&answer).flag()
    }

    /// Whether an app asked for the keyboard, which takes some hundred milliseconds from there to show a window.
    fn keyboard_requested(&mut self, call: &Call) -> Outcome<bool> {
        Ok(self.device.shell("dumpsys input_method | grep -m 1 -o 'mInputShown=true'", call)?.text().contains("mInputShown=true"))
    }

    /// Goes back once, which closes the keyboard and nothing else while it is up. One that is on its way in would come up
    /// after a look that found none, and take the next Back for itself.
    pub(super) fn close_keyboard(&mut self, call: &Call) -> Outcome<()> {
        if !self.keyboard_shown(call)? && !self.keyboard_comes(call)? {
            return Ok(());
        }
        self.agent.key(keycode::BACK, 0, KeyGoal::Focus, call)?;
        let missing = DriverFailure::engine(format!("{}: the keyboard is still up", call.label()));
        confirm(call, KEYBOARD_CLOSES, POLL, missing, || Ok(!self.keyboard_shown(call)?))
    }

    /// Waits for a keyboard that is on its way in, and answers whether it came. The last action may lead to a field that takes
    /// the focus by itself, which says nothing of a keyboard until it has it. After that, a field asked for the keyboard.
    fn keyboard_comes(&mut self, call: &Call) -> Outcome<bool> {
        // A field that was typed into asked for its keyboard before, and closing one brings none.
        let acted = if self.keyboard_settled == Some(self.changed_at) { None } else { Some(self.changed_at) };
        let came = call.until(Duration::MAX, POLL, || {
            if self.keyboard_shown(call)? {
                return Ok(Some(true));
            }
            let Some(since) = acted.map(|acted| acted.elapsed()).filter(|since| *since < CALLS_KEYBOARD) else { return Ok(Some(false)) };
            if since < REACTS {
                return Ok(None);
            }
            let tree = self.read_tree(call)?;
            let waits = may_call_keyboard(since, self.is_quiet(&tree), shows_field(&tree));
            Ok((!waits).then_some(false))
        })?;
        if came == Some(true) {
            return Ok(true);
        }
        let requested = self.keyboard_requested(call)?;
        Ok(requested && call.until(KEYBOARD_OPENS, POLL, || Ok(self.keyboard_shown(call)?.then_some(())))?.is_some())
    }

    pub(super) fn answer_alert(&mut self, action: AlertAction, call: &Call) -> Outcome<()> {
        let at = self.aim_at_alert(action, call)?;
        self.touch(at, 1, 0, 0, call)
    }
}

/// Splits a text into runs of `size` characters.
pub(super) fn runs(text: &str, size: usize) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest.char_indices().nth(size).map_or(rest.len(), |(at, _)| at);
        let (run, left) = rest.split_at(end);
        rest = left;
        Some(run)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_split_between_characters_and_loses_none() {
        assert_eq!(runs("zażółć", 2).collect::<Vec<_>>(), ["za", "żó", "łć"]);
        assert_eq!(runs("héllo 👋", usize::MAX).collect::<Vec<_>>(), ["héllo 👋"]);
        assert_eq!(runs("", 1).count(), 0);
    }

    /// From `android.view.KeyEvent`, whose codes never change.
    #[test]
    fn keys_have_the_codes_android_gives_them() {
        assert_eq!([Key::Enter, Key::Backspace, Key::Delete, Key::Tab, Key::Escape].map(key_code), [66, 67, 112, 61, 111]);
        assert_eq!([Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight].map(key_code), [19, 20, 21, 22]);
        assert_eq!([HardwareButton::VolumeUp, HardwareButton::VolumeDown, HardwareButton::Power].map(button_code), [24, 25, 26]);
        let remote = [RemoteKey::Select, RemoteKey::Back, RemoteKey::Menu, RemoteKey::Home, RemoteKey::Play, RemoteKey::Pause, RemoteKey::PlayPause];
        assert_eq!(remote.map(remote_code), [23, 4, 82, 3, 126, 127, 85]);
        let media = [RemoteKey::Stop, RemoteKey::Rewind, RemoteKey::FastForward, RemoteKey::Next, RemoteKey::Previous];
        assert_eq!(media.map(remote_code), [86, 89, 90, 87, 88]);
    }

    #[test]
    fn a_touch_on_a_notification_is_held_off_for_as_long_as_android_drops_it() {
        use super::super::protocol::{Display, Window};
        let row = |view: u32| Node {
            view,
            bits: bits::VISIBLE | bits::ENABLED | bits::CLICKABLE,
            bounds: Bounds { left: 40, top: 120, right: 1040, bottom: 420 },
            resource_id: Some("com.android.systemui:id/expandableNotificationRow".into()),
            ..Node::default()
        };
        let whole = Bounds { left: 0, top: 0, right: 1080, bottom: 2400 };
        let shows = |row: Node| Tree {
            display: Display { width: 1080, height: 2400, density_dpi: 420, rotation: 0 },
            quiet_ms: None,
            unseen_ms: None,
            content_hidden: false,
            windows: vec![Window { id: 2, kind: 3, active: false, layer: 2, bounds: whole, touchable: row.bounds, title: None, nodes: vec![row] }],
        };
        let (on_it, under_it) = (Point { x: 540.0, y: 270.0 }, Point { x: 540.0, y: 900.0 });
        let came_in = Instant::now();
        let after = |ms: u64| came_in + Duration::from_millis(ms);
        let mut seen = Notifications::default();
        seen.see(&shows(row(7)), came_in);
        assert_eq!(seen.drops_for(on_it, after(100)), Some(Duration::from_millis(600)));
        assert_eq!(seen.drops_for(under_it, after(100)), None, "the app takes its touches all along");
        seen.see(&shows(row(7)), after(400));
        assert_eq!(seen.drops_for(on_it, after(700)), None, "it keeps the time it was first seen at");
        seen.see(&shows(row(8)), after(5000));
        assert_eq!(seen.drops_for(on_it, after(5100)), Some(Duration::from_millis(600)), "the next one starts anew");
    }

    #[test]
    fn keeping_old_text_only_passes_when_it_is_a_form_of_what_was_requested() {
        assert!(!took("123", "123", ""), "clearing a field that kept its old text must fail");
        assert!(took("$0.00", "$12.50", ""), "clearing a masked currency field that resets to $0.00 passes");
        assert!(!took("123", "123", "999"), "reverting a numeric fill to old digits must fail");
        assert!(took("123-456", "123-456", "123456"), "keeping the same formatted value still passes");
        assert!(took("5.00", "5.00", "5"), "refilling a field already showing a longer formatted value passes");
        assert!(took("+1 (555) 123-4567", "+1 (555) 123-4567", "5551234567"), "refilling a formatted phone number passes");
    }
}
