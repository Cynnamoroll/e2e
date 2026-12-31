use super::*;
use crate::call::CancelToken;

fn call(budget: Duration) -> Call {
    Call::new("tap", budget, CancelToken::default())
}

const VIEWPORT: ViewportSize = ViewportSize { width: 400.0, height: 800.0 };

fn button(x: f64) -> Rect {
    Rect { x, y: 700.0, width: 100.0, height: 44.0 }
}

fn open(rect: Rect) -> Option<Seen> {
    Some(Seen { rect, reach: Reach::Open, at: None })
}

#[test]
fn bounds_hold_still_after_two_equal_reads_far_enough_apart() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut tracker = BoundsTracker::new(VIEWPORT);
    assert_eq!(tracker.observe(open(button(10.0)), at(0), at(0), false), Placement::Moving);
    assert_eq!(tracker.observe(open(button(10.0)), at(5), at(5), false), Placement::Moving, "both reads may be of one frame");
    assert_eq!(tracker.observe(open(button(40.0)), at(40), at(40), false), Placement::Moving);
    assert_eq!(tracker.observe(open(button(40.3)), at(72), at(72), false), Placement::Still(button(40.3)), "less than half a point is rounding");
    assert_eq!(tracker.observe(None, at(80), at(80), false), Placement::Moving);
    assert_eq!(tracker.observe(open(button(40.0)), at(120), at(120), false), Placement::Moving, "it went away, so it starts over");
    assert_eq!(BoundsTracker::new(VIEWPORT).observe(open(button(10.0)), start, start, true), Placement::Still(button(10.0)), "the frames already proved it");
}

#[test]
fn the_time_a_read_takes_is_no_time_in_place() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut bounds = BoundsTracker::new(VIEWPORT);
    assert_eq!(bounds.observe(open(button(10.0)), at(0), at(100), false), Placement::Moving);
    assert_eq!(bounds.observe(open(button(10.0)), at(131), at(140), false), Placement::Moving);
    assert_eq!(bounds.observe(open(button(10.0)), at(132), at(140), false), Placement::Still(button(10.0)));
}

#[test]
fn a_row_that_creeps_to_a_stop_still_coasts_until_its_last_pixel() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut tracker = BoundsTracker::after_fling(VIEWPORT, at(3000));
    // The end of a gentle flick on an iPad, as it was read there.
    let tail = [(2302, 301.0), (2343, 300.5), (2387, 300.0), (2434, 299.5), (2486, 299.0), (2530, 299.0), (2580, 299.0)];
    for (ms, x) in tail {
        assert_eq!(tracker.observe(open(button(x)), at(ms), at(ms + 5), false), Placement::Moving, "at {ms} ms");
    }
    assert_eq!(tracker.observe(open(button(299.0)), at(2591), at(2596), false), Placement::Still(button(299.0)));
    assert_eq!(tracker.observe(open(button(10.0)), at(2968), at(2968), false), Placement::Moving);
    assert_eq!(tracker.observe(open(button(10.3)), at(3000), at(3000), false), Placement::Still(button(10.3)), "what drifts now does so by itself");
}

#[test]
fn an_element_a_tap_cannot_reach_never_counts_as_in_place() {
    let start = Instant::now();
    for rect in [button(-100.0), button(400.0), Rect { width: 0.0, ..button(10.0) }] {
        assert_eq!(BoundsTracker::new(VIEWPORT).observe(open(rect), start, start, true), Placement::OutOfReach);
    }
}

#[test]
fn an_element_that_an_edge_cuts_off_is_in_place_when_a_tap_reaches_the_part_that_shows() {
    let start = Instant::now();
    let cut = button(-90.0);
    assert_eq!(BoundsTracker::new(VIEWPORT).observe(open(cut), start, start, true), Placement::Still(cut));
    let covered = Some(Seen { rect: cut, reach: Reach::Covered, at: None });
    assert_eq!(
        BoundsTracker::new(VIEWPORT).observe(covered, start, start, true),
        Placement::OutOfReach,
        "its center is off the screen, and nothing else of it takes a tap"
    );
}

#[test]
fn an_element_that_never_gets_in_place_fails_with_the_reason() {
    let fails = |mut read: Box<dyn FnMut() -> Option<Seen>>| {
        let failure = wait_until_in_place(BoundsTracker::new(VIEWPORT), &call(Duration::from_millis(120)), || Ok(read())).expect_err("it is never in place");
        (failure.code, failure.message)
    };
    let mut x = 0.0;
    let sliding = move || {
        x += 3.0;
        open(button(x))
    };
    assert_eq!(fails(Box::new(sliding)), (DriverErrorCode::ElementNotActionable, "tap: the element never stopped moving".into()));
    assert_eq!(fails(Box::new(|| open(button(-100.0)))), (DriverErrorCode::ElementNotActionable, "tap: the element is off the screen".into()));
    assert_eq!(fails(Box::new(|| None)), (DriverErrorCode::ElementNotFound, "tap: the element is gone from the screen".into()));
    let held = wait_until_in_place(BoundsTracker::new(VIEWPORT), &call(Duration::from_secs(60)), || Ok(open(button(10.0))));
    assert_eq!(held, Ok(Hold { rect: button(10.0), moves: false }));
}

#[test]
fn an_element_that_is_disabled_or_covered_is_waited_for_and_never_tapped() {
    let start = Instant::now();
    let shut = |reach| Some(Seen { rect: button(10.0), reach, at: None });
    for (reach, why) in [
        (Reach::Disabled, "the element is disabled"),
        (Reach::Covered, "something covers the element"),
        (Reach::Dropped, "the app takes no touches while its screen changes"),
    ] {
        assert_eq!(BoundsTracker::new(VIEWPORT).observe(shut(reach), start, start, true), Placement::Blocked(reach));
        let failure =
            wait_until_in_place(BoundsTracker::new(VIEWPORT), &call(Duration::from_millis(120)), || Ok(shut(reach))).expect_err("a tap would miss it");
        assert_eq!((failure.code, failure.delivered), (DriverErrorCode::ElementNotActionable, false));
        assert!(failure.message.contains(why), "{}", failure.message);
    }
    // The call runs out inside a read, with one behind it.
    let mut first = true;
    let late = || {
        if std::mem::take(&mut first) { Ok(shut(Reach::Covered)) } else { Err(DriverFailure::new(DriverErrorCode::Timeout, "tap: out of time")) }
    };
    let failure = wait_until_in_place(BoundsTracker::new(VIEWPORT), &call(Duration::from_secs(60)), late).expect_err("it is covered");
    assert_eq!((failure.code, failure.message.as_str()), (DriverErrorCode::ElementNotActionable, "tap: something covers the element"));
    let unread = || Err(DriverFailure::new(DriverErrorCode::Timeout, "tap: out of time"));
    assert_eq!(
        wait_until_in_place(BoundsTracker::new(VIEWPORT), &call(Duration::from_secs(60)), unread).expect_err("nothing was seen").code,
        DriverErrorCode::Timeout
    );
    // The alert over it closes after a few reads.
    let mut reads = 0;
    let uncovered = || {
        reads += 1;
        Ok(if reads < 4 { shut(Reach::Covered) } else { open(button(10.0)) })
    };
    assert_eq!(wait_until_in_place(BoundsTracker::new(VIEWPORT), &call(Duration::from_secs(60)), uncovered).map(|held| held.rect), Ok(button(10.0)));
    assert!(reads >= 4);
}

/// Reads of a button that glides: one every 50 ms that takes 10 ms, each with the button at the `x` of its number.
fn glide(tracker: &mut BoundsTracker, start: Instant, reads: std::ops::Range<u64>, x: impl Fn(u64) -> f64) -> Vec<Placement> {
    let at = |ms| start + Duration::from_millis(ms);
    reads.map(|read| tracker.observe(open(button(x(read))), at(read * 50), at(read * 50 + 10), false)).collect()
}

#[test]
fn an_element_that_never_stops_is_met_where_its_course_takes_it() {
    let start = Instant::now();
    let mut tracker = BoundsTracker::new(VIEWPORT);
    // 160 points a second to the right, as far as the 21st read, and back from there.
    let x = |read: u64| 10.0 + 8.0 * if read <= 21 { read as f64 } else { 42.0 - read as f64 };
    let seen = glide(&mut tracker, start, 0..25, x);
    assert!(seen[..21].iter().all(|placement| *placement == Placement::Moving), "it may yet come to rest: {seen:?}");
    // Half the read and a frame later it is 3.36 points further.
    let Placement::Passing(met) = seen[21] else { panic!("it moved for a second: {:?}", seen[21]) };
    assert!((met.x - (x(21) + 3.36)).abs() < 0.01 && met.y == 700.0, "{met:?}");
    assert_eq!(seen[22], Placement::Moving, "it turned, so where it goes is not known");
    let Placement::Passing(met) = seen[23] else { panic!("it keeps its new course: {:?}", seen[23]) };
    assert!((met.x - (x(23) - 3.36)).abs() < 0.01, "{met:?}");
}

#[test]
fn an_element_that_rests_jumps_or_takes_no_tap_is_not_met_on_its_way() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let along = |read: u64| 10.0 + 8.0 * read as f64;
    let mut tracker = BoundsTracker::new(VIEWPORT);
    glide(&mut tracker, start, 0..10, along);
    assert_eq!(tracker.observe(open(button(82.0)), at(500), at(510), false), Placement::Still(button(82.0)), "it came to rest");
    let again = glide(&mut tracker, start, 11..31, |read| 82.0 + 8.0 * (read - 10) as f64);
    assert!(again.iter().all(|placement| *placement == Placement::Moving), "the second starts over: {again:?}");

    let mut tracker = BoundsTracker::new(VIEWPORT);
    let wraps = glide(&mut tracker, start, 0..24, |read| 10.0 + 8.0 * (read % 22) as f64);
    assert_eq!(wraps[22], Placement::Moving, "it jumped back to where it started");

    let mut tracker = BoundsTracker::new(VIEWPORT);
    let leaves = glide(&mut tracker, start, 0..40, |read| 10.0 + 9.0 * read as f64);
    assert!(
        leaves[21..].iter().any(|placement| matches!(placement, Placement::Passing(_))) && leaves[39] == Placement::Moving,
        "it left the screen: {leaves:?}"
    );

    let mut tracker = BoundsTracker::new(VIEWPORT);
    let covered = |read| Some(Seen { rect: button(along(read)), reach: Reach::Covered, at: None });
    let covered = (0..30).map(|read| tracker.observe(covered(read), at(read * 50), at(read * 50 + 10), false));
    assert!(covered.into_iter().all(|placement| placement == Placement::Moving));

    let mut tracker = BoundsTracker::after_fling(VIEWPORT, at(60_000));
    assert!(glide(&mut tracker, start, 0..30, along).iter().all(|placement| *placement == Placement::Moving), "a list that coasts stops by itself");
}

#[test]
fn an_element_is_met_on_its_way_only_where_a_touch_stays_on_it_as_it_was_read() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    // 160 points a second to the right, read every 320 ms by reads that take 300 ms: half a read and a frame later it is
    // 26.56 points further.
    let last_of = |width: f64| {
        let mut tracker = BoundsTracker::new(VIEWPORT);
        let seen = |read: u64| open(Rect { width, ..button(10.0 + 51.2 * read as f64) });
        (0..6).map(|read| tracker.observe(seen(read), at(read * 320), at(read * 320 + 300), false)).last()
    };
    let Some(Placement::Passing(met)) = last_of(100.0) else { panic!("it is 100 points wide: {:?}", last_of(100.0)) };
    assert!((met.x - (266.0 + 26.56)).abs() < 0.01 && met.height == 44.0, "it goes sideways, so its height is not in the way: {met:?}");
    assert_eq!(last_of(40.0), Some(Placement::Moving), "a touch that far on misses a button 40 points wide that stopped");

    // The same button, touched 10 points from one of its ends: the point goes as far as the button does.
    let touched = |from_left: f64| {
        let mut tracker = BoundsTracker::new(VIEWPORT);
        let seen = |read: u64| {
            let rect = button(10.0 + 51.2 * read as f64);
            Some(Seen { rect, reach: Reach::Open, at: Some(Point { x: rect.x + from_left, y: rect.center().y }) })
        };
        (0..6).map(|read| tracker.observe(seen(read), at(read * 320), at(read * 320 + 300), false)).last()
    };
    assert!(matches!(touched(10.0), Some(Placement::Passing(_))), "the point is still on the button as it was read");
    assert_eq!(touched(90.0), Some(Placement::Moving), "a touch 26 points past its end misses a button that stopped");
}

/// A touch goes to the center of an element, so that is what has a course. The corner of one that changes its size goes
/// another way: it moves while a button only swells, and lags behind one that grows as it glides.
#[test]
fn an_element_that_changes_its_size_is_met_where_its_center_goes() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let around = |x: f64, width: f64| Rect { x: x - width / 2.0, y: 700.0 - width / 4.0, width, height: width / 2.0 };
    // Reads every 50 ms that take 10 ms, of a button that swells by 80 points a second and shrinks back every half second.
    let width = |read: u64| 60.0 + 4.0 * if read % 20 < 10 { (read % 20) as f64 } else { 20.0 - (read % 20) as f64 };
    let mut tracker = BoundsTracker::new(VIEWPORT);
    let swells: Vec<Placement> = (0..26).map(|read| tracker.observe(open(around(200.0, width(read))), at(read * 50), at(read * 50 + 10), false)).collect();
    assert!(swells[..21].iter().all(|placement| *placement == Placement::Moving), "it may yet come to rest: {swells:?}");
    for (read, placement) in swells.iter().enumerate().skip(21) {
        let Placement::Passing(met) = placement else { panic!("it swelled for a second, read {read}: {placement:?}") };
        assert!((met.center().x - 200.0).abs() < 0.01 && (met.center().y - 700.0).abs() < 0.01, "its middle never moved: {met:?}");
    }

    // The same reads of one that goes 160 points a second to the right and grows by 80 a second: its left edge goes at 120.
    let mut tracker = BoundsTracker::new(VIEWPORT);
    let grows = (0..23).map(|read| tracker.observe(open(around(60.0 + 8.0 * read as f64, 60.0 + 4.0 * read as f64)), at(read * 50), at(read * 50 + 10), false));
    let Some(Placement::Passing(met)) = grows.last() else { panic!("it moved for a second") };
    // Half the read and a frame later its middle is 3.36 points further.
    assert!((met.center().x - (60.0 + 8.0 * 22.0 + 3.36)).abs() < 0.01 && met.width == 148.0, "{met:?}");
}

#[test]
fn what_goes_on_does_so_only_through_looks_that_come_close_together_and_find_the_same_on_the_screen() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let (gap, long) = (Duration::from_secs(3), Duration::from_secs(1));
    let mut draws = GoingOn::default();
    draws.note(true, "list", at(0), gap);
    draws.note(true, "list", at(900), gap);
    assert!(!draws.lasted(long, at(900)) && draws.lasted(long, at(1000)));
    draws.note(true, "sheet", at(1100), gap);
    assert!(!draws.lasted(long, at(2000)) && draws.lasted(long, at(2100)), "something else on the screen may be on its way");
    draws.note(true, "sheet", at(5100), gap);
    assert!(!draws.lasted(long, at(6000)) && draws.lasted(long, at(6100)), "nobody looked for as long as the gap");
    draws.hold(true, at(8000), gap);
    assert!(draws.lasted(long, at(8000)), "a look within the gap that found it so keeps it going");
    draws.hold(true, at(11_000), gap);
    assert!(!draws.lasted(Duration::ZERO, at(11_000)), "a look after the gap ends it");
    draws.hold(true, at(11_100), gap);
    assert!(!draws.lasted(Duration::ZERO, at(11_100)), "such a look begins nothing");
    draws.note(true, "sheet", at(11_200), gap);
    draws.hold(false, at(11_300), gap);
    assert!(!draws.lasted(Duration::ZERO, at(11_300)), "a look that found it over ends it");
}
