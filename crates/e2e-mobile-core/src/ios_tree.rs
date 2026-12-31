//! What the elements of an iOS app mean, however they were read: through a simulator's own bridge or an XCTest runner.

use crate::types::{AlertAction, Checked, Mixed, Outcome, Point, RawNode, Rect};

macro_rules! element_types {
    ($($name:ident,)*) => {
        /// `XCUIElement.ElementType`, whose raw values are the positions in this list.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u16)]
        pub enum ElementType {
            $($name,)*
        }

        impl ElementType {
            const ALL: &[Self] = &[$(Self::$name,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$name => stringify!($name),)*
                }
            }
        }
    };
}

element_types! {
    Any, Other, Application, Group, Window, Sheet, Drawer, Alert, Dialog, Button, RadioButton, RadioGroup, CheckBox,
    DisclosureTriangle, PopUpButton, ComboBox, MenuButton, ToolbarButton, Popover, Keyboard, Key, NavigationBar,
    TabBar, TabGroup, Toolbar, StatusBar, Table, TableRow, TableColumn, Outline, OutlineRow, Browser, CollectionView,
    Slider, PageIndicator, ProgressIndicator, ActivityIndicator, SegmentedControl, Picker, PickerWheel, Switch,
    Toggle, Link, Image, Icon, SearchField, ScrollView, ScrollBar, StaticText, TextField, SecureTextField, DatePicker,
    TextView, Menu, MenuItem, MenuBar, MenuBarItem, Map, WebView, IncrementArrow, DecrementArrow, Timeline,
    RatingIndicator, ValueIndicator, SplitGroup, Splitter, RelevanceIndicator, ColorWell, HelpTag, Matte, DockItem,
    Ruler, RulerMarker, Grid, LevelIndicator, Cell, LayoutArea, LayoutItem, Handle, Stepper, Tab, TouchBar,
    StatusItem,
}

impl ElementType {
    /// `Other` for a value that XCTest has no name for.
    pub fn from_raw(raw: u32) -> Self {
        usize::try_from(raw).ok().and_then(|raw| Self::ALL.get(raw)).copied().unwrap_or(Self::Other)
    }
}

/// The least width and height of a clear part of an element that a tap aims for.
pub const CLEAR_PART: f64 = 8.0;
/// How far around a point a tap has to reach an element too, for the point to count as inside what shows of it.
const EDGE: f64 = 2.0;
/// How many points across an element, and as many down it, are tried for one where a tap reaches it.
const TRIED_ACROSS: usize = 5;

/// What accessibility finds at a point, as seen from an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    /// The element, or a part of it.
    Own,
    /// What the element is in, or something that is not listed. Neither says whether a tap there reaches the element: UIKit
    /// names the holder for every part of a group that it reads out as one.
    Around,
    /// Something else, which takes the touch, or nothing at all.
    Other,
    /// No answer, which says nothing of the point.
    Unread,
}

/// What accessibility says of an element that is to take a tap, however it is asked.
pub trait Asked {
    /// What it finds at each of `points`, in their order.
    fn find(&mut self, points: &[Point]) -> Outcome<Vec<Found>>;

    /// The frame of what scrolls in front of the element at `tap`. Such a view takes a touch in all of its frame, also where
    /// it shows nothing, and there accessibility finds the element behind it.
    fn scroller_in_front(&mut self, tap: Point) -> Outcome<Option<Rect>>;
}

/// Where a tap reaches an element that reads as clear, of which `shown` is on the screen: `tap`, or the middle of the part
/// where accessibility finds the element when it finds something else at `tap` or right beside it, or nowhere when it finds
/// something else all over the element. The elements do not say which of two views is in front of the other, nor what a
/// view that does not scroll cuts off, and accessibility does.
///
/// When accessibility does not answer for `tap`, the elements are all there is to go by, and the tap goes there. Once it
/// found something else there or right beside it, a point that is left open leaves the element covered for now, unless it
/// is found at another one: the next look asks again.
///
/// A point where the element is found is no point to tap while something scrolls in front of it there, wherever on the
/// element the point is.
pub fn reached(shown: Rect, tap: Point, asked: &mut impl Asked) -> Outcome<Option<Point>> {
    // A point on the very edge of what shows is found as the element, and a touch there misses it.
    let (across, down) = (EDGE.min(shown.width / 4.0), EDGE.min(shown.height / 4.0));
    let beside = [(-across, 0.0), (across, 0.0), (0.0, -down), (0.0, down)].map(|(x, y)| Point { x: tap.x + x, y: tap.y + y });
    let near: Vec<Point> = std::iter::once(tap).chain(beside.into_iter().filter(|point| shown.contains(*point))).collect();
    let found = asked.find(&near)?;
    let first = found.first().copied().unwrap_or(Found::Unread);
    let is_beside_other = found.contains(&Found::Other);
    if first == Found::Around || first == Found::Unread && !is_beside_other {
        return Ok(Some(tap));
    }
    if first == Found::Own && !is_beside_other {
        let Some(taken) = asked.scroller_in_front(tap)? else { return Ok(Some(tap)) };
        let Some(beside) = clear_part(shown, &[taken], CLEAR_PART).map(|part| part.center()) else { return Ok(None) };
        let reaches = asked.find(&[beside])? == [Found::Own];
        return Ok(reaches.then_some(beside));
    }
    let part = |step: usize, length: f64| (step as f64 + 0.5) / TRIED_ACROSS as f64 * length;
    let across = |step: usize| Point { x: shown.x + part(step % TRIED_ACROSS, shown.width), y: shown.y + part(step / TRIED_ACROSS, shown.height) };
    let points: Vec<Point> = (0..TRIED_ACROSS * TRIED_ACROSS).map(across).collect();
    let tried = asked.find(&points)?;
    let is_open = tried.contains(&Found::Unread);
    // The frames of what scrolls in front of the element. Accessibility finds the element in the part of such a frame that
    // shows nothing, and a touch there goes to the scroller, so no point in one is a point to tap.
    let mut taken: Vec<Rect> = Vec::new();
    loop {
        let is_beside = |point: &Point| !taken.iter().any(|frame| frame.contains(*point));
        let middle_of = |kind: Found| {
            let found = points.iter().zip(&tried).filter(|(point, found)| **found == kind && is_beside(point));
            let points: Vec<Point> = found.map(|(point, _)| *point).collect();
            let count = points.len() as f64;
            let middle = Point { x: points.iter().map(|point| point.x).sum::<f64>() / count, y: points.iter().map(|point| point.y).sum::<f64>() / count };
            let off = |point: &Point| (point.x - middle.x).hypot(point.y - middle.y);
            points.iter().copied().min_by(|a, b| off(a).total_cmp(&off(b)))
        };
        let unsure = || middle_of(Found::Around).or((first == Found::Own).then_some(tap).filter(is_beside));
        let Some(chosen) = middle_of(Found::Own).or_else(|| if is_open { None } else { unsure() }) else { return Ok(None) };
        // Every frame that is taken holds the point that was chosen, so there is one point less to choose from each time.
        let Some(frame) = asked.scroller_in_front(chosen)?.filter(|frame| frame.contains(chosen)) else { return Ok(Some(chosen)) };
        taken.push(frame);
    }
}

/// An element of a tree that is a list in depth-first order.
pub trait Nested {
    fn depth(&self) -> u32;
}

impl Nested for RawNode {
    fn depth(&self) -> u32 {
        self.depth
    }
}

/// For each node, the position after its last descendant.
pub fn subtree_ends<T: Nested>(nodes: &[T]) -> Vec<usize> {
    let mut ends = vec![nodes.len(); nodes.len()];
    let mut open: Vec<usize> = Vec::new();
    for (at, node) in nodes.iter().enumerate() {
        while let Some(last) = open.pop_if(|last| nodes[*last].depth() >= node.depth()) {
            ends[last] = at;
        }
        open.push(at);
    }
    ends
}

/// Leaves the identifier of a view to the part of it that has the same one and the same frame, and its label too when that
/// is the same. On iOS 26 SwiftUI names the view that holds a button of its toolbar after that button: one identifier would
/// find two.
pub fn name_held_alone(nodes: &mut [RawNode], ends: &[usize]) {
    for at in 0..nodes.len() {
        let holder = &nodes[at];
        if holder.role != ElementType::Other.name() || holder.identifier.is_none() {
            continue;
        }
        let held = nodes[at + 1..ends[at]].iter().find(|part| part.identifier == holder.identifier && part.rect == holder.rect);
        let Some(same_label) = held.map(|held| held.label == holder.label) else { continue };
        nodes[at].identifier = None;
        if same_label {
            nodes[at].label = None;
        }
    }
}

/// The roles React Native spells into the value of a view that UIKit has no trait for.
const REACT_NATIVE_ROLES: [&str; 16] = [
    "alert",
    "checkbox",
    "combo box",
    "menu",
    "menu bar",
    "menu item",
    "progress bar",
    "radio button",
    "radio group",
    "scroll bar",
    "spin button",
    "switch",
    "tab",
    "tab list",
    "timer",
    "tool bar",
];

/// What React Native put at the start of a value: `radio button, checked`.
#[derive(Debug, Default, PartialEq)]
pub struct Spoken {
    pub role: Option<&'static str>,
    pub checked: Option<Checked>,
}

/// Reads the role and the state as the engine does, whose `reactNativeValue` takes `expanded` from the same words. A button
/// that has its role from UIKit says its state alone. The value of a text is what it shows, and never belongs here.
pub fn spoken(value: &str) -> Spoken {
    let mut words = value.split(", ").peekable();
    let role = words.peek().and_then(|word| REACT_NATIVE_ROLES.into_iter().find(|role| role.eq_ignore_ascii_case(word)));
    if role.is_some() {
        words.next();
    }
    let mut checked = None;
    for word in words {
        checked = match word.to_ascii_lowercase().as_str() {
            "checked" => Some(Checked::State(true)),
            "unchecked" => Some(Checked::State(false)),
            "mixed" => Some(Checked::Mixed(Mixed::Mixed)),
            "expanded" | "collapsed" | "busy" => checked,
            _ => break,
        };
    }
    Spoken { role, checked }
}

/// The state in the value of a control that is on or off by itself, such as a switch.
pub fn toggled(value: &str) -> Option<Checked> {
    match value {
        "0" => Some(Checked::State(false)),
        "1" => Some(Checked::State(true)),
        "2" => Some(Checked::Mixed(Mixed::Mixed)),
        _ => spoken(value).checked,
    }
}

/// Lists the nodes of an app that another one covers after the nodes of that one. Nobody can see or touch them.
pub fn put_behind(nodes: &mut Vec<RawNode>, behind: Vec<RawNode>, bundle_id: &str) {
    let first = nodes.len() as u32;
    let hidden = |node: RawNode| RawNode {
        index: first + node.index,
        invisible: true,
        hittable: false,
        focused: false,
        behind: true,
        bundle_id: Some(bundle_id.into()),
        ..node
    };
    nodes.extend(behind.into_iter().map(hidden));
}

/// The button of an alert whose label says that it accepts or dismisses it. `None` in a language not listed here, where the
/// place of a button has to tell.
pub fn alert_button(labels: &[&str], action: AlertAction) -> Option<usize> {
    // What people tap, the likeliest first.
    const ACCEPTS: [&str; 9] = ["allow while using app", "allow full access", "allow", "ok", "open", "continue", "yes", "install", "allow once"];
    const REFUSES: [&str; 11] = ["don't allow", "cancel", "not now", "no", "close", "ask app not to track", "deny", "later", "dismiss", "decline", "skip"];
    let labels: Vec<String> = labels.iter().map(|label| plain(label)).collect();
    let named = |known: &[&str]| known.iter().find_map(|known| labels.iter().position(|label| label == known));
    let refuses = |label: &String| REFUSES.contains(&label.as_str()) || label.starts_with("don't ") || label.starts_with("ask app not to");
    match action {
        // Beside a button that refuses, any other one agrees.
        AlertAction::Accept => named(&ACCEPTS).or_else(|| labels.iter().any(refuses).then(|| labels.iter().position(|label| !refuses(label))).flatten()),
        AlertAction::Dismiss => named(&REFUSES).or_else(|| labels.iter().position(refuses)),
    }
}

/// The button that cancels a sheet which a tap beside it dismisses too. Every other button of such a sheet is one of its
/// actions, whatever it is called: "Don't Save" throws the changes away.
pub fn cancel_button(labels: &[&str]) -> Option<usize> {
    labels.iter().position(|label| plain(label) == "cancel")
}

/// Why a sheet of actions is not dismissed: every button of it is one of its actions unless it says that it cancels,
/// wherever it is and whatever it refuses, and a tap on one would choose it.
pub const NO_WAY_OUT: &str = "the sheet shows no button that cancels it and has no room beside it for a tap, so only one of its actions would close it";
pub const NO_WAY_OUT_HINT: &str = "tap the button that closes the sheet, found by its label";

/// The largest part of `rect` that is beside everything `taken`, found by cutting off what is in its middle. A part that
/// is less than `least` wide or high is no place for a tap.
pub fn clear_part(mut rect: Rect, taken: &[Rect], least: f64) -> Option<Rect> {
    while let Some(other) = taken.iter().find(|other| other.contains(rect.center())) {
        let Rect { x, y, width, height } = rect;
        let (right, bottom) = (other.x + other.width, other.y + other.height);
        let parts = [
            Rect { height: other.y - y, ..rect },
            Rect { y: bottom, height: y + height - bottom, ..rect },
            Rect { width: other.x - x, ..rect },
            Rect { x: right, width: x + width - right, ..rect },
        ];
        rect = parts.into_iter().filter(|part| part.width >= least && part.height >= least).max_by(|a, b| a.area().total_cmp(&b.area()))?;
    }
    Some(rect)
}

/// A label as it is compared. iOS writes the apostrophe of "Don't" as a typographic one.
fn plain(label: &str) -> String {
    label.trim().replace('\u{2019}', "'").to_lowercase()
}

/// The button that accepts or dismisses an alert by where it is, for labels that `alert_button` does not know. UIKit puts
/// the button that goes on last in a row, on the right, and a stack of them with the one that cancels at the end.
pub fn alert_button_by_place(frames: &[Rect], action: AlertAction) -> Option<usize> {
    let first = frames.first()?;
    let row = frames.iter().all(|frame| (frame.y - first.y).abs() < 1.0);
    let buttons = frames.iter().enumerate();
    let chosen = match (action, row) {
        (AlertAction::Accept, true) => buttons.max_by(|(_, a), (_, b)| a.x.total_cmp(&b.x)),
        (AlertAction::Dismiss, true) => buttons.min_by(|(_, a), (_, b)| a.x.total_cmp(&b.x)),
        (AlertAction::Accept, false) => buttons.min_by(|(_, a), (_, b)| a.y.total_cmp(&b.y)),
        (AlertAction::Dismiss, false) => buttons.max_by(|(_, a), (_, b)| a.y.total_cmp(&b.y)),
    };
    chosen.map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From `XCUIElementType.h`.
    #[test]
    fn a_type_has_the_number_xctest_gives_it() {
        use ElementType::*;
        let numbers =
            [(Any, 0), (Button, 9), (TabBar, 22), (StatusBar, 25), (PickerWheel, 39), (Icon, 44), (StaticText, 48), (Map, 57), (Cell, 75), (StatusItem, 82)];
        for (kind, raw) in numbers {
            assert_eq!((kind as u32, ElementType::from_raw(raw)), (raw, kind));
        }
        assert_eq!((ElementType::ALL.len(), ElementType::from_raw(83), TabBar.name()), (83, Other, "TabBar"));
    }

    /// Answers from `near` for the points at and beside the tap, and from `grid` for the ones all over the element.
    struct Answers<'a> {
        near: &'a [Found],
        grid: &'a dyn Fn(Point) -> Found,
    }

    impl Asked for Answers<'_> {
        fn find(&mut self, points: &[Point]) -> Outcome<Vec<Found>> {
            Ok(if points.len() == 5 { self.near.to_vec() } else { points.iter().map(|point| (self.grid)(*point)).collect() })
        }

        fn scroller_in_front(&mut self, _: Point) -> Outcome<Option<Rect>> {
            Ok(None)
        }
    }

    #[test]
    fn a_point_that_is_left_open_does_not_undo_what_was_found_at_another() {
        use Found::*;
        let shown = Rect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        let tap = shown.center();
        let aim = |near: [Found; 5], grid: &dyn Fn(Point) -> Found| reached(shown, tap, &mut Answers { near: &near, grid }).unwrap();
        let right = |point: Point, rest: Found| if point.x > 80.0 { Own } else { rest };
        let beside = Some(Point { x: 90.0, y: 50.0 });

        assert_eq!(aim([Unread; 5], &|_| unreachable!("nothing was found over it")), Some(tap));
        assert_eq!(aim([Own, Unread, Unread, Unread, Unread], &|_| unreachable!("the element was found at the tap")), Some(tap));
        assert_eq!(aim([Other, Unread, Unread, Unread, Unread], &|_| Unread), None, "the cover was found before a read failed");
        assert_eq!(aim([Unread, Unread, Other, Unread, Unread], &|_| Unread), None, "a cover right beside the tap");
        assert_eq!(aim([Own, Other, Unread, Unread, Unread], &|_| Unread), None, "a cover right beside the element");
        assert_eq!(aim([Other, Unread, Unread, Unread, Unread], &|point| right(point, Unread)), beside, "the element was found at some points");
        assert_eq!(aim([Other; 5], &|point| if point.x > 80.0 { Around } else { Unread }), None, "what it is in may not be all there is to find");
        assert_eq!(aim([Other; 5], &|point| if point.x > 80.0 { Around } else { Other }), beside, "every point has an answer");
    }

    #[test]
    fn a_subtree_ends_at_the_next_node_that_is_no_deeper() {
        let nodes = [0, 1, 2, 3, 1, 1, 2].map(|depth| RawNode::new(0, depth, "Other"));
        assert_eq!(subtree_ends(&nodes), [7, 4, 4, 4, 5, 7, 7]);
        assert_eq!(subtree_ends::<RawNode>(&[]), [0; 0]);
    }

    #[test]
    fn a_state_is_found_among_the_words_after_the_role() {
        let (on, off, mixed) = (Some(Checked::State(true)), Some(Checked::State(false)), Some(Checked::Mixed(Mixed::Mixed)));
        for (value, role, checked) in [
            ("checkbox, checked", Some("checkbox"), on),
            ("Radio Button, Unchecked, busy", Some("radio button"), off),
            ("checkbox, busy, mixed", Some("checkbox"), mixed),
            ("menu item, expanded, checked, 3 items", Some("menu item"), on),
            ("combo box, collapsed, Red, checked", Some("combo box"), None),
            ("checked", None, on),
            ("Red, checked", None, None),
            ("", None, None),
        ] {
            assert_eq!(spoken(value), Spoken { role, checked }, "{value}");
        }
        assert_eq!(["0", "1", "2", "checked", "50%"].map(toggled), [off, on, mixed, on, None]);
    }

    #[test]
    fn an_alert_is_answered_by_the_words_people_go_by() {
        let both = |labels: &[&str]| (alert_button(labels, AlertAction::Accept), alert_button(labels, AlertAction::Dismiss));
        for (labels, accepts, dismisses) in [
            (&["Don\u{2019}t Allow", "Allow"][..], Some(1), Some(0)),
            (&["Allow Paste", "Don't Allow Paste"], Some(0), Some(1)),
            (&["Allow Once", "Allow While Using App", "Don\u{2019}t Allow"], Some(1), Some(2)),
            (&["Ask App Not to Track", "Allow"], Some(1), Some(0)),
            (&["Cancel", "Delete"], Some(1), Some(0)),
            (&["No", "Cancel", "Yes"], Some(2), Some(1)),
            (&["OK"], Some(0), None),
            (&["Cancel"], None, Some(0)),
            (&["Abbrechen", "Weiter"], None, None),
            (&[], None, None),
        ] {
            assert_eq!(both(labels), (accepts, dismisses), "{labels:?}");
        }
    }

    #[test]
    fn an_alert_in_a_language_not_listed_is_answered_by_where_its_buttons_are() {
        let frame = |x: f64, y: f64| Rect { x, y, width: 135.0, height: 44.0 };
        let both = |frames: &[Rect]| (alert_button_by_place(frames, AlertAction::Accept), alert_button_by_place(frames, AlertAction::Dismiss));
        assert_eq!(both(&[frame(66.0, 499.0), frame(201.0, 499.0)]), (Some(1), Some(0)), "side by side, the one that agrees last");
        assert_eq!(both(&[frame(66.0, 400.0), frame(66.0, 444.0), frame(66.0, 488.0)]), (Some(0), Some(2)), "a column, the one that cancels last");
        assert_eq!(both(&[frame(8.0, 700.0), frame(8.0, 766.0)]), (Some(0), Some(1)), "a sheet with one action, over the one that cancels");
        assert_eq!(both(&[frame(66.0, 499.0)]), (Some(0), Some(0)));
        assert_eq!(both(&[]), (None, None));
    }
}
