//! Telling when one element on the screen has stopped moving, and whether a tap reaches it.

use crate::call::Call;
use crate::types::{DriverErrorCode, DriverFailure, NodeTarget, Outcome, Point, RawNode, Rect, ViewportSize};
use std::time::{Duration, Instant};

/// The least time between two reads of an element that prove it stopped: two frames at 60 Hz. Closer reads can see one frame twice.
pub const BOUNDS_GAP: Duration = Duration::from_millis(32);

/// The same after a fling. The row of an iPad's list that comes to rest moves by a pixel every 50 ms at the end.
const FLING_GAP: Duration = Duration::from_millis(100);

/// How far an element may drift between two reads and still count as in place, in the session's unit.
const BOUNDS_DRIFT: f64 = 0.5;

/// How long an element may move before it counts as one that never stops. A screen that comes in and a list that was set
/// in motion rest sooner.
const RESTLESS: Duration = Duration::from_secs(1);

/// How long a touch takes to land once it is sent: a frame.
const LANDS: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// It moved, or was read only once so far.
    Moving,
    /// It holds still, but no tap reaches it where it is: it is off the screen, or has no size.
    OutOfReach,
    /// It holds still, but it is disabled, or a tap at its center reaches something else.
    Blocked(Reach),
    Still(Rect),
    /// It never holds still, and keeps its course: where it will be by the time a touch that is sent now lands.
    Passing(Rect),
}

/// Where a touch reaches an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    pub rect: Rect,
    /// Whether it never stopped, so that `rect` is where a touch that is sent at once meets it.
    pub moves: bool,
}

/// Whether a tap at an element's center would act on that element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Open,
    Disabled,
    Covered,
    /// The app drops every touch for now, as while a screen comes in.
    Dropped,
}

/// One read of an element: where it is, and whether a tap there is one on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub rect: Rect,
    pub reach: Reach,
    /// Where a touch on it goes, when that is not its center.
    pub at: Option<Point>,
}

impl From<&RawNode> for Seen {
    fn from(node: &RawNode) -> Self {
        let reach = match node {
            RawNode { enabled: false, .. } => Reach::Disabled,
            RawNode { hittable: false, .. } => Reach::Covered,
            _ => Reach::Open,
        };
        Self { rect: node.rect, reach, at: None }
    }
}

impl Seen {
    /// One read of the node at `at`, which was found for `target`. A target that was looked for in an element, as the box
    /// of a checkbox is, takes the tap for that element. So it is disabled while the element is: a plain view never says
    /// that of itself, and a tap on it would be dropped with nothing to tell why.
    pub fn of(target: &NodeTarget, nodes: &[RawNode], at: usize) -> Self {
        let seen = Self::from(&nodes[at]);
        match target.holder(nodes, at) {
            Some(holder) if !nodes[holder].enabled => Self { reach: Reach::Disabled, ..seen },
            _ => seen,
        }
    }
}

/// Decides whether an element holds still, from repeated reads of its bounds. A tree can list a control while it still
/// slides in from off the screen, and a tap at that point misses it.
#[derive(Debug)]
pub struct BoundsTracker {
    viewport: ViewportSize,
    first: Option<(Rect, Instant)>,
    coasts_until: Option<Instant>,
    /// Since when every read found it somewhere else, and how fast it went between the last two, per second.
    moves: Option<(Instant, Option<(f64, f64)>)>,
    /// It was last met on its way where something was over it, ahead of where it was read.
    covered_ahead: bool,
    /// It gets more than one touch, so it is not met on its way.
    must_rest: bool,
}

impl BoundsTracker {
    pub fn new(viewport: ViewportSize) -> Self {
        Self { viewport, first: None, coasts_until: None, moves: None, covered_ahead: false, must_rest: false }
    }

    /// For an element that a fling may have set in motion, until `end` at the latest. A list slows down until it moves less
    /// than `BOUNDS_DRIFT` between two reads, and a touch then still only stops it.
    pub fn after_fling(viewport: ViewportSize, end: Instant) -> Self {
        Self { coasts_until: Some(end), ..Self::new(viewport) }
    }

    /// For an element that was just met on its way where something was over it. It is touched ahead of where it was read, and
    /// what a read says is in front of it holds for the point as read. So it is read again, and when the time runs out
    /// while it is still on its way, what was over it is why it took no touch.
    pub fn after_cover_ahead(self) -> Self {
        Self { covered_ahead: true, ..self }
    }

    /// For an element that gets `touches` in a row, as the taps of a double tap. A device takes one point for all of them,
    /// and an element that never stops has left that point by the second one. So more than one touch waits for it to hold
    /// still.
    pub fn for_touches(self, touches: u32) -> Self {
        Self { must_rest: touches > 1, ..self }
    }

    /// Takes the next read, which took from `began` to `ended`. Bounds are still once two reads `BOUNDS_GAP` apart agree, or after
    /// one read of a screen that `screen_still` says has settled. Pass `None` when the element was not there.
    pub fn observe(&mut self, seen: Option<Seen>, began: Instant, ended: Instant, screen_still: bool) -> Placement {
        let Some(Seen { rect, reach, at }) = seen.filter(|seen| seen.reach != Reach::Dropped) else {
            (self.first, self.moves) = (None, None);
            return seen.map_or(Placement::Moving, |seen| Placement::Blocked(seen.reach));
        };
        let coasts = self.coasts_until.is_some_and(|end| began < end);
        let before = self.first;
        let since = match self.first {
            Some((first, since)) if first == rect || !coasts && in_place(&first, &rect) => since,
            _ => {
                self.first = Some((rect, ended));
                ended
            }
        };
        if !screen_still && began.saturating_duration_since(since) < if coasts { FLING_GAP } else { BOUNDS_GAP } {
            let moved = before.filter(|_| self.first != before && !coasts && !self.must_rest && reach == Reach::Open);
            return moved.map_or(Placement::Moving, |(from, then)| self.follow(from, then, (rect, at), began, ended));
        }
        self.moves = None;
        match reach {
            _ if rect.is_empty() || !rect.overlaps(&self.viewport.rect()) => Placement::OutOfReach,
            // One that an edge cuts off takes a tap on the part that shows, which its backend aims at.
            Reach::Open => Placement::Still(rect),
            _ if !self.viewport.contains(rect.center()) => Placement::OutOfReach,
            blocked => Placement::Blocked(blocked),
        }
    }
}

impl BoundsTracker {
    /// Takes a read that found the element away from where the one that ended at `then` found it. A person presses a button
    /// that never stops where it is, so one that moved for `RESTLESS` is met where its course takes it by the time a touch
    /// lands. A turn or a jump is no course, and the next read tells. Neither is one too fast for its size and for how long
    /// the read took: where that is by then is a guess. The course is that of its center, which is where the touch goes: one
    /// that swells and shrinks moves its corners and not its middle, and stays where it is. `at` is where the touch goes
    /// when that is another point of it.
    fn follow(&mut self, from: Rect, then: Instant, (rect, at): (Rect, Option<Point>), began: Instant, ended: Instant) -> Placement {
        let took = ended.saturating_duration_since(then).as_secs_f64().max(f64::EPSILON);
        let moved = (rect.center().x - from.center().x, rect.center().y - from.center().y);
        let stays = moved.0.abs() <= BOUNDS_DRIFT && moved.1.abs() <= BOUNDS_DRIFT;
        let speed = if stays { (0.0, 0.0) } else { (moved.0 / took, moved.1 / took) };
        let (since, last) = self.moves.unwrap_or((began, None));
        self.moves = Some((since, Some(speed)));
        let keeps_course = last.is_some_and(|last| {
            let (along, was, now) = (last.0 * speed.0 + last.1 * speed.1, last.0.hypot(last.1), speed.0.hypot(speed.1));
            was == 0.0 && now == 0.0 || along > 0.0 && now <= was * 2.0 && was <= now * 2.0
        });
        if !keeps_course || began.saturating_duration_since(since) < RESTLESS {
            return Placement::Moving;
        }
        // The read shows the element as it was at some time in it.
        let ahead = ((ended.saturating_duration_since(began)) / 2 + LANDS).as_secs_f64();
        let there = Rect { x: rect.x + speed.0 * ahead, y: rect.y + speed.1 * ahead, ..rect };
        // When in the read it was seen and when the touch lands are both reckoned. A touch that stays on the element as it
        // was read reaches it whether it stopped there or went twice as far, and one that leaves it may reach something else.
        let touch = at.unwrap_or(rect.center());
        let lands = Point { x: touch.x + there.x - rect.x, y: touch.y + there.y - rect.y };
        let reaches = rect.contains(lands) && self.viewport.contains(lands);
        if reaches { Placement::Passing(there) } else { Placement::Moving }
    }
}

/// Since when every look at the screen found the same thing going on, such as frames being drawn or an app in a transition,
/// with the same things on the screen. What goes on for longer than any transition is an animation of the app's own, which
/// no touch waits out. A look says nothing of the time before it, so this only goes on while the looks come closer
/// together than a transition takes: one may have ended and another begun in between.
#[derive(Debug)]
pub struct GoingOn<K> {
    /// Since when, when a look last found it so, and what was on the screen.
    seen: Option<(Instant, Instant, K)>,
}

impl<K> Default for GoingOn<K> {
    fn default() -> Self {
        Self { seen: None }
    }
}

impl<K: PartialEq> GoingOn<K> {
    /// Takes what a look found, and what was on the screen. Something else there may be on its way, so the time starts over
    /// with it, as it does when nobody looked for `gap`.
    pub fn note(&mut self, found: bool, stage: K, now: Instant, gap: Duration) {
        self.seen = found.then(|| match self.seen.take() {
            Some((since, last, same)) if same == stage && now.saturating_duration_since(last) < gap => (since, now, same),
            _ => (now, now, stage),
        });
    }
}

impl<K> GoingOn<K> {
    /// Takes a look that begins nothing: what went on goes on if this look found it so as well, within `gap` of the last.
    pub fn hold(&mut self, found: bool, now: Instant, gap: Duration) {
        let goes_on = |(_, last, _): &(Instant, Instant, K)| found && now.saturating_duration_since(*last) < gap;
        self.seen = self.seen.take().filter(goes_on).map(|(since, _, stage)| (since, now, stage));
    }

    /// Whether it has gone on for `long`.
    pub fn lasted(&self, long: Duration, now: Instant) -> bool {
        self.seen.as_ref().is_some_and(|(since, ..)| now.saturating_duration_since(*since) >= long)
    }
}

/// Whether two reads of an element's bounds agree.
pub fn in_place(a: &Rect, b: &Rect) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.width, b.width), (a.height, b.height)].iter().all(|(a, b)| (a - b).abs() <= BOUNDS_DRIFT)
}

/// Reads an element's bounds until they hold still, or until it is plain that they never will, and answers where a tap
/// reaches it. One that holds still out of reach, disabled, or covered, or that keeps no course, is `ELEMENT_NOT_ACTIONABLE`
/// when the call runs out of time; one that is not there is `ELEMENT_NOT_FOUND`.
pub fn wait_until_in_place(mut tracker: BoundsTracker, call: &Call, mut read: impl FnMut() -> Outcome<Option<Seen>>) -> Outcome<Hold> {
    let mut last = None;
    loop {
        let began = Instant::now();
        let seen = match (read(), last) {
            (Ok(seen), _) => seen,
            // Most of the wait is spent in here, and what was seen last says why the element took no tap.
            (Err(failure), Some(seen)) if failure.code == DriverErrorCode::Timeout => {
                return Err(gave_up(failure, seen, tracker.observe(seen, began, began, true), tracker.covered_ahead, call));
            }
            // The time ran out before it was read again.
            (Err(failure), None) if failure.code == DriverErrorCode::Timeout && tracker.covered_ahead => return Err(covered(call)),
            (Err(failure), _) => return Err(failure),
        };
        last = Some(seen);
        let ended = Instant::now();
        let placement = tracker.observe(seen, began, ended, false);
        match placement {
            Placement::Still(rect) => return Ok(Hold { rect, moves: false }),
            Placement::Passing(rect) => return Ok(Hold { rect, moves: true }),
            _ => {}
        }
        call.wait(BOUNDS_GAP.saturating_sub(ended.elapsed())).map_err(|failure| gave_up(failure, seen, placement, tracker.covered_ahead, call))?;
    }
}

/// Why an element took no tap by the time the call ran out, from what was seen of it last. One that is still on its way
/// and that `covered_ahead` says was last met where something was over it took none for that. One that has left the screen
/// since, or is disabled, or whose app drops touches, took none for what it is now.
fn gave_up(failure: DriverFailure, seen: Option<Seen>, placement: Placement, covered_ahead: bool, call: &Call) -> DriverFailure {
    if failure.code != DriverErrorCode::Timeout {
        return failure;
    }
    let Some(seen) = seen else {
        return DriverFailure::new(DriverErrorCode::ElementNotFound, format!("{}: the element is gone from the screen", call.label()));
    };
    let why = match placement {
        Placement::OutOfReach => "the element is off the screen",
        Placement::Blocked(Reach::Disabled) => "the element is disabled",
        Placement::Blocked(Reach::Dropped) => "the app takes no touches while its screen changes",
        Placement::Blocked(_) => return covered(call),
        Placement::Moving | Placement::Still(_) | Placement::Passing(_) if covered_ahead && seen.reach != Reach::Disabled => return covered(call),
        Placement::Moving | Placement::Still(_) | Placement::Passing(_) => "the element never stopped moving",
    };
    DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: {why}", call.label()))
}

pub fn covered(call: &Call) -> DriverFailure {
    DriverFailure::new(DriverErrorCode::ElementNotActionable, format!("{}: something covers the element", call.label()))
        .with_hint("answer the alert or close what is over it first")
}

#[cfg(test)]
mod tests;
