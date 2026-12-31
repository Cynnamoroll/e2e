//! What a snapshot says, from the elements the accessibility reader delivers.

use super::device::{LinkPrompt, is_running};
use crate::ios_tree::{
    self, Asked, CLEAR_PART, ElementType, Found, NO_WAY_OUT, NO_WAY_OUT_HINT, Nested, Spoken, name_held_alone, spoken, subtree_ends, toggled,
};
use crate::settle::Seen;
use crate::types::*;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

/// Raw values of `XCUIElementType`.
pub mod kind {
    use crate::ios_tree::ElementType;

    pub const ANY: u16 = ElementType::Any as u16;
    pub const OTHER: u16 = ElementType::Other as u16;
    pub const APPLICATION: u16 = ElementType::Application as u16;
    pub const GROUP: u16 = ElementType::Group as u16;
    pub const WINDOW: u16 = ElementType::Window as u16;
    pub const SHEET: u16 = ElementType::Sheet as u16;
    pub const DRAWER: u16 = ElementType::Drawer as u16;
    pub const ALERT: u16 = ElementType::Alert as u16;
    pub const DIALOG: u16 = ElementType::Dialog as u16;
    pub const BUTTON: u16 = ElementType::Button as u16;
    pub const RADIO_BUTTON: u16 = ElementType::RadioButton as u16;
    pub const CHECK_BOX: u16 = ElementType::CheckBox as u16;
    pub const POPOVER: u16 = ElementType::Popover as u16;
    pub const KEYBOARD: u16 = ElementType::Keyboard as u16;
    pub const KEY: u16 = ElementType::Key as u16;
    pub const NAVIGATION_BAR: u16 = ElementType::NavigationBar as u16;
    pub const TAB_BAR: u16 = ElementType::TabBar as u16;
    pub const TOOLBAR: u16 = ElementType::Toolbar as u16;
    pub const STATUS_BAR: u16 = ElementType::StatusBar as u16;
    pub const TABLE: u16 = ElementType::Table as u16;
    pub const COLLECTION_VIEW: u16 = ElementType::CollectionView as u16;
    pub const SLIDER: u16 = ElementType::Slider as u16;
    pub const PAGE_INDICATOR: u16 = ElementType::PageIndicator as u16;
    pub const PROGRESS_INDICATOR: u16 = ElementType::ProgressIndicator as u16;
    pub const ACTIVITY_INDICATOR: u16 = ElementType::ActivityIndicator as u16;
    pub const PICKER_WHEEL: u16 = ElementType::PickerWheel as u16;
    pub const SWITCH: u16 = ElementType::Switch as u16;
    pub const TOGGLE: u16 = ElementType::Toggle as u16;
    pub const LINK: u16 = ElementType::Link as u16;
    pub const IMAGE: u16 = ElementType::Image as u16;
    pub const ICON: u16 = ElementType::Icon as u16;
    pub const SEARCH_FIELD: u16 = ElementType::SearchField as u16;
    pub const SCROLL_VIEW: u16 = ElementType::ScrollView as u16;
    pub const STATIC_TEXT: u16 = ElementType::StaticText as u16;
    pub const TEXT_FIELD: u16 = ElementType::TextField as u16;
    pub const SECURE_TEXT_FIELD: u16 = ElementType::SecureTextField as u16;
    pub const TEXT_VIEW: u16 = ElementType::TextView as u16;
    pub const DISCLOSURE_TRIANGLE: u16 = ElementType::DisclosureTriangle as u16;
    pub const CELL: u16 = ElementType::Cell as u16;
    pub const MAP: u16 = ElementType::Map as u16;
    pub const WEB_VIEW: u16 = ElementType::WebView as u16;
    /// Content of another process, such as a web page. Not in XCTest's public table.
    pub const REMOTE: u16 = 83;
}
use kind::*;

/// Bits of `UIAccessibilityTraits`, by number.
mod trait_bit {
    pub const BUTTON: u32 = 0;
    pub const LINK: u32 = 1;
    pub const IMAGE: u32 = 2;
    pub const SELECTED: u32 = 3;
    pub const KEYBOARD_KEY: u32 = 5;
    pub const STATIC_TEXT: u32 = 6;
    pub const NOT_ENABLED: u32 = 8;
    pub const HEADING: u32 = 16;
    pub const TEXT_ENTRY: u32 = 18;
    pub const PICKER: u32 = 19;
    pub const IS_EDITING: u32 = 21;
    pub const LAUNCH_ICON: u32 = 22;
    pub const SECURE: u32 = 24;
    pub const TAB_BUTTON: u32 = 28;
    pub const WEB_CONTENT_MAP: u32 = 36;
    pub const TEXT_AREA: u32 = 47;
    pub const TOGGLE_BUTTON: u32 = 53;
    pub const ALERT: u32 = 56;
}

const SCROLL_INDICATOR: &str = "_UIScrollViewScrollIndicator";
pub(super) const KEYBOARD_WINDOW: &str = "UIRemoteKeyboardWindow";
/// Holds one view controller that is presented over others, such as a sheet, and stands right under the window.
const PRESENTATION: &str = "UITransitionView";
/// Holds the view of each view controller that a container, such as a navigation controller, shows. During a push it holds
/// two, and it stays the same one afterwards.
const CONTROLLER_HOLDER: &str = "UIViewControllerWrapperView";
/// What a presentation draws and takes touches on, without the dimmed rest of the screen.
const PRESENTED: &str = "UIDropShadowView";
const DIMMING: &str = "UIDimmingView";
/// What the popover of a compact date picker draws on. The view that holds it fills the screen.
const DATE_PLATTER: &str = "_UIDatePickerOverlayPlatterView";
/// How far below its presentation a popover is at most: the platter of a date picker is the farthest.
const PANEL_DEPTH: u32 = 3;
/// The identifier of the element, as large as the screen, that dismisses a popover. It stands for what is around the popover,
/// though UIKit may list it after.
const AROUND_POPOVER: &str = "PopoverDismissRegion";
/// Holds the menu of a button or of a long press for as long as it is open, and is as large as the window.
const MENU: &str = "_UIContextMenuContainerView";
/// Draws how a button turns into its menu since iOS 26. While the menu is open it holds a copy of each item, beside the menu.
const MORPH: &str = "_UIMagicMorphView";
/// The strip above the keys that holds the suggestions. It takes every touch, also while an iPad has nothing to put in it.
/// iOS gives it either name: its own, or the one of the property that holds it.
const ASSISTANT: [&str; 2] = ["SystemInputAssistantView", "inputAssistantView"];
/// Holds the bar of a tab bar controller.
const TABS: &str = "_UITabContainerView";
/// Dims the view controller that another one is pushed over, or taken from.
const PUSHED: &str = "_UIParallaxDimmingView";

/// A bar taller than this share of the screen is a container of floating ones, and hides nothing by itself.
const TALLEST_BAR: f64 = 0.4;

/// How far beyond its frame a floating search bar of iOS 26 and later takes the touches of a simulator: up to 29 points
/// above it. Beside it was not measured, and counts alike.
const SEARCH_BAR_REACH: f64 = 30.0;

/// The tabs at the top of an iPad. They float over the navigation bar of a pushed screen, which the system lists after them.
const FLOATING_TAB_BAR: &str = "_UIFloatingTabBar";

/// A column of a split view on iOS 26 and later. The last one fills the screen, and the columns before it float over it.
const SPLIT_COLUMN: &str = "_UISplitViewControllerAdaptiveColumnView";

/// The identifier of the banner of a notification, in every language.
const BANNER: &str = "NotificationShortLookView";
/// How the identifier starts of the card that the home screen shows an app in. The app's bundle identifier follows.
const CARD: &str = "card:";
/// The app that draws the home screen, and what the system shows over an app.
const HOME_SCREEN: &str = "com.apple.springboard";

/// One element, with its frame on the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub depth: u32,
    pub kind: u16,
    pub traits: u64,
    pub frame: Rect,
    /// Where in the frame the app says that a tap is for the element. That is on the control of a form's row, which may take
    /// no tap beside it.
    pub activation: Option<Point>,
    /// The nearest public UIKit class.
    pub class: String,
    pub label: String,
    pub identifier: String,
    pub value: String,
    pub placeholder: String,
    /// The same for as long as the element lives. Empty when the system does not say.
    pub address: String,
    /// The app is on the way from one view controller to another.
    pub in_transition: bool,
    /// Whether the content it opens is open. Absent on one that opens none.
    pub expanded: Option<bool>,
    /// A descendant outside this scroller's frame passed UIKit's hit test with a visible point on screen.
    pub overflows: bool,
    /// A fill saw this field take the text that it shows. iOS shows text that reads like the placeholder as it shows none.
    pub holds_text: bool,
    /// The home screen draws it over the app in front, as it does the banner of a notification.
    pub system: bool,
    /// A view that it is in cuts it off whole, so nothing of it shows though its frame is on the screen.
    pub cut_off: bool,
    /// Accessibility finds it where it lies, so it shows there whatever was found on a view that it is in.
    pub in_place: bool,
}

impl Element {
    fn has(&self, bit: u32) -> bool {
        self.traits >> bit & 1 == 1
    }

    /// Whether the other is the same control, which the system lists twice. One that only fills the same frame is not.
    fn is_listed_again_as(&self, other: &Self) -> bool {
        if self.frame != other.frame || self.kind != other.kind {
            return false;
        }
        if !self.address.is_empty() && !other.address.is_empty() {
            return self.address == other.address;
        }
        let named = !(self.label.is_empty() && self.identifier.is_empty());
        named && (&self.label, &self.identifier) == (&other.label, &other.identifier)
    }

    pub fn is_field(&self) -> bool {
        matches!(self.kind, TEXT_FIELD | SECURE_TEXT_FIELD | TEXT_VIEW | SEARCH_FIELD)
    }

    /// A field that breaks no lines.
    pub fn has_one_line(&self) -> bool {
        matches!(self.kind, TEXT_FIELD | SECURE_TEXT_FIELD | SEARCH_FIELD)
    }

    pub fn is_secure(&self) -> bool {
        self.kind == SECURE_TEXT_FIELD || self.has(trait_bit::SECURE)
    }

    pub fn is_focused(&self) -> bool {
        self.has(trait_bit::IS_EDITING)
    }

    fn is_scroller(&self) -> bool {
        matches!(self.kind, SCROLL_VIEW | TABLE | COLLECTION_VIEW | WEB_VIEW)
    }

    fn clips_children(&self) -> bool {
        self.is_scroller() && !self.overflows
    }

    fn shows_hint(&self) -> bool {
        self.is_field() && !self.holds_text && !self.placeholder.is_empty() && (self.value.is_empty() || self.value == self.placeholder)
    }

    /// Whether UIKit says that a field takes text. A text field does also while it is disabled, and a text view only while it
    /// can be edited: one that cannot is read as static text. A text view whose app sets its traits says neither.
    fn takes_text(&self) -> Option<bool> {
        match self.is_field() {
            true if self.has(trait_bit::TEXT_ENTRY) => Some(true),
            true if self.kind == TEXT_VIEW && self.has(trait_bit::TEXT_AREA) => Some(false),
            _ => None,
        }
    }

    /// Whether a field holds text. A password's value is dots, one per character.
    pub fn is_filled(&self) -> bool {
        !self.value.is_empty() && !self.shows_hint()
    }

    /// Whether what looks like the placeholder may as well be text, since a field that holds the same words has the same value.
    /// A password can be taken only for a placeholder of dots.
    pub fn may_be_filled(&self) -> bool {
        self.shows_hint() && !self.value.is_empty() && (!self.is_secure() || self.value.chars().all(|char| char == '\u{2022}'))
    }

    /// What React Native spells into the value of its views, which UIKit knows as buttons at most. The value of anything else
    /// is content, such as the row of a wheel that says `Timer`.
    fn spoken(&self) -> Spoken {
        if matches!(self.kind, OTHER | BUTTON) { spoken(&self.value) } else { Spoken::default() }
    }

    /// Whether it takes a tap itself, unlike a view that only holds others.
    fn takes_tap(&self) -> bool {
        self.identifier != AROUND_POPOVER && (matches!(self.kind, BUTTON | LINK) || self.is_field() || self.toggles())
    }

    /// Whether UIKit itself says that it is on or off.
    fn toggles(&self) -> bool {
        matches!(self.kind, SWITCH | TOGGLE | CHECK_BOX | RADIO_BUTTON) || (self.kind == BUTTON && self.has(trait_bit::TOGGLE_BUTTON))
    }
}

impl Nested for Element {
    fn depth(&self) -> u32 {
        self.depth
    }
}

/// Maps UIKit's automation type to an `XCUIElementType`, as XCTest does: the tables are the ones of XCTAutomationSupport
/// (`XCTElementTypeFromAXAutomationType` and `XCTElementTypeFromClassAndTraits`) on iOS 27. The second covers what UIKit
/// leaves without a type, such as the fields of a web page.
pub fn element_kind(automation: u16, traits: u64, class: &str) -> u16 {
    use trait_bit::*;
    const BY_TRAIT: [(u32, u16); 12] = [
        (ALERT, kind::ALERT),
        (TEXT_AREA, TEXT_VIEW),
        (KEYBOARD_KEY, KEY),
        (PICKER, PICKER_WHEEL),
        (LAUNCH_ICON, ICON),
        (WEB_CONTENT_MAP, MAP),
        (TEXT_ENTRY, TEXT_FIELD),
        (BUTTON, kind::BUTTON),
        // A tab of the bar that floats at the top of an iPad.
        (TAB_BUTTON, kind::BUTTON),
        (LINK, kind::LINK),
        (IMAGE, kind::IMAGE),
        (STATIC_TEXT, kind::STATIC_TEXT),
    ];
    let has = |bit: u32| traits >> bit & 1 == 1;
    match automation {
        // An alert is typed as a sheet whatever its style.
        3..=8 if has(ALERT) => kind::ALERT,
        // A checkbox of a web page, which has no UIKit class. A toggle button of UIKit stays a button.
        kind::BUTTON if has(TOGGLE_BUTTON) && class == "NSObject" => SWITCH,
        // The title in the header of a SwiftUI group takes the type of the group.
        DISCLOSURE_TRIANGLE if has(STATIC_TEXT) && !has(BUTTON) => kind::STATIC_TEXT,
        // A text that its app says is a link, as React Native does for a `Text` with that role. UIKit types it by what it draws.
        kind::STATIC_TEXT if has(LINK) => kind::LINK,
        0 if has(TEXT_ENTRY) && has(SECURE) => SECURE_TEXT_FIELD,
        // A range input of a web page.
        0 if class == "UISlider" => SLIDER,
        0 => BY_TRAIT.iter().find(|(bit, _)| has(*bit)).map_or(OTHER, |(_, kind)| *kind),
        1..=8 => [APPLICATION, WINDOW, SHEET, DRAWER, GROUP, kind::ALERT, DIALOG, REMOTE][usize::from(automation) - 1],
        kind => kind,
    }
}

/// Whether SpringBoard shows the sheet that Face ID or Touch ID runs in, with nothing on it to press. The app under it is
/// what there is to read then. Once a try fails, the sheet has buttons.
pub fn only_authenticates(springboard: &[Element]) -> bool {
    let Some(at) = springboard.iter().position(|element| element.identifier == "authentication_ui") else { return false };
    let depth = springboard[at].depth;
    !springboard[at + 1..].iter().take_while(|element| element.depth > depth).any(|element| matches!(element.kind, kind::BUTTON | kind::ALERT))
}

/// Whether UIKit drops touches: from when it presents or pushes a view controller, or takes it away, until that is done. That
/// takes about half a second, and the elements are where they end up all the while. What a tab bar switches to takes touches
/// at once, though it is as long on its way.
pub fn drops_touches(elements: &[Element]) -> bool {
    let has = |class: &str| elements.iter().any(|element| element.class == class);
    elements.first().is_some_and(|app| app.in_transition) && (!has(TABS) || has(PUSHED) || presents(elements))
}

/// Tells the windows of an app, and what is presented or pushed in them, from any others. A view controller that comes or
/// goes changes it at once, and an animation of a view, of which UIKit says the same, does not.
pub fn controllers(elements: &[Element]) -> u64 {
    let mut hasher = DefaultHasher::new();
    let holds = |element: &&Element| element.kind == WINDOW || element.class == PRESENTATION || element.class == PUSHED;
    elements.iter().filter(holds).for_each(|holder| holder.address.hash(&mut hasher));
    hasher.finish()
}

/// Whether some window shows a view controller over its first one.
fn presents(elements: &[Element]) -> bool {
    let mut windows = elements.chunk_by(|_, next| next.kind != WINDOW);
    windows.any(|window| window.iter().filter(|element| element.class == PRESENTATION && element.depth == window[0].depth + 1).count() > 1)
}

/// Marks the field at this address as one that holds the text it shows, and answers whether it still shows the words of its
/// placeholder. One that shows other words, or is gone, may be empty the next time it shows them.
pub fn keep_text(elements: &mut [Element], address: &str) -> bool {
    let field = elements.iter_mut().find(|element| element.is_field() && element.address == address && element.shows_hint() && !element.value.is_empty());
    field.map(|field| field.holds_text = true).is_some()
}

/// Whether there is a text field of a web page at the point.
pub fn is_field_of_page(elements: &[Element], point: Point) -> bool {
    let ends = subtree_ends(elements);
    let mut pages = elements.iter().enumerate().filter(|(_, element)| element.kind == kind::WEB_VIEW);
    pages.any(|(page, _)| elements[page..ends[page]].iter().any(|element| element.is_field() && element.frame.contains(point)))
}

/// Where on the screen the web page at the point draws its texts and controls. What is for screen readers alone takes a point.
pub fn drawn_by_page(elements: &[Element], point: Point, screen: Rect) -> Vec<Rect> {
    let ends = subtree_ends(elements);
    let page = elements.iter().rposition(|element| element.kind == kind::WEB_VIEW && element.frame.contains(point));
    let Some(page) = page else { return Vec::new() };
    let shown = screen.clip(&elements[page].frame);
    let within = (page + 1..ends[page]).filter(|at| ends[*at] == at + 1 && !elements[*at].label.is_empty());
    within.map(|at| shown.clip(&elements[at].frame)).filter(|area| area.width > 1.0 && area.height > 1.0).collect()
}

/// How many controls outside one scroll view are probed, and how many across one snapshot.
const MAX_OVERFLOW_PROBES_PER_SCROLLER: usize = 3;
pub(super) const MAX_OVERFLOW_PROBES: usize = 8;

/// Whether a descendant's UIKit-reported visible point proves that `scroller` accepts hit tests outside its frame.
pub fn proves_overflow(scroller: Rect, element: Rect, screen: Rect, visible_point: Point) -> bool {
    visible_point.x.is_finite()
        && visible_point.y.is_finite()
        && screen.contains(visible_point)
        && element.contains(visible_point)
        && !scroller.contains(visible_point)
}

/// The scrollers with controls on the screen that are wholly outside their frame, each with the first few of those to ask
/// for `XC_kAXXCAttributeVisiblePoint`. Text and rows that a scroller cuts at its edge are what any list has, and say nothing.
pub fn overflow_candidates(elements: &[Element], screen: Rect) -> Vec<(usize, Vec<usize>)> {
    if screen.is_empty() {
        return Vec::new();
    }
    let mut scrollers: Vec<(usize, Vec<usize>)> = Vec::new();
    // Per open ancestor: its position, its place in `scrollers` if it is one, and whether what is under it is left out.
    let mut open: Vec<(usize, Option<usize>, bool)> = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        while open.pop_if(|(last, ..)| elements[*last].depth >= element.depth).is_some() {}
        let skip = open.last().is_some_and(|(.., skip)| *skip) || element.class == MORPH || element.kind == WEB_VIEW;
        let on_screen = element.frame.clip(&screen);
        if !skip && (element.takes_tap() || element.kind == SLIDER) && !on_screen.is_empty() {
            for &(ancestor, slot, _) in &open {
                let Some((_, candidates)) = slot.map(|slot| &mut scrollers[slot]) else { continue };
                if candidates.len() < MAX_OVERFLOW_PROBES_PER_SCROLLER && elements[ancestor].frame.clip(&on_screen).is_empty() {
                    candidates.push(at);
                }
            }
        }
        let scrolls = !skip && matches!(element.kind, SCROLL_VIEW | TABLE | COLLECTION_VIEW) && !on_screen.is_empty();
        let slot = scrolls.then(|| {
            scrollers.push((at, Vec::new()));
            scrollers.len() - 1
        });
        open.push((at, slot, skip));
    }
    scrollers.retain(|(_, candidates)| !candidates.is_empty());
    scrollers
}

/// Which elements the user can see some of, or hold one that they can. A list keeps rows far beyond its edges, and a
/// screen the ones behind it. One with no size says nothing itself, so it goes with what holds it.
///
/// Beside them the elements that take a tap themselves, each with the part of it that its scrollers show.
fn on_screen(elements: &[Element], screen: Rect) -> (Vec<bool>, Vec<(usize, Rect)>) {
    let (mut shown, mut controls) = (vec![false; elements.len()], Vec::new());
    let cut_off = cut_off(elements);
    // Per open ancestor: its position, and what it clips its content to.
    let mut open: Vec<(usize, Rect)> = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        while open.pop_if(|(last, _)| elements[*last].depth >= element.depth).is_some() {}
        let clip = open.last().map_or(screen, |(_, clip)| *clip);
        let part = clip.clip(&element.frame);
        let seen = if cut_off[at] { Rect::default() } else { part };
        if !seen.is_empty() {
            shown[at] = true;
            open.iter().for_each(|(ancestor, _)| shown[*ancestor] = true);
            if element.takes_tap() {
                controls.push((at, seen));
            }
        }
        open.push((at, clip_inside(element, part, clip)));
    }
    let mut parents: Vec<usize> = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        while parents.pop_if(|last| elements[*last].depth >= element.depth).is_some() {}
        if element.frame.is_empty() {
            shown[at] |= !cut_off[at] && parents.last().is_none_or(|parent| shown[*parent]);
        }
        parents.push(at);
    }
    (shown, controls)
}

/// Which elements a view cuts off whole: each that accessibility finds something else on, with what is in it. Nothing of
/// that was asked about, so it goes with the element. One in it that was asked about tells of its own place, and the middle
/// of the element around it tells nothing of that place: a badge may lie there, over a menu that shows. So one that is
/// found where it lies is not cut off, and neither is what is in it.
fn cut_off(elements: &[Element]) -> Vec<bool> {
    let mut cut_off = vec![false; elements.len()];
    let mut open: Vec<usize> = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        while open.pop_if(|last| elements[*last].depth >= element.depth).is_some() {}
        cut_off[at] = element.cut_off || (!element.in_place && open.last().is_some_and(|holder| cut_off[*holder]));
        open.push(at);
    }
    cut_off
}

/// What an element shows of what it holds, when `seen` of it shows and `clip` is what shows of what holds it.
fn clip_inside(element: &Element, seen: Rect, clip: Rect) -> Rect {
    if element.class == MORPH {
        return Rect::default();
    }
    // UIKit lists the rows of a table that it has not laid out. Such a cell says where it will be, and what it holds says
    // where the table starts.
    let clips = !element.frame.is_empty() && (element.clips_children() || (element.kind == CELL && seen.is_empty()));
    if clips { seen } else { clip }
}

/// Something in front of other elements.
struct Cover {
    kind: CoverKind,
    at: usize,
    end: usize,
    rect: Rect,
    /// What it can be in front of. For an alert or a sheet that is what comes before it, for a bar all that is presented with
    /// it as well, and for the keyboard everything.
    over: Range<usize>,
}

#[derive(PartialEq)]
enum CoverKind {
    /// Nothing beside it takes a touch either.
    Alert,
    Panel,
    /// A view controller that is presented over others.
    Presented,
    /// A navigation bar is in front of the other bars in what it stands above, which ends here.
    Bar {
        above: usize,
    },
    /// What a floating search bar takes touches on. The system still names the element behind it there.
    SearchBar,
    Keyboard,
}

pub struct Tree {
    pub nodes: Vec<RawNode>,
    /// Where a tap on each node goes: its activation point or its center, unless only another part of it is clear.
    pub taps: Vec<Point>,
    /// Which element each node was read from.
    pub sources: Vec<usize>,
    pub keyboard: KeyboardInfo,
}

impl Tree {
    /// One read of the node at `at`, which was found for `target`, with the point that a tap on it goes to.
    pub fn seen(&self, target: &NodeTarget, at: usize) -> Seen {
        Seen { at: Some(self.taps[at]), ..Seen::of(target, &self.nodes, at) }
    }
}

/// Reads the elements of one app as the nodes of a snapshot, which has those that are on the screen.
pub fn read(elements: &[Element], viewport: ViewportSize, interactive_only: bool) -> Tree {
    let ends = subtree_ends(elements);
    let screen = viewport.rect();
    let on_keyboard = keyboard_parts(elements, &ends, &screen);
    let keyboard = keyboard(elements, &on_keyboard, &screen);
    let (on_screen, controls) = on_screen(elements, screen);
    let cut_off = cut_off(elements);
    let presentation_ends = presentation_ends(elements, &ends);
    let covers = covers(elements, &ends, &presentation_ends, viewport, &keyboard);
    let front = Front { elements, ends: &ends, covers, presentation_ends: &presentation_ends, controls };

    let mut taps: Vec<Point> = Vec::with_capacity(elements.len());
    let mut sources: Vec<usize> = Vec::with_capacity(elements.len());
    let mut nodes: Vec<RawNode> = Vec::with_capacity(elements.len());
    // Per open ancestor: its position, whether it was kept, and what it clips its content to.
    let mut open: Vec<(usize, bool, Rect)> = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        while open.pop_if(|(last, ..)| elements[*last].depth >= element.depth).is_some() {}
        // The view of a view controller, whose address says which screen this is, when nothing else may.
        let is_held = || open.last().is_some_and(|(parent, ..)| elements[*parent].class == CONTROLLER_HOLDER);
        let is_controller = element.class == PRESENTATION || is_held();
        let clip = open.last().map_or(screen, |(.., clip)| *clip);
        let depth = open.iter().filter(|(_, kept, _)| *kept).count() as u32;
        let kept = on_screen[at] && element.class != SCROLL_INDICATOR && (!interactive_only || is_interactive(element));
        let clips = element.clips_children() && !element.frame.is_empty();
        let scrolls = element.is_scroller() && !element.frame.is_empty();
        let end_of = |holds: fn(&Element) -> bool| open.iter().rev().find(|(last, ..)| holds(&elements[*last])).map(|(last, ..)| ends[*last]);
        // What comes after the list an element scrolls in, and is not of its cell, stays in front while the element moves.
        let in_front = end_of(Element::is_scroller)
            .map_or(0..0, |end| end.max(end_of(|holder| holder.kind == CELL).unwrap_or(0))..end_of(|holder| holder.kind == WINDOW).unwrap_or(elements.len()));
        open.push((at, kept, if clips { clip.clip(&element.frame) } else { clip }));
        if !kept {
            continue;
        }
        let (above, below) = if scrolls { hidden(elements, at, ends[at]) } else { (false, false) };
        // One that shows only what it holds is cut off itself, and something else is found on it.
        let tap = front.tap_point(at, on_keyboard[at], &clip, &in_front).filter(|_| !cut_off[at]);
        let Spoken { role, checked } = element.spoken();
        let secure = element.is_secure();
        let text = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
        let enabled = !element.has(trait_bit::NOT_ENABLED);
        // All that is in a link or a heading of a web page has its trait too.
        let is_part_of =
            |bit: u32| open.iter().rev().skip(1).map(|(holder, ..)| &elements[*holder]).any(|holder| holder.has(bit) && holder.label.contains(&element.label));
        let is_content = [trait_bit::STATIC_TEXT, trait_bit::IMAGE, trait_bit::HEADING].into_iter().any(|bit| element.has(bit));
        let kind = if element.kind == LINK && is_content && is_part_of(trait_bit::LINK) {
            element_kind(0, element.traits & !(1 << trait_bit::LINK), &element.class)
        } else {
            element.kind
        };
        // WebKit gives the fields of a page the trait of one that takes text whether they are read-only or not.
        let in_page = open.iter().rev().skip(1).any(|(holder, ..)| elements[*holder].kind == WEB_VIEW);
        nodes.push(RawNode {
            subrole: text(&element.class),
            role_description: role.map(str::to_owned),
            label: text(&element.label),
            value: if secure { None } else { text(&element.value) },
            identifier: text(&element.identifier),
            placeholder: text(&element.placeholder),
            // UIKit makes the view that dims a screen three times as wide and as tall as the screen. All of it that is there
            // to see or to tap is on the screen.
            rect: if element.class == DIMMING { element.frame.clip(&screen) } else { element.frame },
            enabled,
            selected: element.has(trait_bit::SELECTED),
            checked: if element.toggles() { toggled(&element.value) } else { checked },
            expanded: element.expanded.filter(|_| element.kind != STATIC_TEXT),
            focused: element.is_focused(),
            secure,
            editable: element.takes_text().filter(|_| !in_page),
            hint_showing: element.shows_hint(),
            // A button that is a heading as well stays a button, as the header of a SwiftUI group that opens is: the role says
            // what a tap does.
            heading: element.has(trait_bit::HEADING) && kind != BUTTON && !is_part_of(trait_bit::HEADING),
            scrollable: element.is_scroller(),
            overflows: element.overflows,
            hidden_above: above,
            hidden_below: below,
            hittable: enabled && tap.is_some(),
            on_keyboard: on_keyboard[at],
            bundle_id: element.system.then(|| HOME_SCREEN.to_owned()),
            window_id: text(&element.address).filter(|_| is_controller),
            ..RawNode::new(nodes.len() as u32, depth, name(kind))
        });
        taps.push(tap.unwrap_or(element.frame.center()));
        sources.push(at);
    }
    let kept_ends = subtree_ends(&nodes);
    name_held_alone(&mut nodes, &kept_ends);
    Tree { nodes, taps, sources, keyboard }
}

pub fn name(kind: u16) -> &'static str {
    ElementType::from_raw(kind.into()).name()
}

/// Whether a tap at `point` goes to the element that `read` lists as its node `node`, by all that decides where a tap on
/// it goes. What `Tree::taps` says holds for the point it names, and an element that never stops is touched ahead of that.
/// So the element is read once more as one that takes its taps at `point`, which stays the answer only where a tap is
/// one on it. A slider is tapped at its center whatever it says, so it is read as one that lies around `point`.
///
/// `Tree::taps` names the center of an element that takes no tap as well, and `point` may be that center. `hittable`
/// tells the two apart, but not of an element that is disabled, so it is read as one that is enabled: the answer is of the
/// tap, and not of what the element does with it.
pub fn takes_tap_at(elements: &[Element], viewport: ViewportSize, node: usize, point: Point) -> bool {
    let Some(&at) = read(elements, viewport, false).sources.get(node) else { return true };
    let mut asked = elements.to_vec();
    let element = &mut asked[at];
    let Rect { x, y, .. } = element.frame;
    if element.kind == SLIDER {
        let center = element.frame.center();
        element.frame = Rect { x: x + point.x - center.x, y: y + point.y - center.y, ..element.frame };
    } else {
        element.activation = Some(Point { x: point.x - x, y: point.y - y });
    }
    element.traits &= !(1 << trait_bit::NOT_ENABLED);
    let tree = read(&asked, viewport, false);
    // One that is off the screen where it lies around `point` is not listed, and the node is another element then.
    if tree.sources.get(node) != Some(&at) {
        return false;
    }
    let reaches = tree.nodes.get(node).is_some_and(|node| node.hittable);
    reaches && tree.taps.get(node).is_some_and(|tap| (tap.x - point.x).abs() < 0.01 && (tap.y - point.y).abs() < 0.01)
}

/// Whether a user can act on the element, or needs it to place one that they can.
fn is_interactive(element: &Element) -> bool {
    const TEXT_AND_LAYOUT: [u16; 11] =
        [ANY, OTHER, GROUP, WINDOW, STATUS_BAR, PAGE_INDICATOR, PROGRESS_INDICATOR, ACTIVITY_INDICATOR, IMAGE, STATIC_TEXT, REMOTE];
    // An accessible view with no role is how a button looks when its app never said that it is one.
    let named = element.kind == OTHER && !(element.label.is_empty() && element.value.is_empty());
    named || element.is_focused() || !TEXT_AND_LAYOUT.contains(&element.kind)
}

/// Which elements belong to the software keyboard: all that its window holds, but for the views as large as the screen
/// that hold the keyboard in their place.
fn keyboard_parts(elements: &[Element], ends: &[usize], screen: &Rect) -> Vec<bool> {
    let mut parts = vec![false; elements.len()];
    for (at, element) in elements.iter().enumerate() {
        let window = element.kind == WINDOW && element.class == KEYBOARD_WINDOW;
        if window && elements[at..ends[at]].iter().any(|element| matches!(element.kind, KEYBOARD | KEY)) {
            let holds = |part: &Element| part.frame.width >= screen.width && part.frame.height >= screen.height;
            (at + 1..ends[at]).for_each(|at| parts[at] = !holds(&elements[at]));
        } else if element.kind == KEYBOARD {
            parts[at..ends[at]].fill(true);
        }
    }
    parts
}

/// The keyboard that is on the screen. One that was dismissed stays in the tree, below the screen. For a number an iPad
/// may show a popover with keys instead, which has no keyboard in it.
fn board<'a>(elements: &'a [Element], screen: &Rect) -> Option<&'a Element> {
    boards(elements, *screen).min_by_key(|board| board.kind != KEYBOARD)
}

fn boards(elements: &[Element], screen: Rect) -> impl Iterator<Item = &Element> {
    let mut in_keyboard_window = false;
    elements.iter().enumerate().filter_map(move |(at, element)| {
        if element.kind == WINDOW {
            in_keyboard_window = element.class == KEYBOARD_WINDOW;
        }
        let has_keys = || elements[at + 1..].iter().take_while(|part| part.depth > element.depth).any(|part| part.kind == KEY);
        let is_board = element.kind == KEYBOARD || (in_keyboard_window && element.kind == POPOVER && has_keys());
        let shown = element.frame.clip(&screen);
        (is_board && shown.width >= 1.0 && shown.height >= 1.0).then_some(element)
    })
}

pub fn shows_keyboard(elements: &[Element], viewport: ViewportSize) -> bool {
    board(elements, &viewport.rect()).is_some()
}

/// Whether the popover for numbers is there, which an iPad shows for a field that gets the focus after keys were typed.
pub fn shows_number_popover(elements: &[Element], viewport: ViewportSize) -> bool {
    boards(elements, viewport.rect()).any(|board| board.kind == POPOVER)
}

/// Where a press dismisses the keyboard of an iPad: its last key of the last row, which has no identifier and a label in the
/// language of the system. A keyboard that floats has none, and ends with Return, which does have one. Neither has the
/// popover for numbers, which ends with the key that deletes.
pub fn hides_keyboard(elements: &[Element], viewport: ViewportSize) -> Option<Point> {
    let screen = viewport.rect();
    if board(elements, &screen).is_none() || shows_number_popover(elements, viewport) {
        return None;
    }
    let keys = || elements.iter().filter(|element| element.kind == KEY && screen.contains(element.frame.center()));
    let bottom = |key: &Element| key.frame.y + key.frame.height;
    let lowest = keys().map(bottom).max_by(f64::total_cmp)?;
    // Keys of one row can differ by a fraction of a point.
    let last = keys().filter(|key| lowest - bottom(key) < 2.0).max_by(|a, b| a.frame.x.total_cmp(&b.frame.x))?;
    (last.identifier.is_empty() && last.label.chars().count() > 1).then(|| last.frame.center())
}

/// The band of the screen the keyboard takes.
fn keyboard(elements: &[Element], on_keyboard: &[bool], screen: &Rect) -> KeyboardInfo {
    let Some(board) = board(elements, screen) else { return KeyboardInfo::Absent };
    if board.kind == POPOVER {
        return KeyboardInfo::Visible { frame: board.frame.clip(screen) };
    }
    let (mut top, mut bottom) = (board.frame.y, board.frame.y + board.frame.height);
    // The suggestions above the keys and the buttons below them are elements beside the keyboard's own.
    for (element, _) in elements.iter().zip(on_keyboard).filter(|(element, on)| **on && !element.frame.is_empty()) {
        let bar = element.kind != OTHER || ASSISTANT.contains(&element.identifier.as_str());
        if bar && element.frame.height < screen.height * TALLEST_BAR {
            top = top.min(element.frame.y);
            bottom = bottom.max(element.frame.y + element.frame.height);
        }
    }
    let band = Rect { x: board.frame.x, y: top, width: board.frame.width, height: bottom - top };
    KeyboardInfo::Visible { frame: band.clip(screen) }
}

/// For each element, where the presentation it is in ends, or its window. The ones after that are in front of it.
fn presentation_ends(elements: &[Element], ends: &[usize]) -> Vec<usize> {
    let mut within = vec![elements.len(); elements.len()];
    let mut window: Option<usize> = None;
    for (at, element) in elements.iter().enumerate() {
        if element.kind == WINDOW {
            window = Some(at);
            within[at..ends[at]].fill(ends[at]);
        } else if let Some(window) = window.filter(|window| element.class == PRESENTATION && elements[*window].depth + 1 == element.depth) {
            within[window..at].iter_mut().for_each(|end| *end = (*end).min(at));
            within[at..ends[at]].fill(ends[at]);
        }
    }
    within
}

/// Each window, with the presentations right under it, the one in front last.
fn presentations<'a>(elements: &'a [Element], ends: &'a [usize]) -> impl Iterator<Item = (usize, Vec<usize>)> + 'a {
    let windows = elements.iter().enumerate().filter(|(_, element)| element.kind == WINDOW).map(|(window, _)| window);
    windows.map(|window| {
        let children = std::iter::successors(Some(window + 1), |child| ends.get(*child).copied()).take_while(|child| *child < ends[window]);
        (window, children.filter(|child| elements[*child].class == PRESENTATION).collect())
    })
}

/// Whether the user sees nothing of what a presentation holds. The rows that a list has scrolled away do not count, though
/// they can be where the screen is.
fn has_left(parts: &[Element], screen: Rect) -> bool {
    let (shown, _) = on_screen(parts, screen);
    parts.iter().zip(shown).all(|(part, shown)| part.class == DIMMING || part.frame.is_empty() || !shown)
}

/// Whether all that a modal screen shows has left the screen, and nothing else is listed. A sheet that closes is below it at
/// once and drawn on its way there, while UIKit holds on to its presentation for half a second more and lists nothing of the
/// screen that comes back.
pub fn shows_what_is_behind(elements: &[Element]) -> bool {
    let Some(screen) = elements.first().map(|app| app.frame).filter(|screen| !screen.is_empty()) else { return false };
    let ends = subtree_ends(elements);
    let leaves = |at: &usize| {
        let parts = &elements[at + 1..ends[*at]];
        parts.iter().any(|part| part.class != DIMMING) && has_left(parts, screen)
    };
    presentations(elements, &ends).any(|(_, held)| !held.is_empty() && held.iter().all(leaves))
}

/// The presentations that hide what is behind them from VoiceOver. While a sheet closes UIKit tells it of that one alone, and
/// no element says it of itself: a sheet that leaves the screen behind it usable has a dimming view as well.
///
/// By process, then by window: their addresses, the one in front last. A view that is gone can leave its address to another.
#[derive(Default)]
pub struct Modals(HashMap<i32, HashMap<String, Vec<String>>>);

impl Modals {
    /// Learns it from a read that left out what is behind a modal screen, and that was not cut: the first one listed is what
    /// the others are behind. One that it knew to be in front of that and is not listed was dismissed.
    pub fn note(&mut self, pid: i32, elements: &[Element]) {
        let mut known = self.0.remove(&pid).unwrap_or_default();
        self.0.retain(|pid, _| is_running(*pid));
        let mut windows = HashMap::new();
        for (window, held) in presentations(elements, &subtree_ends(elements)) {
            let Some(first) = held.first().filter(|at| **at == window + 1 && !elements[**at].address.is_empty()) else { continue };
            let (window, modal) = (&elements[window].address, &elements[*first].address);
            // The first presentation of a window dims nothing. A new one means that the app replaced its screens.
            let is_first = elements.get(first + 1).is_some_and(|part| part.class == PRESENTED && part.depth > elements[*first].depth);
            // An app can come up with a modal screen. What that one hides has no address yet, so its window gives it one.
            let unseen = || if is_first { Vec::new() } else { vec![window.clone()] };
            let mut modals = known.remove(window).filter(|_| !is_first).unwrap_or_else(unseen);
            modals.truncate(modals.iter().position(|address| address == modal).unwrap_or(modals.len()));
            modals.retain(|address| held.iter().all(|at| elements[*at].address != *address));
            modals.push(modal.clone());
            windows.insert(window.clone(), modals);
        }
        if !windows.is_empty() {
            self.0.insert(pid, windows);
        }
    }

    /// Lists the first presentation of a window again, with nothing in it, where a modal screen hides it. That there is one
    /// more tells a screen that is presented from the first one.
    pub fn stand_in_for_first(&self, pid: i32, elements: &mut Vec<Element>) {
        let ends = subtree_ends(elements);
        let hidden = self.hiding(pid, elements, &ends).map(|(modal, first)| (modal, Element { address: first.clone(), ..elements[modal].clone() }));
        for (at, first) in hidden.collect::<Vec<_>>().into_iter().rev() {
            elements.insert(at, first);
        }
    }

    /// Whether a modal screen hides the screens behind it from a read that leaves those out, and if so whether it leaves a
    /// part of the screen to them, where the user still sees them.
    pub fn hides(&self, pid: i32, elements: &[Element]) -> Option<bool> {
        let screen = elements.first()?.frame;
        let ends = subtree_ends(elements);
        let in_view = self.hiding(pid, elements, &ends).map(|(modal, _)| panel(&elements[modal..ends[modal]], screen) != screen);
        in_view.reduce(|any, one| any || one)
    }

    /// The modal screen of each window that hides the first presentation of that window, with the address of that one.
    fn hiding<'a>(&'a self, pid: i32, elements: &'a [Element], ends: &'a [usize]) -> impl Iterator<Item = (usize, &'a String)> + 'a {
        let windows = self.0.get(&pid);
        presentations(elements, ends).filter_map(move |(window, held)| {
            let (first, modal) = (windows?.get(&elements[window].address)?.first()?, *held.first()?);
            held.iter().all(|at| elements[*at].address != *first).then_some((modal, first))
        })
    }

    /// Takes what is behind the modal screens that stay out of a read of everything, but for the first presentation itself and
    /// for what those screens leave in view: a popover has the screen behind it all around.
    pub fn leave_out_what_is_behind(&self, pid: i32, elements: &mut Vec<Element>) {
        let (Some(windows), Some(screen)) = (self.0.get(&pid), elements.first().map(|app| app.frame)) else { return };
        let ends = subtree_ends(elements);
        let (shown, _) = on_screen(elements, screen);
        let mut behind = vec![false; elements.len()];
        let mut in_view = Vec::new();
        for (window, held) in presentations(elements, &ends) {
            let Some(modals) = windows.get(&elements[window].address) else { continue };
            let stays = |at: &&usize| modals.contains(&elements[**at].address) && !has_left(&elements[**at + 1..ends[**at]], screen);
            let Some(modal) = held.iter().rev().find(stays).copied() else { continue };
            behind[window + 1..modal].fill(true);
            behind[held[0]] = false;
            // Each screen covers what is behind its panel, whether or not a read has said that it hides it: one can open a
            // popover before it was read once.
            let in_front = held.iter().filter(|at| **at <= modal && !has_left(&elements[**at + 1..ends[**at]], screen));
            let panels: Vec<_> = in_front.map(|at| (*at, panel(&elements[*at..ends[*at]], screen))).collect();
            // The position of each open ancestor.
            let mut open: Vec<usize> = Vec::new();
            for at in window + 1..modal {
                while open.pop_if(|last| elements[*last].depth >= elements[at].depth).is_some() {}
                let seen = elements[at].frame.clip(&screen);
                let covered = panels.iter().any(|(front, panel)| *front > at && panel.overlaps(&seen));
                if shown[at] && !seen.is_empty() && !covered {
                    in_view.extend(open.iter().copied().chain([at]));
                }
                open.push(at);
            }
        }
        for at in in_view {
            behind[at] = false;
        }
        let mut behind = behind.into_iter();
        elements.retain(|_| behind.next() == Some(false));
    }
}

/// What a modal screen covers. A popover dims nothing and leaves the rest of the screen as it was, so that is the popover
/// alone, or the platter of the one that a date picker opens. Any other dims what is around it, or fills the screen.
fn panel(presentation: &[Element], screen: Rect) -> Rect {
    let is_panel = |part: &&Element| part.kind == POPOVER || part.class == DATE_PLATTER;
    // The views that hold a panel fill the screen, and are few. A popover further down is one of the screen's own.
    let near = presentation.iter().skip(1).take_while(|part| part.depth <= presentation[0].depth + PANEL_DEPTH);
    near.filter(|part| !part.frame.is_empty()).find(is_panel).map_or(screen, |panel| panel.frame)
}

/// Whether a window has more in front of its modal screen, which a read that leaves out what is behind that screen has
/// first. UIKit leaves out with it what is in front of it and not modal itself, as a sheet of half the height is.
/// `windows` is a read of everything, as far down as what the windows hold.
pub fn has_in_front_of_modal(read: &[Element], windows: &[Element]) -> bool {
    let (read_ends, ends) = (subtree_ends(read), subtree_ends(windows));
    presentations(read, &read_ends).any(|(window, held)| {
        let Some(modal) = held.first().map(|modal| &read[*modal].address) else { return false };
        let same = windows.iter().position(|other| other.kind == WINDOW && other.address == read[window].address);
        let held = same.map_or(&[][..], |same| &windows[same + 1..ends[same]]);
        held.iter().filter(|part| part.depth == read[window].depth + 1).skip_while(|part| part.address != *modal).count() > 1
    })
}

fn covers(elements: &[Element], ends: &[usize], presentation_ends: &[usize], viewport: ViewportSize, keyboard: &KeyboardInfo) -> Vec<Cover> {
    let screen = viewport.rect();
    let mut covers: Vec<Cover> = Vec::new();
    // The position of each open ancestor.
    let mut open: Vec<usize> = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        while open.pop_if(|last| elements[*last].depth >= element.depth).is_some() {}
        let (rect, end, parent) = (element.frame, ends[at], open.last().copied());
        let (kind, over) = match element.kind {
            ALERT => (Some(CoverKind::Alert), 0..at),
            SHEET | POPOVER => (Some(CoverKind::Panel), 0..at),
            // One without a title and buttons draws nothing and takes no touch. React Native keeps such a bar beside a header of its own.
            NAVIGATION_BAR if elements[at + 1..end].iter().all(|part| part.frame.is_empty()) => (None, 0..0),
            NAVIGATION_BAR | TAB_BAR | TOOLBAR if rect.height <= viewport.height * TALLEST_BAR => {
                let above = parent.filter(|_| element.kind == NAVIGATION_BAR).map_or(end, |parent| ends[parent]);
                let column = open.iter().rev().copied().find(|holder| elements[*holder].class == SPLIT_COLUMN);
                (Some(CoverKind::Bar { above }), column.unwrap_or(0)..presentation_ends[at])
            }
            _ if element.class == PRESENTED && parent.is_some_and(|parent| elements[parent].class == PRESENTATION) => {
                // A page may embed another app's screen, as a contact does its poster. That one covers nothing outside it.
                let holder = open.iter().rev().nth(1);
                (holder.map(|_| CoverKind::Presented), holder.copied().unwrap_or(at)..at)
            }
            // A tap around a popover or a menu only dismisses it.
            _ if element.identifier == AROUND_POPOVER || element.class == MENU => {
                let holder = |holds: fn(&Element) -> bool| open.iter().rev().copied().find(|holder| holds(&elements[*holder]));
                let front = if element.class == MENU { Some(at) } else { holder(|holder| holder.class == PRESENTATION) };
                let behind = holder(|holder| holder.kind == WINDOW).zip(front);
                (behind.map(|_| CoverKind::Presented), behind.map_or(0..0, |(window, front)| window..front))
            }
            // UIKit has what it presented at the end of its way out at once, and gives the screen behind no touch until this view
            // is gone as well, about half a second later. By then little moves on the screen.
            _ if element.class == PRESENTATION && has_left(&elements[at + 1..end], screen) => {
                let window = parent.filter(|parent| elements[*parent].kind == WINDOW);
                (window.map(|_| CoverKind::Presented), window.unwrap_or(at)..at)
            }
            // What the home screen draws over the app takes the touches there.
            _ if element.system && parent.is_none_or(|parent| !elements[parent].system) => (Some(CoverKind::Panel), 0..at),
            _ => (None, 0..0),
        };
        if let Some(kind) = kind.filter(|_| !rect.is_empty()) {
            covers.push(Cover { kind, at, end, rect, over });
        }
        open.push(at);
    }
    for (at, _) in elements.iter().enumerate().filter(|(_, element)| element.kind == TOOLBAR) {
        if let Some(bar) = floating_search_bar(elements, ends, at, viewport) {
            let reach = SEARCH_BAR_REACH;
            let rect = Rect { x: bar.x - reach, y: bar.y - reach, width: bar.width + 2.0 * reach, height: bar.height + reach };
            covers.push(Cover { kind: CoverKind::SearchBar, at, end: ends[at], rect, over: 0..presentation_ends[at] });
        }
    }
    if let KeyboardInfo::Visible { frame } = keyboard {
        let end = elements.len();
        covers.push(Cover { kind: CoverKind::Keyboard, at: end, end, rect: *frame, over: 0..end });
    }
    covers
}

/// The bar around the search field of a toolbar, when it floats: it stands clear of both sides of the screen.
fn floating_search_bar(elements: &[Element], ends: &[usize], toolbar: usize, viewport: ViewportSize) -> Option<Rect> {
    let field = (toolbar..ends[toolbar]).find(|at| elements[*at].kind == SEARCH_FIELD && !elements[*at].frame.is_empty())?;
    let mut holders = (toolbar..=field).filter(|at| ends[*at] > field).map(|at| elements[at].frame);
    let bar = holders.find(|frame| !frame.is_empty() && frame.height <= viewport.height * TALLEST_BAR)?;
    (bar.x > 0.0 && bar.x + bar.width < viewport.width).then_some(bar)
}

/// What decides where a tap on an element goes.
struct Front<'a> {
    elements: &'a [Element],
    ends: &'a [usize],
    covers: Vec<Cover>,
    presentation_ends: &'a [usize],
    controls: Vec<(usize, Rect)>,
}

impl Front<'_> {
    /// Where a tap reaches an element: its activation point or its center, or the middle of a part that is clear when something
    /// takes the touch there. `clip` is what its scrollers show, and `in_front` which elements stay in front of it while it scrolls.
    fn tap_point(&self, at: usize, on_keyboard: bool, clip: &Rect, in_front: &Range<usize>) -> Option<Point> {
        let frame = self.elements[at].frame;
        let center = frame.center();
        let is_clear = |point: &Point| clip.contains(*point) && !self.is_covered(at, on_keyboard, *point);
        // A slider says where its thumb is, and a tap there does not move it.
        let activation =
            self.elements[at].activation.filter(|_| self.elements[at].kind != SLIDER).map(|Point { x, y }| Point { x: frame.x + x, y: frame.y + y });
        let mut points: Vec<Point> = activation.into_iter().chain([center]).filter(is_clear).collect();
        // A row that the edge of its list or of the screen cuts off is on the screen, and takes a tap on the part that shows.
        if points.is_empty() && !clip.contains(center) {
            let shown = clip.clip(&frame);
            points.extend(Some(shown.center()).filter(|point| shown.width >= CLEAR_PART && shown.height >= CLEAR_PART && is_clear(point)));
        }
        if frame.is_empty() || points.is_empty() {
            return None;
        }
        let controls =
            self.controls.iter().filter(|(control, _)| in_front.contains(control) && !self.elements[at].is_listed_again_as(&self.elements[*control]));
        let mut taken: Vec<Rect> = controls.map(|(_, rect)| *rect).collect();
        let bars = self.covers.iter().filter(|cover| cover.kind == CoverKind::SearchBar && self.is_in_front(cover, at, on_keyboard));
        taken.extend(bars.map(|bar| bar.rect));
        if let Some(point) = points.into_iter().find(|point| !taken.iter().any(|rect| rect.contains(*point))) {
            return Some(point);
        }
        // A tap beside the center must not land on a control of the element's own either.
        let own = self.controls.iter().filter(|(control, rect)| (at + 1..self.ends[at]).contains(control) && !rect.contains(center));
        taken.extend(own.map(|(_, rect)| *rect));
        ios_tree::clear_part(clip.clip(&frame), &taken, CLEAR_PART).map(|part| part.center()).filter(|point| !self.is_covered(at, on_keyboard, *point))
    }

    fn is_covered(&self, at: usize, on_keyboard: bool, point: Point) -> bool {
        let takes = |cover: &&Cover| cover.kind == CoverKind::Alert || (cover.kind != CoverKind::SearchBar && cover.rect.contains(point));
        self.covers.iter().filter(takes).any(|cover| self.is_in_front(cover, at, on_keyboard))
    }

    fn is_floating_tab(&self, at: usize) -> bool {
        let bar = self.elements[..=at].iter().rposition(|element| element.class == FLOATING_TAB_BAR);
        bar.is_some_and(|bar| at < self.ends[bar])
    }

    fn is_in_front(&self, cover: &Cover, at: usize, on_keyboard: bool) -> bool {
        let Self { elements, ends, covers, .. } = self;
        // Nothing of the app is in front of what the home screen draws over it.
        if elements[at].system {
            return false;
        }
        let bar_of = covers.iter().find(|cover| matches!(cover.kind, CoverKind::Bar { .. }) && (cover.at..cover.end).contains(&at));
        let inside = (cover.at..cover.end).contains(&at);
        let is_ancestor = at < cover.at && ends[at] > cover.at;
        let is_behind = match (&cover.kind, bar_of.map(|bar| (bar.end, &bar.kind))) {
            (CoverKind::Keyboard, _) => on_keyboard,
            (CoverKind::Bar { .. }, Some((end, CoverKind::Bar { above }))) => (end..*above).contains(&cover.at),
            (CoverKind::Bar { .. }, None) => cover.at < self.presentation_ends[at] && self.is_floating_tab(at),
            _ => false,
        };
        if inside || is_ancestor || is_behind || !cover.over.contains(&at) {
            return false;
        }
        // The system lists some elements twice, once in the bar they are on and once beside it.
        let twin = || {
            cover.kind != CoverKind::Presented
                && elements.get(cover.at..cover.end).is_some_and(|parts| parts.iter().any(|part| elements[at].is_listed_again_as(part)))
        };
        !twin()
    }
}

/// How many elements outside a view they are in are asked about in one read. Each costs a lookup of a millisecond or
/// three in every read, so there is a limit. The rest stay as they were read, which is visible, and the order of the tree
/// decides which they are. So the limit is well above the four that the fullest screen of the benchmark has.
const MAX_OUTSIDE_PROBES: usize = 16;

/// The elements with a name that lie wholly outside a view they are in, on the screen. UIKit lists such an element the same
/// whether that view cuts it off or lets it show, and only what accessibility finds where it lies tells the two apart.
///
/// One that a scroller hides is left out, since that is known without asking: a list keeps rows mounted beyond its edges,
/// under the bar above it, and they would take every turn there is.
pub fn outside_candidates(elements: &[Element]) -> Vec<usize> {
    let screen = elements.first().map_or_else(Rect::default, |app| app.frame);
    // Per open ancestor: its position, and what it clips its content to, as in `on_screen`.
    let mut open: Vec<(usize, Rect)> = Vec::new();
    let mut candidates = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        while open.pop_if(|(last, _)| elements[*last].depth >= element.depth).is_some() {}
        let clip = open.last().map_or(screen, |(_, clip)| *clip);
        let seen = clip.clip(&element.frame);
        let named = !element.label.is_empty() || element.takes_tap();
        let is_outside = |(holder, _): &(usize, Rect)| !elements[*holder].frame.is_empty() && !elements[*holder].frame.overlaps(&element.frame);
        // It is the app that is asked, and where another process draws it finds what is behind: see `reached`.
        let in_remote = open.iter().any(|(holder, _)| elements[*holder].kind == kind::REMOTE);
        let asked = named && !in_remote && !seen.is_empty() && screen.contains(element.frame.center()) && open.iter().any(is_outside);
        if asked && candidates.len() < MAX_OUTSIDE_PROBES {
            candidates.push(at);
        }
        open.push((at, clip_inside(element, seen, clip)));
    }
    candidates
}

/// Marks the elements that a view they are in cuts off whole, and the ones that are found where they lie: see `cut_off`.
/// `found` is what accessibility finds at a point, which may be nothing, or no answer once it cannot be asked.
///
/// Nothing is marked unless each of them was answered. An element that shows in one that something else was found on is
/// told only by its own answer, so the answers for some would hide what the rest would show.
pub fn mark_cut_off(elements: &mut [Element], mut found: impl FnMut(Point) -> Option<Option<Element>>) {
    let candidates = outside_candidates(elements);
    let Some(hits) = candidates.iter().map(|at| found(elements[*at].frame.center())).collect::<Option<Vec<_>>>() else { return };
    let ends = subtree_ends(elements);
    for (at, hit) in candidates.into_iter().zip(hits) {
        let found = hit.map(|hit| self::found(elements, &ends, at, Some(&hit)));
        (elements[at].cut_off, elements[at].in_place) = (found == Some(Found::Other), found == Some(Found::Own));
    }
}

fn found(elements: &[Element], ends: &[usize], at: usize, hit: Option<&Element>) -> Found {
    // Nothing is found where a view that is no element lies over the element, as the bar that SwiftUI pins over a list.
    let Some(hit) = hit else { return Found::Other };
    if hit.address.is_empty() {
        return Found::Around;
    }
    // The system lists some elements twice.
    let places: Vec<usize> = elements.iter().enumerate().filter(|(_, element)| element.address == hit.address).map(|(place, _)| place).collect();
    if places.iter().any(|place| (at..ends[at]).contains(place)) {
        return Found::Own;
    }
    let element = &elements[at];
    // A text is found for each link in it, and is listed beside them.
    let reads_out = |holder: &Element| !element.label.is_empty() && holder.label.contains(&element.label) && holder.frame.clip(&element.frame) == element.frame;
    let holds = |place: &usize| (*place < at && ends[*place] > at) || reads_out(&elements[*place]);
    if places.is_empty() || places.iter().any(holds) { Found::Around } else { Found::Other }
}

/// Where a tap reaches an element that reads as clear, by what accessibility finds on it: see `ios_tree::reached`. `hit`
/// tells nothing of a view that is not an element, so one without a name is left as it is. Unless it was looked for in an
/// element, the one at `holder`, as the box of a checkbox is: a tap on it is for that element, and reaches it where that
/// element is found.
pub fn reached<Hit>(elements: &[Element], at: usize, holder: Option<usize>, tap: Point, screen: Rect, hit: Hit) -> Outcome<Option<Point>>
where
    Hit: FnMut(Point) -> Outcome<Option<Element>>,
{
    let element = &elements[at];
    let is_named = |at: &usize| !elements[*at].label.is_empty() || elements[*at].takes_tap();
    let Some(asked) = Some(at).filter(is_named).or(holder.filter(is_named)) else { return Ok(Some(tap)) };
    let ends = subtree_ends(elements);
    // It is the app that is asked, and where another process draws it finds what is behind: in a browser inside the app,
    // and under what the home screen draws over it, as the banner of a notification.
    if element.system || elements[..at].iter().zip(&ends).any(|(holder, end)| *end > at && holder.kind == kind::REMOTE) {
        return Ok(Some(tap));
    }
    ios_tree::reached(screen.clip(&element.frame), tap, &mut Asking { elements, ends, at: asked, hit })
}

/// Asks the simulator about the element at `at`.
struct Asking<'a, Hit> {
    elements: &'a [Element],
    ends: Vec<usize>,
    at: usize,
    hit: Hit,
}

impl<Hit: FnMut(Point) -> Outcome<Option<Element>>> Asked for Asking<'_, Hit> {
    fn find(&mut self, points: &[Point]) -> Outcome<Vec<Found>> {
        points.iter().map(|point| Ok(found(self.elements, &self.ends, self.at, (self.hit)(*point)?.as_ref()))).collect()
    }

    /// A part of the scroller that accessibility finds where the element is too says that it is the one in front.
    fn scroller_in_front(&mut self, tap: Point) -> Outcome<Option<Rect>> {
        let Self { elements, ends, at, hit } = self;
        let frame = elements[*at].frame;
        for (place, scroller) in elements.iter().enumerate() {
            let is_apart = !(place..ends[place]).contains(at) && !(*at..ends[*at]).contains(&place);
            if !(is_apart && scroller.is_scroller() && scroller.frame.contains(tap)) {
                continue;
            }
            let tells = |part: &&Element| {
                let center = part.frame.center();
                !part.frame.is_empty() && (!part.label.is_empty() || part.takes_tap()) && frame.contains(center) && scroller.frame.contains(center)
            };
            let Some(part) = elements[place + 1..ends[place]].iter().find(tells) else { continue };
            let found = hit(part.frame.center())?.filter(|found| !found.address.is_empty());
            if found.is_some_and(|found| elements[place..ends[place]].iter().any(|part| part.address == found.address)) {
                return Ok(Some(scroller.frame));
            }
        }
        Ok(None)
    }
}

/// Whether a vertical scroller has content above and below what it shows. Its indicator says how far it is scrolled and
/// over how many pages; without one, the elements outside its frame tell. They also tell of a list that is turned over, as
/// React Native turns a chat, so that it starts at its bottom: its indicator does not say so.
fn hidden(elements: &[Element], at: usize, end: usize) -> (bool, bool) {
    let frame = elements[at].frame;
    let parts = &elements[at + 1..end];
    let indicator = parts.iter().find(|part| part.class == SCROLL_INDICATOR && part.depth == elements[at].depth + 1 && part.frame.height > part.frame.width);
    let mut outside = (false, false);
    // What a scroller in this one has scrolled away says nothing against the indicator of this one.
    let mut inner: Option<u32> = None;
    let own = parts.iter().filter(|part| {
        let is_own = indicator.is_none() || inner.is_none_or(|depth| part.depth <= depth);
        if is_own {
            inner = part.is_scroller().then_some(part.depth);
        }
        is_own
    });
    for part in own.filter(|part| part.class != SCROLL_INDICATOR && !part.frame.is_empty()) {
        // One that is beside the scroller belongs to a row that scrolls sideways.
        if part.frame.x < frame.x + frame.width && part.frame.x + part.frame.width > frame.x {
            outside.0 |= part.frame.y + part.frame.height <= frame.y + 1.0;
            outside.1 |= part.frame.y >= frame.y + frame.height - 1.0;
        }
    }
    if let Some(indicator) = indicator {
        let digits =
            |text: &str| text.chars().skip_while(|char| !char.is_ascii_digit()).take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok();
        if let (Some(pages), Some(percent)) = (digits(&indicator.label), digits(&indicator.value))
            && pages > 1
        {
            let (above, below) = (percent > 0, percent < 100);
            return if outside == (below, above) { outside } else { (above, below) };
        }
    }
    outside
}

/// Where the secure fields are that a read of everything has and `shown` lacks.
pub fn secure_left_out(shown: &[Element], everything: &[Element]) -> Vec<Rect> {
    let is_shown = |field: &Element| shown.iter().any(|other| other.is_secure() && other.address == field.address && other.frame == field.frame);
    everything.iter().filter(|field| field.is_secure() && !is_shown(field)).map(|field| field.frame).collect()
}

/// Turns the frames of the home screen's process into the interface's, as an app's are.
pub fn face_user(elements: &mut [Element], orientation: Orientation, upright: ViewportSize) {
    if orientation != Orientation::Portrait {
        elements.iter_mut().for_each(|element| element.activation = None);
    }
    crate::facing::face_user(elements.iter_mut().map(|element| (element.depth, &mut element.frame)), orientation, upright);
}

/// The banner of a notification among the elements of the home screen, to be listed in the window of the app that it is
/// drawn over. The home screen lists a banner, and the platter in it, more than once.
pub fn banner(home: &[Element]) -> Option<Vec<Element>> {
    let at = home.iter().rposition(|element| element.identifier == BANNER && !element.frame.is_empty())?;
    let (end, shift) = (subtree_ends(home)[at], home[at].depth.saturating_sub(1));
    let mut banner: Vec<Element> = Vec::new();
    let mut repeated: Option<u32> = None;
    for element in &home[at..end] {
        let depth = element.depth - shift;
        if repeated.is_some_and(|holder| depth > holder) {
            continue;
        }
        let is_same = |kept: &Element| {
            (kept.depth, kept.kind, &kept.identifier, &kept.label, kept.frame) == (depth, element.kind, &element.identifier, &element.label, element.frame)
        };
        repeated = (!element.identifier.is_empty() && banner.iter().any(is_same)).then_some(depth);
        if repeated.is_none() {
            banner.push(Element { depth, system: true, in_transition: false, ..element.clone() });
        }
    }
    Some(banner)
}

/// Whether the home screen, while it is the app in front, still shows an app: under a system alert, and for a moment after
/// one went. Of that app it lists only the card that it shows the app in, and on the home screen itself it lists none.
pub fn shows_app(home: &[Element], bundle_id: &str) -> bool {
    let card = format!("{CARD}{bundle_id}:");
    home.iter().any(|element| element.identifier.starts_with(&card))
}

/// A system alert among the elements of the home screen, to be listed in the window of the app that it covers. The home
/// screen draws the alert, and lists nothing that is in the app.
pub fn system_alert(home: &[Element], bundle_id: &str) -> Option<Vec<Element>> {
    if !shows_app(home, bundle_id) {
        return None;
    }
    let at = home.iter().rposition(|element| element.kind == ALERT && !element.frame.is_empty())?;
    let (end, shift) = (subtree_ends(home)[at], home[at].depth.saturating_sub(1));
    Some(home[at..end].iter().map(|element| Element { depth: element.depth - shift, system: true, in_transition: false, ..element.clone() }).collect())
}

/// Whether a point is on the banner that the home screen draws over the app.
pub fn is_on_banner(elements: &[Element], point: Point) -> bool {
    elements.iter().find(|element| element.system).is_some_and(|banner| banner.frame.contains(point))
}

/// Whether the banner over the app says what the one of an earlier read said. Another notification takes its place in the
/// same frame.
pub fn same_banner(now: &[Element], before: &[Element]) -> bool {
    let says = |elements: &[Element]| elements.iter().filter(|element| element.system).map(|element| element.label.clone()).collect::<Vec<_>>();
    says(now) == says(before)
}

/// The button in the navigation bar that goes back, as a tap aims for it: the one of the screen in front.
pub fn back_button(nodes: &[RawNode]) -> Option<NodeTarget> {
    let button = nodes.iter().rfind(|node| node.role == name(BUTTON) && node.identifier.as_deref() == Some("BackButton") && !node.rect.is_empty())?;
    Some(NodeTarget {
        role: button.role.clone(),
        identifier: button.identifier.clone(),
        label: button.label.clone(),
        rect: button.rect,
        parent: None,
        secure: false,
        bundle_id: None,
        content: None,
        by_identifier: false,
    })
}

/// Where the alert in front starts: an alert, or the sheet of actions that UIKit and SwiftUI ask a question with.
fn alert_at(elements: &[Element]) -> Option<usize> {
    elements.iter().rposition(|element| matches!(element.kind, ALERT | SHEET))
}

/// The parts of the alert in front.
fn alert(elements: &[Element]) -> Option<&[Element]> {
    let at = alert_at(elements)?;
    Some(&elements[at..subtree_ends(elements)[at]])
}

/// Whether a point is on the alert in front.
pub fn is_on_alert(elements: &[Element], point: Point) -> bool {
    alert_at(elements).is_some_and(|at| elements[at].frame.contains(point))
}

/// What a tap answers an alert on.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Button(Box<Element>),
    /// The screen around a sheet that shows no button to cancel it. A tap there is how the user says no to all its actions.
    Around,
}

impl Answer {
    /// What a failure calls the tap.
    pub fn tap(&self) -> String {
        match self {
            Self::Button(button) => format!("a tap on \"{}\"", button.label),
            Self::Around => "a tap beside it".into(),
        }
    }
}

/// Where a tap answers the alert that an earlier read found. `None` once another alert, or none, is in front.
pub fn answer_point(elements: &[Element], before: &[Element], answer: &Answer) -> Option<Point> {
    match answer {
        Answer::Button(button) => same_button(elements, before, button).map(|now| now.frame.center()),
        Answer::Around => around_alert(elements).filter(|_| same_alert(elements, before)),
    }
}

/// A point around the popover that holds the alert in front, where a tap dismisses it. iOS 26 shows a sheet of actions that
/// way on an iPhone too, and leaves out the button that cancels it. `None` for an alert that nothing dismisses but a button.
fn around_alert(elements: &[Element]) -> Option<Point> {
    let at = alert_at(elements)?;
    let ends = subtree_ends(elements);
    let popover = (0..at).rev().find(|holder| elements[*holder].kind == POPOVER && ends[*holder] > at)?;
    let depth = elements[popover].depth;
    let siblings = elements[..popover].iter().rev().take_while(|element| element.depth >= depth);
    let around = siblings.filter(|element| element.depth == depth).find(|element| element.identifier == AROUND_POPOVER)?;
    // UIKit makes the view that dims a screen larger than the screen, and a finger has only the screen.
    let on_screen = around.frame.clip(&elements.first()?.frame);
    ios_tree::clear_part(on_screen, &[elements[popover].frame], CLEAR_PART).map(|part| part.center())
}

/// Where the button that an earlier read found is now. `None` once another alert, or none, is in front.
pub fn same_button<'a>(elements: &'a [Element], before: &[Element], button: &Element) -> Option<&'a Element> {
    if !same_alert(elements, before) {
        return None;
    }
    let from = button.frame.center();
    let distance = |part: &Element| (part.frame.center().x - from.x).hypot(part.frame.center().y - from.y);
    let same = |part: &&Element| part.kind == BUTTON && part.label == button.label && !part.frame.is_empty();
    alert(elements)?.iter().filter(same).min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

/// Whether the alert in front is the one of an earlier read. Another that asks something else may offer the same buttons.
pub fn same_alert(now: &[Element], before: &[Element]) -> bool {
    let says = |elements| alert(elements).map(|parts| parts.iter().map(|part| &part.label).collect::<Vec<_>>());
    says(now).is_some_and(|now| says(before) == Some(now))
}

/// The button that opens a link in the app that handles it, when that is what the alert in front asks. The texts are the
/// system's own, so no other question passes for it in any language.
pub fn link_button(elements: &[Element], prompts: &[LinkPrompt]) -> Option<Element> {
    let parts = alert(elements)?;
    let button = |prompt: &LinkPrompt| parts.iter().find(|part| part.kind == BUTTON && part.label == prompt.open && !part.frame.is_empty());
    let asks = |prompt: &&LinkPrompt| parts.iter().any(|part| fits(&prompt.title, &part.label) || fits(&prompt.title_with_source, &part.label));
    prompts.iter().filter(asks).find_map(button).cloned()
}

/// Whether a text is what a format gives for some names.
fn fits(format: &str, text: &str) -> bool {
    // Text that runs both ways has marks around each name.
    let plain = |text: &str| text.replace(['\u{200e}', '\u{200f}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}'], "");
    let (format, text) = (plain(format).replace("%1$@", "%@").replace("%2$@", "%@"), plain(text));
    let mut parts = format.split("%@");
    let Some(mut rest) = parts.next().and_then(|start| text.strip_prefix(start)) else { return false };
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        let name = if parts.peek().is_none() { rest.strip_suffix(part).map(str::len) } else { rest.find(part) };
        let Some(name) = name.filter(|name| *name > 0) else { return false };
        rest = &rest[name + part.len()..];
    }
    rest.is_empty()
}

/// A sheet of actions that nothing dismisses but one of its actions.
#[derive(Debug, PartialEq)]
pub struct NoWayOut;

/// What accepts or dismisses the alert in front. `None` when no alert shows.
pub fn alert_answer(elements: &[Element], action: AlertAction) -> Option<Result<Answer, NoWayOut>> {
    let at = alert_at(elements)?;
    let mut buttons: Vec<&Element> = Vec::new();
    for element in alert(elements)? {
        if element.kind == BUTTON && !element.frame.is_empty() && !buttons.iter().any(|known| known.frame == element.frame) {
            buttons.push(element);
        }
    }
    let labels: Vec<&str> = buttons.iter().map(|button| button.label.as_str()).collect();
    let button = |at: usize| Answer::Button(Box::new(buttons[at].clone()));
    // Each button of a sheet is one of its actions unless it cancels it, so neither a name that refuses nor the last place
    // is what dismisses one. A tap beside it does, where there is room for one.
    let beside = around_alert(elements).map(|_| Answer::Around);
    if action == AlertAction::Dismiss && (elements[at].kind == SHEET || beside.is_some()) {
        return Some(ios_tree::cancel_button(&labels).map(button).or(beside).ok_or(NoWayOut));
    }
    let frames: Vec<Rect> = buttons.iter().map(|button| button.frame).collect();
    ios_tree::alert_button(&labels, action).or_else(|| ios_tree::alert_button_by_place(&frames, action)).map(|at| Ok(button(at)))
}

/// Looks for what answers an alert in one read of the screen after the other.
pub struct AlertSearch {
    action: AlertAction,
    found: Option<Result<(Answer, Vec<Element>), NoWayOut>>,
    /// The first read of a sheet that showed no way out. From then on no other alert is answered.
    sheet: Option<Vec<Element>>,
}

impl AlertSearch {
    pub fn new(action: AlertAction) -> Self {
        Self { action, found: None, sheet: None }
    }

    /// Takes the next read, and says whether the search is over.
    pub fn read(&mut self, elements: Vec<Element>) -> bool {
        if self.sheet.as_ref().is_some_and(|sheet| alert(&elements).is_some() && !is_still(&elements, sheet)) {
            self.found = None;
            return true;
        }
        self.found = match alert_answer(&elements, self.action) {
            None => None,
            Some(Ok(answer)) => Some(Ok((answer, elements))),
            Some(Err(NoWayOut)) => {
                // One that is still coming up may not show its way out yet.
                self.sheet.get_or_insert(elements);
                Some(Err(NoWayOut))
            }
        };
        matches!(self.found, Some(Ok(_)))
    }

    /// What answers the alert, and the read that it was found in.
    pub fn answer(self) -> Outcome<(Answer, Vec<Element>)> {
        match self.found {
            Some(Ok(found)) => Ok(found),
            Some(Err(NoWayOut)) => Err(DriverFailure::new(DriverErrorCode::ElementNotActionable, NO_WAY_OUT).with_hint(NO_WAY_OUT_HINT)),
            // Not one to try again: that would answer what took its place.
            None if self.sheet.is_some() => Err(DriverFailure::new(DriverErrorCode::ElementNotFound, "the sheet went away before it was dismissed")),
            None => Err(DriverFailure::new(DriverErrorCode::ElementNotFound, "no alert is on the screen").retryable()),
        }
    }
}

/// Whether the alert in front is the one of an earlier read, which may have shown only a part of it. A view that is gone
/// can leave its address to another, so it has to say all that it said before too.
fn is_still(now: &[Element], before: &[Element]) -> bool {
    let (Some(now), Some(before)) = (alert(now), alert(before)) else { return false };
    let said = || before.iter().map(|part| &part.label).filter(|label| !label.is_empty());
    let known = if now[0].address.is_empty() || before[0].address.is_empty() { said().next().is_some() } else { now[0].address == before[0].address };
    let mut says = now.iter().map(|part| &part.label);
    known && now[0].kind == before[0].kind && said().all(|label| says.any(|other| other == label))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ios_tree::put_behind;

    const SCREEN: ViewportSize = ViewportSize { width: 390.0, height: 844.0 };

    fn el(depth: u32, kind: u16, label: &str, frame: [f64; 4]) -> Element {
        let [x, y, width, height] = frame;
        Element { depth, kind, label: label.into(), frame: Rect { x, y, width, height }, ..Default::default() }
    }

    fn alert_button(elements: &[Element], action: AlertAction) -> Option<Element> {
        match alert_answer(elements, action)?.ok()? {
            Answer::Button(button) => Some(*button),
            Answer::Around => None,
        }
    }

    fn node<'a>(tree: &'a Tree, label: &str) -> &'a RawNode {
        tree.nodes.iter().find(|node| node.label.as_deref() == Some(label)).unwrap_or_else(|| panic!("no {label}"))
    }

    fn app() -> Vec<Element> {
        vec![el(0, APPLICATION, "App", [0.0, 0.0, 390.0, 844.0]), el(1, WINDOW, "", [0.0, 0.0, 390.0, 844.0])]
    }

    #[test]
    fn a_field_is_one_of_a_page_only_inside_its_web_view() {
        let mut elements = app();
        elements.push(el(2, WEB_VIEW, "", [0.0, 100.0, 390.0, 300.0]));
        elements.push(el(3, OTHER, "", [0.0, 100.0, 390.0, 300.0]));
        elements.push(el(4, TEXT_FIELD, "Coupon", [20.0, 120.0, 200.0, 40.0]));
        elements.push(el(2, TEXT_FIELD, "Email", [20.0, 500.0, 200.0, 40.0]));
        assert!(is_field_of_page(&elements, Point { x: 100.0, y: 140.0 }));
        assert!(!is_field_of_page(&elements, Point { x: 100.0, y: 300.0 }), "beside the field");
        assert!(!is_field_of_page(&elements, Point { x: 100.0, y: 520.0 }), "a field of the app");
    }

    #[test]
    fn a_page_draws_its_texts_and_controls_where_it_is_not_scrolled_away() {
        let mut elements = vec![el(0, APPLICATION, "App", [0.0, 0.0, 390.0, 844.0])];
        elements.push(el(2, WEB_VIEW, "", [0.0, 100.0, 390.0, 300.0]));
        elements.push(el(3, OTHER, "Main", [0.0, 100.0, 390.0, 900.0]));
        elements.push(el(4, STATIC_TEXT, "Half", [20.0, 380.0, 200.0, 40.0]));
        elements.push(el(4, STATIC_TEXT, "Below", [20.0, 700.0, 200.0, 40.0]));
        elements.push(el(4, STATIC_TEXT, "Skip to content", [20.0, 120.0, 1.0, 1.0]));
        elements.push(el(4, OTHER, "", [20.0, 200.0, 200.0, 40.0]));
        elements.push(el(2, STATIC_TEXT, "Title", [20.0, 50.0, 200.0, 40.0]));
        let drawn = |y| drawn_by_page(&elements, Point { x: 100.0, y }, Rect { x: 0.0, y: 0.0, width: 390.0, height: 844.0 });
        assert_eq!(drawn(390.0), [Rect { x: 20.0, y: 380.0, width: 200.0, height: 20.0 }]);
        assert_eq!(drawn(60.0), [], "a text of the app");
        let short = Rect { x: 0.0, y: 0.0, width: 390.0, height: 380.0 };
        assert_eq!(drawn_by_page(&elements, Point { x: 100.0, y: 200.0 }, short), [], "the page goes on below the screen");
    }

    #[test]
    fn a_type_comes_from_uikit_or_from_the_traits() {
        assert_eq!(name(element_kind(1, 0, "")), "Application");
        assert_eq!(name(element_kind(9, 0, "")), "Button");
        assert_eq!(name(element_kind(3, 1 << 56, "")), "Alert");
        assert_eq!(name(element_kind(0, 1 << 18, "")), "TextField");
        assert_eq!(name(element_kind(0, 1 << 18 | 1 << 24, "")), "SecureTextField");
        assert_eq!(name(element_kind(0, 1 << 6, "")), "StaticText");
        assert_eq!(name(element_kind(9, 1 | 1 << 53, "NSObject")), "Switch");
        assert_eq!(name(element_kind(9, 1 | 1 << 53, "UIButton")), "Button");
        assert_eq!(name(element_kind(0, 1 << 28, "_UIFloatingTabBarItemView")), "Button");
        assert_eq!(name(element_kind(0, 0, "UISlider")), "Slider");
        assert_eq!(name(element_kind(0, 0, "")), "Other");
        assert_eq!(name(element_kind(8, 0, "")), "Other", "content of another process has no name of its own");
        // `kAXLaunchIconTrait`, for which XCTest answers Icon as well.
        assert_eq!(name(element_kind(0, 1 << 22, "")), "Icon");
        assert_eq!(name(element_kind(22, 0, "")), "TabBar");
        let group = |traits| name(element_kind(DISCLOSURE_TRIANGLE, traits, "UIResponder"));
        assert_eq!([group(1), group(1 << 6)], ["DisclosureTriangle", "StaticText"], "a group, and the title in its header");
        let text = |traits| name(element_kind(STATIC_TEXT, traits, "UIView"));
        assert_eq!([text(1 << 6), text(1 << 6 | 1 << 1)], ["StaticText", "Link"], "a text, and one that its app says is a link");
    }

    /// Traits of a React Native `Text` with `accessibilityRole="link"` on iOS 26.2, which lists its words again under it.
    #[test]
    fn a_text_that_is_a_link_is_one_and_the_words_under_it_are_not_another() {
        const SPOKEN: u64 = 1 << trait_bit::LINK | 1 << trait_bit::STATIC_TEXT | 1 << 33;
        let part = |depth, class: &str, identifier: &str| Element {
            traits: SPOKEN,
            class: class.into(),
            identifier: identifier.into(),
            ..el(depth, element_kind(STATIC_TEXT, SPOKEN, class), "Billing help", [129.0, 301.0, 75.0, 18.0])
        };
        let elements = [app(), vec![part(2, "UIView", "link-out"), part(3, "UIAccessibilityElement", "")]].concat();
        let tree = read(&elements, SCREEN, false);
        let read: Vec<_> = tree.nodes.iter().skip(2).map(|node| (node.role.as_str(), node.identifier.as_deref(), node.hittable)).collect();
        assert_eq!(read, [("Link", Some("link-out"), true), ("StaticText", None, true)]);
    }

    #[test]
    fn the_key_that_hides_the_keyboard_is_the_last_one_of_a_docked_ipad_keyboard() {
        let pad = ViewportSize { width: 1032.0, height: 1376.0 };
        let key = |identifier: &str, label: &str, frame| Element { identifier: identifier.into(), ..el(6, KEY, label, frame) };
        let keyboard = el(5, KEYBOARD, "", [0.0, 1028.0, 1032.0, 345.0]);
        let docked = [
            keyboard.clone(),
            key("Return", "zeilenschalter", [907.0, 1154.0, 126.0, 68.0]),
            key("", "Umschalt", [872.0, 1222.0, 161.0, 69.0]),
            key("", "Tastatur ausblenden", [932.0, 1290.0, 100.5, 68.0]),
            key("more", "Zahlen", [832.0, 1290.5, 100.5, 68.0]),
        ];
        assert_eq!(hides_keyboard(&docked, pad), Some(docked[3].frame.center()));
        let floating = [keyboard, key("", "p", [600.0, 900.0, 30.0, 40.0]), key("Return", "return", [560.0, 1000.0, 70.0, 40.0])];
        assert_eq!(hides_keyboard(&floating, pad), None);
        let dismissed = docked.map(|key| Element { frame: Rect { y: key.frame.y + 400.0, ..key.frame }, ..key });
        assert_eq!(hides_keyboard(&dismissed, pad), None);
    }

    #[test]
    fn the_strip_above_the_keys_of_an_ipad_covers_what_is_under_it_also_while_it_is_empty() {
        let pad = ViewportSize { width: 1032.0, height: 1376.0 };
        for name in ASSISTANT {
            let shown = [
                el(1, WINDOW, "", [0.0, 0.0, 1032.0, 1376.0]),
                el(2, BUTTON, "Send", [68.0, 974.0, 896.0, 41.0]),
                Element { class: KEYBOARD_WINDOW.into(), ..el(1, WINDOW, "", [0.0, 0.0, 1032.0, 1376.0]) },
                el(2, OTHER, "", [0.0, 973.0, 1032.0, 403.0]),
                Element { identifier: name.into(), ..el(3, OTHER, "", [0.0, 973.0, 1032.0, 55.0]) },
                el(3, KEYBOARD, "", [0.0, 1028.0, 1032.0, 345.0]),
            ];
            let tree = read(&shown, pad, false);
            assert_eq!(tree.keyboard, KeyboardInfo::Visible { frame: Rect { x: 0.0, y: 973.0, width: 1032.0, height: 400.0 } });
            assert!(!node(&tree, "Send").hittable, "{name}");
        }
    }

    #[test]
    fn the_popover_with_the_digits_of_an_ipad_is_a_keyboard() {
        let pad = ViewportSize { width: 1032.0, height: 1376.0 };
        let popover = [10.0, 217.0, 267.0, 261.0];
        let shown = [
            el(1, WINDOW, "", [0.0, 0.0, 1032.0, 1376.0]),
            el(2, BUTTON, "Continue", [24.0, 1309.0, 984.0, 44.0]),
            Element { class: KEYBOARD_WINDOW.into(), ..el(1, WINDOW, "", [0.0, 0.0, 1032.0, 1376.0]) },
            el(2, OTHER, "", [0.0, 0.0, 1032.0, 1376.0]),
            el(3, POPOVER, "", popover),
            el(4, KEY, "1", [25.0, 245.0, 81.0, 56.0]),
            el(4, KEY, "Delete", [187.0, 413.0, 81.0, 56.0]),
        ];
        let tree = read(&shown, pad, false);
        let [x, y, width, height] = popover;
        assert_eq!(tree.keyboard, KeyboardInfo::Visible { frame: Rect { x, y, width, height } });
        assert_eq!(["Continue", "1"].map(|label| (node(&tree, label).on_keyboard, node(&tree, label).hittable)), [(false, true), (true, true)]);
        assert!(shows_number_popover(&shown, pad));
        assert_eq!(hides_keyboard(&shown, pad), None, "the last key deletes");
    }

    #[test]
    fn the_home_screen_of_an_ipad_held_upside_down_is_where_the_user_sees_it() {
        let pad = ViewportSize { width: 1032.0, height: 1376.0 };
        let mut elements = [el(0, APPLICATION, "", [0.0, 0.0, 1032.0, 1376.0]), el(3, BUTTON, "Allow", [372.0, 573.0, 140.0, 48.0])];
        face_user(&mut elements, Orientation::PortraitUpsideDown, pad);
        assert_eq!(
            elements.map(|element| element.frame),
            [[0.0, 0.0, 1032.0, 1376.0], [520.0, 755.0, 140.0, 48.0]].map(|[x, y, width, height]| Rect { x, y, width, height })
        );
    }

    #[test]
    fn a_react_native_value_names_the_role_and_the_state() {
        let read = |value: &str, kind: u16| {
            let element = Element { value: value.into(), ..el(2, kind, "x", [0.0, 0.0, 10.0, 10.0]) };
            let tree = super::read(&[app(), vec![element]].concat(), SCREEN, false);
            let node = node(&tree, "x").clone();
            (node.role_description, node.checked, node.value)
        };
        assert_eq!(read("checkbox, checked", OTHER), (Some("checkbox".into()), Some(Checked::State(true)), Some("checkbox, checked".into())));
        assert_eq!(read("checkbox, mixed", OTHER).1, Some(Checked::Mixed(Mixed::Mixed)));
        assert_eq!(read("tab, expanded", OTHER), (Some("tab".into()), None, Some("tab, expanded".into())));
        // A button has its role from UIKit, and says its state alone.
        assert_eq!((read("checked", BUTTON), read("Red", BUTTON).1), ((None, Some(Checked::State(true)), Some("checked".into())), None));
        // What a user typed is no role.
        assert_eq!(read("menu, checked", TEXT_FIELD).0, None);
        // Nor is what a native control shows.
        for (value, kind) in [("Timer", PICKER_WHEEL), ("Alert", CELL), ("Checked", CELL), ("Mixed", IMAGE)] {
            assert_eq!(read(value, kind), (None, None, Some(value.into())), "{value}");
        }
        assert_eq!((read("1", SWITCH).1, read("0", SWITCH).1, read("1", SLIDER).1), (Some(Checked::State(true)), Some(Checked::State(false)), None));
    }

    #[test]
    fn a_password_is_never_in_the_tree() {
        let mut elements = app();
        elements.push(Element { value: "••••".into(), traits: 1 << 24, ..el(2, SECURE_TEXT_FIELD, "PIN", [0.0, 100.0, 200.0, 40.0]) });
        elements.push(Element { value: "Name".into(), placeholder: "Name".into(), ..el(2, TEXT_FIELD, "Name", [0.0, 200.0, 200.0, 40.0]) });
        assert!(elements[2].is_filled() && !elements[3].is_filled());
        let tree = read(&elements, SCREEN, false);
        let pin = node(&tree, "PIN");
        assert!(pin.secure && pin.value.is_none());
        assert!(node(&tree, "Name").hint_showing);
    }

    /// Traits of UIKit's fields on iOS 26.2. `UITextViewAccessibility` reads a text view that is not editable as static text.
    #[test]
    fn a_field_says_whether_it_takes_text_where_uikit_does() {
        const ENTRY: u64 = 1 << trait_bit::TEXT_ENTRY;
        const AREA: u64 = 1 << trait_bit::TEXT_AREA;
        const WORDS: u64 = 1 << trait_bit::STATIC_TEXT;
        let field = |depth, kind, traits, label: &str| Element { traits, ..el(depth, kind, label, [13.0, 405.0, 376.0, 42.0]) };
        let mut elements = app();
        elements.push(field(2, TEXT_FIELD, ENTRY, "field"));
        elements.push(field(2, TEXT_FIELD, ENTRY | 1 << trait_bit::NOT_ENABLED, "disabled"));
        elements.push(field(2, SECURE_TEXT_FIELD, ENTRY | 1 << trait_bit::SECURE, "password"));
        elements.push(field(2, TEXT_VIEW, ENTRY | AREA, "notes"));
        elements.push(field(2, TEXT_VIEW, WORDS | AREA, "terms"));
        elements.push(field(2, TEXT_VIEW, WORDS, "own traits"));
        elements.push(field(2, BUTTON, 1, "button"));
        elements.push(el(2, WEB_VIEW, "", [0.0, 300.0, 390.0, 300.0]));
        elements.push(field(3, TEXT_FIELD, ENTRY, "of a page"));
        let tree = read(&elements, SCREEN, false);
        let editable: Vec<_> = tree.nodes.iter().skip(2).map(|node| (node.label.as_deref().unwrap_or_default(), node.editable)).collect();
        let (yes, no) = (Some(true), Some(false));
        assert_eq!(
            editable,
            [
                ("field", yes),
                ("disabled", yes),
                ("password", yes),
                ("notes", yes),
                ("terms", no),
                ("own traits", None),
                ("button", None),
                ("", None),
                ("of a page", None)
            ]
        );
        assert!(!node(&tree, "disabled").enabled);
    }

    #[test]
    fn a_field_that_was_seen_to_take_the_words_of_its_placeholder_has_them_as_its_value_while_it_shows_them() {
        let field = |value: &str| Element {
            value: value.into(),
            placeholder: "Name".into(),
            address: "0x1".into(),
            ..el(2, TEXT_FIELD, "Name", [0.0, 200.0, 200.0, 40.0])
        };
        let mut elements = app();
        elements.push(field("Name"));
        assert!(keep_text(&mut elements, "0x1") && !keep_text(&mut elements, "0x2"));
        let named = read(&elements, SCREEN, false);
        let named = node(&named, "Name");
        assert_eq!((named.value.as_deref(), named.hint_showing), (Some("Name"), false));
        for other in ["Ada", ""] {
            let mut elements = app();
            elements.push(field(other));
            assert!(!keep_text(&mut elements, "0x1"), "{other}: it may be empty the next time it shows the placeholder");
        }
    }

    #[test]
    fn only_a_node_a_tap_reaches_is_hittable() {
        let mut elements = app();
        elements.push(el(2, NAVIGATION_BAR, "bar", [0.0, 47.0, 390.0, 54.0]));
        elements.push(Element { address: "0xback".into(), ..el(3, BUTTON, "back", [16.0, 47.0, 44.0, 44.0]) });
        elements.push(el(2, SCROLL_VIEW, "list", [0.0, 0.0, 390.0, 700.0]));
        elements.push(el(3, BUTTON, "under the bar", [0.0, 50.0, 390.0, 40.0]));
        elements.push(el(3, BUTTON, "shown", [0.0, 300.0, 390.0, 40.0]));
        elements.push(el(3, BUTTON, "scrolled out", [0.0, 720.0, 390.0, 40.0]));
        elements.push(Element { traits: 1 << 8, ..el(3, BUTTON, "disabled", [0.0, 400.0, 390.0, 40.0]) });
        elements.push(Element { address: "0xback".into(), ..el(2, BUTTON, "back twin", [16.0, 47.0, 44.0, 44.0]) });
        elements.push(el(2, BUTTON, "off screen", [400.0, 300.0, 44.0, 44.0]));
        elements.push(el(2, BUTTON, "no size", [10.0, 300.0, 0.0, 0.0]));
        // UIKit's floating bars sit in a container as large as the screen.
        elements.push(el(2, TOOLBAR, "container", [0.0, 0.0, 390.0, 844.0]));
        let tree = read(&elements, SCREEN, false);
        let hittable: Vec<_> = tree.nodes.iter().filter(|node| node.hittable && node.role == "Button").filter_map(|node| node.label.as_deref()).collect();
        assert_eq!(hittable, ["back", "shown", "back twin"]);
    }

    /// A read says where a tap on an element goes. One that never stops is touched ahead of that, where something else
    /// may be over it.
    #[test]
    fn a_point_of_an_element_takes_its_tap_only_where_nothing_is_over_it() {
        let glider = el(2, BUTTON, "Glide", [20.0, 185.0, 350.0, 34.0]);
        let elements = [app().as_slice(), &[glider.clone(), el(2, POPOVER, "", [300.0, 150.0, 90.0, 100.0])]].concat();
        let tree = read(&elements, SCREEN, false);
        let node = tree.nodes.iter().position(|node| node.label.as_deref() == Some("Glide")).unwrap();
        let (middle, ahead) = (Point { x: 195.0, y: 202.0 }, Point { x: 330.0, y: 202.0 });
        assert_eq!(tree.taps[node], middle);
        assert!(takes_tap_at(&elements, SCREEN, node, middle));
        assert!(!takes_tap_at(&elements, SCREEN, node, ahead), "the popover is over it there");
        assert!(takes_tap_at(&[app().as_slice(), &[glider]].concat(), SCREEN, node, ahead));
    }

    /// A slider takes its taps at its center and not where it says, so it is asked about as one that has gone on to the
    /// point. Bounds of a slider that glides under the edge of a popover.
    #[test]
    fn a_point_of_a_slider_takes_its_tap_only_where_nothing_is_over_it() {
        let slider = el(2, SLIDER, "Level", [20.0, 185.0, 350.0, 34.0]);
        let elements = [app().as_slice(), &[slider.clone(), el(2, POPOVER, "", [196.0, 150.0, 194.0, 100.0])]].concat();
        let tree = read(&elements, SCREEN, false);
        let node = tree.nodes.iter().position(|node| node.label.as_deref() == Some("Level")).unwrap();
        let (middle, ahead) = (Point { x: 195.0, y: 202.0 }, Point { x: 196.6, y: 202.0 });
        assert_eq!(tap(&tree, "Level"), Some(middle));
        assert!(takes_tap_at(&elements, SCREEN, node, middle));
        assert!(!takes_tap_at(&elements, SCREEN, node, ahead), "the popover is over it there");
        assert!(takes_tap_at(&[app().as_slice(), std::slice::from_ref(&slider)].concat(), SCREEN, node, ahead));
        // Around a point outside its list it is not listed, and the button that comes next takes its place in the tree.
        let list = el(2, SCROLL_VIEW, "", [0.0, 100.0, 390.0, 150.0]);
        let next = el(2, BUTTON, "Next", [20.0, 300.0, 350.0, 34.0]);
        let elements = [app().as_slice(), &[list, Element { depth: 3, ..slider }, next]].concat();
        let tree = read(&elements, SCREEN, false);
        let node = tree.nodes.iter().position(|node| node.label.as_deref() == Some("Level")).unwrap();
        assert_eq!(tap(&tree, "Next"), Some(Point { x: 195.0, y: 317.0 }));
        assert!(!takes_tap_at(&elements, SCREEN, node, Point { x: 195.0, y: 317.0 }), "that is where a tap on the button goes");
    }

    /// A read names the center of an element that takes no tap, and the point that is asked about may be that center.
    /// A button that says it takes its taps left of its middle, which a popover is over.
    #[test]
    fn the_center_of_an_element_takes_no_tap_where_something_is_over_it() {
        let button = Element { activation: Some(Point { x: 173.4, y: 17.0 }), ..el(2, BUTTON, "Glide", [20.0, 185.0, 350.0, 34.0]) };
        let over = el(2, POPOVER, "", [194.5, 150.0, 195.5, 100.0]);
        let (says, center) = (Point { x: 193.4, y: 202.0 }, Point { x: 195.0, y: 202.0 });
        let disabled = Element { traits: button.traits | 1 << trait_bit::NOT_ENABLED, ..button.clone() };
        // One that is disabled takes no tap for that, and not for what is over it.
        for (glider, hittable) in [(button, true), (disabled, false)] {
            let elements = [app().as_slice(), &[glider, over.clone()]].concat();
            let tree = read(&elements, SCREEN, false);
            let node = tree.nodes.iter().position(|node| node.label.as_deref() == Some("Glide")).unwrap();
            assert_eq!(tap(&tree, "Glide").is_some(), hittable);
            assert!(takes_tap_at(&elements, SCREEN, node, says));
            assert!(!takes_tap_at(&elements, SCREEN, node, center), "the popover is over its center");
        }
    }

    fn tap(tree: &Tree, label: &str) -> Option<Point> {
        let at = tree.nodes.iter().position(|node| node.label.as_deref() == Some(label)).unwrap_or_else(|| panic!("no {label}"));
        tree.nodes[at].hittable.then_some(tree.taps[at])
    }

    /// The home list of the benchmark app on an iPhone 17 Pro, whose last row shows 10 points above the bottom of the screen,
    /// and a list that shows 12 points of the next row and of the next card.
    #[test]
    fn a_row_that_an_edge_cuts_off_takes_a_tap_on_the_part_that_shows() {
        let screen = ViewportSize { width: 402.0, height: 874.0 };
        let mut elements = vec![el(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]), el(1, WINDOW, "", [0.0, 0.0, 402.0, 874.0])];
        elements.push(el(2, SCROLL_VIEW, "home", [0.0, 116.0, 402.0, 758.0]));
        elements.push(el(3, OTHER, "whole", [0.0, 820.0, 201.0, 44.0]));
        elements.push(el(3, OTHER, "cut by the screen", [0.0, 864.0, 201.0, 44.0]));
        elements.push(el(3, OTHER, "a sliver", [201.0, 868.0, 201.0, 44.0]));
        elements.push(el(3, SCROLL_VIEW, "rows", [0.0, 200.0, 402.0, 188.0]));
        elements.push(el(4, BUTTON, "cut by the list", [0.0, 376.0, 402.0, 56.0]));
        elements.push(el(3, SCROLL_VIEW, "cards", [0.0, 400.0, 402.0, 96.0]));
        elements.push(el(4, BUTTON, "cut on the right", [390.0, 408.0, 140.0, 80.0]));
        let tree = read(&elements, screen, false);
        assert_eq!(tap(&tree, "whole"), Some(Point { x: 100.5, y: 842.0 }));
        assert_eq!(tap(&tree, "cut by the screen"), Some(Point { x: 100.5, y: 869.0 }));
        assert_eq!(tap(&tree, "a sliver"), None, "6 points are too few to aim at");
        assert_eq!(tap(&tree, "cut by the list"), Some(Point { x: 201.0, y: 382.0 }));
        assert_eq!(tap(&tree, "cut on the right"), Some(Point { x: 396.0, y: 448.0 }));
    }

    /// The box of a checkbox is a plain view, which never reads as disabled. A tap on it is for the checkbox, so a read says
    /// of the box that it is disabled while the checkbox is.
    #[test]
    fn the_box_of_a_disabled_checkbox_reads_as_disabled() {
        let reach = |traits: u64| {
            let row = Element { traits, identifier: "agree".into(), ..el(2, OTHER, "Accept the terms", [12.0, 318.0, 300.0, 44.0]) };
            let tree = read(&[app().as_slice(), &[row, el(3, OTHER, "", [12.0, 328.0, 24.0, 24.0])]].concat(), SCREEN, false);
            let small = tree.nodes.iter().position(|node| node.rect.width == 24.0).unwrap();
            let RawNode { role, identifier, label, .. } = tree.nodes[small - 1].clone();
            let target = NodeTarget {
                role: tree.nodes[small].role.clone(),
                identifier: None,
                label: None,
                rect: tree.nodes[small].rect,
                parent: Some(NodeTargetParent { role, identifier, label, by_identifier: false, content: None }),
                secure: false,
                bundle_id: None,
                content: None,
                by_identifier: false,
            };
            (Seen::from(&tree.nodes[small]).reach, tree.seen(&target, small).reach)
        };
        use crate::settle::Reach;
        assert_eq!(reach(1 << trait_bit::NOT_ENABLED), (Reach::Open, Reach::Disabled));
        assert_eq!(reach(0), (Reach::Open, Reach::Open));
    }

    /// Frames of the Visibility Edges and Bottom Sheet screens of the benchmark app on iOS 26.5. A white frame cuts its boxes
    /// off at its bottom edge, where UIKit finds the pad behind it, and one box lies under another. UIKit reads a sheet out
    /// as one, and names it for every option in it, as it names a text for a link in it.
    #[test]
    fn a_tap_goes_where_accessibility_finds_the_element() {
        let screen = Rect { x: 0.0, y: 0.0, width: 402.0, height: 874.0 };
        let named = |depth, kind, label: &str, frame| Element { address: label.into(), ..el(depth, kind, label, frame) };
        let elements = [
            named(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]),
            Element { address: "frame".into(), ..el(1, OTHER, "", [0.0, 144.0, 402.0, 200.0]) },
            named(2, BUTTON, "cover", [180.0, 148.0, 88.0, 88.0]),
            named(2, BUTTON, "under", [184.0, 152.0, 80.0, 80.0]),
            named(2, BUTTON, "3/4", [8.0, 284.0, 80.0, 80.0]),
            named(2, BUTTON, "half", [96.0, 304.0, 80.0, 80.0]),
            named(2, BUTTON, "1/4", [184.0, 324.0, 80.0, 80.0]),
            named(1, OTHER, "Miss pad", [0.0, 144.0, 402.0, 320.0]),
            named(1, OTHER, "Sheet", [0.0, 600.0, 402.0, 274.0]),
            named(2, BUTTON, "Option", [12.0, 620.0, 378.0, 44.0]),
            named(1, STATIC_TEXT, "You agree to the Terms.", [12.0, 500.0, 300.0, 48.0]),
            named(1, LINK, "Terms", [129.0, 524.0, 99.0, 24.0]),
        ];
        let holds = |element: &&Element, point: Point| {
            let Rect { x, y, width, height } = element.frame;
            (x..x + width).contains(&point.x) && (y..y + height).contains(&point.y)
        };
        let finds = |point: Point| {
            // The bottom edge of the frame itself still counts as inside it, though a touch there goes to the pad.
            let boxes = elements[2..7].iter().filter(|_| point.y <= 344.0);
            boxes.chain([&elements[7], &elements[8], &elements[10]]).find(|element| holds(element, point)).cloned()
        };
        let reached = |label: &str| {
            let at = elements.iter().position(|element| element.label == label).unwrap();
            super::reached(&elements, at, None, elements[at].frame.center(), screen, |point| Ok(finds(point))).unwrap()
        };
        assert_eq!(reached("3/4"), Some(Point { x: 48.0, y: 324.0 }));
        assert_eq!(reached("half"), Some(Point { x: 136.0, y: 328.0 }), "its center is on the edge of the frame");
        assert_eq!(reached("1/4"), Some(Point { x: 224.0, y: 332.0 }));
        assert_eq!(reached("under"), None);
        assert_eq!(reached("Option"), Some(Point { x: 201.0, y: 642.0 }));
        assert_eq!(reached("Terms"), Some(Point { x: 178.5, y: 536.0 }), "a link in a text, for which the text is found");
        let under_bar = super::reached(&elements, 2, None, Point { x: 224.0, y: 192.0 }, screen, |_| Ok(None));
        assert_eq!(under_bar.unwrap(), None, "a view that is no element lies over it, and nothing is found there");
        let browser = [
            el(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]),
            el(1, kind::REMOTE, "", [0.0, 0.0, 402.0, 874.0]),
            el(2, BUTTON, "Done", [16.0, 60.0, 60.0, 44.0]),
        ];
        let in_browser =
            super::reached(&browser, 2, None, Point { x: 46.0, y: 82.0 }, screen, |_| unreachable!("what another process draws is not asked about"));
        assert_eq!(in_browser.unwrap(), Some(Point { x: 46.0, y: 82.0 }));
        let under_banner =
            [el(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]), Element { system: true, ..el(1, BUTTON, "Messages", [8.0, 60.0, 386.0, 76.0]) }];
        let on_banner = super::reached(&under_banner, 1, None, Point { x: 201.0, y: 98.0 }, screen, |_| unreachable!("the app is not asked about a banner"));
        assert_eq!(on_banner.unwrap(), Some(Point { x: 201.0, y: 98.0 }));
        let unnamed =
            super::reached(&elements, 1, None, Point { x: 201.0, y: 244.0 }, screen, |_| unreachable!("a view that is no element is not asked about"));
        assert_eq!(unnamed.unwrap(), Some(Point { x: 201.0, y: 244.0 }));
        // The box of a checkbox, which is a view without a name: the checkbox is what is found on it.
        let checkbox = [
            named(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]),
            named(1, OTHER, "Accept the terms", [12.0, 318.0, 300.0, 44.0]),
            Element { address: "box".into(), ..el(2, OTHER, "", [12.0, 328.0, 24.0, 24.0]) },
        ];
        let on_box = |finds: Option<&Element>| super::reached(&checkbox, 2, Some(1), Point { x: 24.0, y: 340.0 }, screen, |_| Ok(finds.cloned())).unwrap();
        assert_eq!(on_box(Some(&checkbox[1])), Some(Point { x: 24.0, y: 340.0 }));
        assert_eq!(on_box(None), None, "a view that is no element lies over the box");
        // The dimmed area beside an open drawer, whose panel scrolls and is listed after it.
        let drawer = [
            named(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]),
            named(1, BUTTON, "Close drawer", [0.0, 0.0, 402.0, 874.0]),
            Element { address: "panel".into(), ..el(1, SCROLL_VIEW, "", [0.0, 0.0, 346.0, 874.0]) },
            named(2, BUTTON, "Inbox", [12.0, 137.0, 322.0, 54.0]),
        ];
        let behind_panel = |point: Point| Ok([&drawer[3], &drawer[1]].into_iter().find(|element| holds(element, point)).cloned());
        assert_eq!(super::reached(&drawer, 1, None, Point { x: 201.0, y: 437.0 }, screen, behind_panel).unwrap(), Some(Point { x: 374.0, y: 437.0 }));
    }

    /// A panel that scrolls lies over the left of a button, and another button over a part of the rest. A scroller takes a
    /// touch in all of its frame, also where it shows nothing, and there accessibility names the button behind it. So most
    /// of the points where the button is found are under the panel, and a tap on one of them would go to the panel.
    #[test]
    fn a_tap_goes_to_no_point_of_an_element_that_a_scroller_in_front_takes() {
        let screen = Rect { x: 0.0, y: 0.0, width: 402.0, height: 874.0 };
        let named = |depth, kind, label: &str, frame| Element { address: label.into(), ..el(depth, kind, label, frame) };
        // Where a tap on the button goes when the panel is so many points wide. The tree has it one point left of the other
        // button, which accessibility finds right beside it, so points all over the button are asked about.
        let reached = |width: f64| {
            let elements = [
                named(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]),
                Element { address: "list".into(), ..el(1, SCROLL_VIEW, "", [0.0, 0.0, 402.0, 874.0]) },
                named(2, BUTTON, "Behind", [20.0, 185.0, 350.0, 34.0]),
                named(2, BUTTON, "Beside", [331.0, 185.0, 20.0, 34.0]),
                Element { address: "panel".into(), ..el(1, SCROLL_VIEW, "", [0.0, 144.0, width, 200.0]) },
                named(2, BUTTON, "Row", [30.0, 190.0, 60.0, 24.0]),
            ];
            let holds = |element: &&Element, point: Point| {
                let Rect { x, y, width, height } = element.frame;
                (x..x + width).contains(&point.x) && (y..y + height).contains(&point.y)
            };
            let finds = |point: Point| Ok([&elements[5], &elements[3], &elements[2]].into_iter().find(|element| holds(element, point)).cloned());
            super::reached(&elements, 2, None, Point { x: 330.0, y: 202.0 }, screen, finds).unwrap()
        };
        assert_eq!(reached(230.0), Some(Point { x: 265.0, y: 202.0 }), "the middle of what is found beside the panel");
        assert_eq!(reached(300.0), Some(Point { x: 330.0, y: 202.0 }), "nothing else is found beside the panel, and the tree's point is");
        assert_eq!(reached(331.0), None, "all that is found of the button is under the panel");
    }

    /// Frames of the Visibility Edges screen of the benchmark app: a box below the white frame that cuts its boxes off, where
    /// UIKit finds the pad behind the frame, and a box that hangs out of a view that lets it show. The list of the screen
    /// behind keeps rows above its top edge, where the navigation bar is.
    #[test]
    fn an_element_that_a_view_cuts_off_whole_is_not_on_the_screen() {
        let named = |depth, kind, label: &str, frame| Element { address: label.into(), ..el(depth, kind, label, frame) };
        let mut elements = vec![
            named(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]),
            Element { address: "list".into(), ..el(1, SCROLL_VIEW, "", [-121.0, 116.0, 402.0, 758.0]) },
            named(2, OTHER, "Photo Picker", [80.0, 18.0, 201.0, 44.0]),
            named(2, OTHER, "Error Recovery", [80.0, 62.0, 201.0, 44.0]),
            Element { address: "frame".into(), ..el(1, OTHER, "", [0.0, 144.0, 402.0, 200.0]) },
            named(2, BUTTON, "inside", [8.0, 152.0, 80.0, 80.0]),
            named(2, BUTTON, "outside", [272.0, 364.0, 80.0, 80.0]),
            named(2, BUTTON, "hangs out", [100.0, 364.0, 80.0, 80.0]),
            named(1, OTHER, "Miss pad", [0.0, 144.0, 402.0, 320.0]),
            Element { address: "browser".into(), ..el(1, kind::REMOTE, "", [0.0, 500.0, 402.0, 100.0]) },
            named(2, BUTTON, "Done", [16.0, 620.0, 60.0, 44.0]),
        ];
        assert_eq!(outside_candidates(&elements), [6, 7], "neither a row that its list hides nor what another process draws is asked about");
        let (pad, hangs_out) = (elements[8].clone(), elements[7].clone());
        mark_cut_off(&mut elements, |point| Some(Some(if point.x > 272.0 { pad.clone() } else { hangs_out.clone() })));
        let cut_off: Vec<bool> = elements.iter().map(|element| element.cut_off).collect();
        assert_eq!(cut_off[6..8], [true, false], "the pad is found where the box would be, and the other box where it lies");
        let tree = read(&elements, ViewportSize { width: 402.0, height: 874.0 }, false);
        let labels: Vec<_> = tree.nodes.iter().filter_map(|node| node.label.as_deref()).collect();
        assert_eq!(labels, ["App", "inside", "hangs out", "Miss pad", "Done"]);
        elements[1].overflows = true;
        assert_eq!(outside_candidates(&elements), [2, 3, 6, 7], "a list that lets its rows show past its edges");
        // A closed section keeps its rows, and each of them is asked about, not the first few in the tree.
        let mut section = vec![named(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]), el(1, OTHER, "", [0.0, 100.0, 402.0, 1.0])];
        section.extend((0..6).map(|row| named(2, BUTTON, &format!("row {row}"), [0.0, 110.0 + 50.0 * f64::from(row), 402.0, 44.0])));
        assert_eq!(outside_candidates(&section), [2, 3, 4, 5, 6, 7]);
    }

    /// A menu that scrolls opens below the view that holds it, which does not clip, and a badge lies over the middle of the
    /// menu. The badge is all that the middle tells of, so each row that accessibility finds where it lies shows. One that
    /// the badge is found on does not, and neither does one where the app behind the menu is found. A panel that a view
    /// does cut off holds nothing with a name, and stays hidden whole.
    #[test]
    fn an_element_that_is_found_where_it_lies_shows_in_a_view_that_something_is_found_on() {
        let named = |depth, kind, label: &str, frame| Element { address: label.into(), ..el(depth, kind, label, frame) };
        let mut elements = vec![
            named(0, APPLICATION, "App", [0.0, 0.0, 402.0, 874.0]),
            el(1, OTHER, "", [20.0, 100.0, 200.0, 44.0]),
            named(2, SCROLL_VIEW, "Menu", [20.0, 150.0, 200.0, 220.0]),
            el(3, OTHER, "", [20.0, 150.0, 200.0, 220.0]),
            el(3, OTHER, "", [0.0, 0.0, 0.0, 0.0]),
            named(3, BUTTON, "Alpha", [20.0, 150.0, 200.0, 44.0]),
            named(4, IMAGE, "", [30.0, 160.0, 24.0, 24.0]),
            named(3, BUTTON, "Beta", [20.0, 238.0, 200.0, 44.0]),
            named(3, BUTTON, "Gamma", [20.0, 282.0, 200.0, 44.0]),
            named(3, BUTTON, "Delta", [20.0, 326.0, 200.0, 44.0]),
            el(1, OTHER, "", [20.0, 510.0, 200.0, 44.0]),
            named(2, OTHER, "Closed", [20.0, 570.0, 200.0, 88.0]),
            el(3, IMAGE, "", [20.0, 570.0, 200.0, 44.0]),
            named(1, OTHER, "Pad", [0.0, 560.0, 402.0, 240.0]),
            named(1, OTHER, "Badge", [100.0, 250.0, 40.0, 20.0]),
        ];
        assert_eq!(outside_candidates(&elements), [2, 5, 7, 8, 9, 11]);
        let read_as = elements.clone();
        // The badge over the middle of the menu and of one row, the rows themselves, the app, and the pad.
        let finds = |point: Point| match point.y as u32 {
            150..194 => 5,
            250..270 => 14,
            282..326 => 8,
            326..370 => 0,
            _ => 13,
        };
        let mut left = 1;
        mark_cut_off(&mut elements, |point| {
            left -= 1;
            (left >= 0).then(|| Some(read_as[finds(point)].clone()))
        });
        let marked = elements.iter().filter(|element| element.cut_off || element.in_place).count();
        assert_eq!(marked, 0, "an answer for the menu alone hides nothing: its rows were not asked about yet");
        mark_cut_off(&mut elements, |point| Some(Some(read_as[finds(point)].clone())));
        let tree = read(&elements, ViewportSize { width: 402.0, height: 874.0 }, false);
        let shown: Vec<_> = tree.sources.iter().zip(&tree.nodes).map(|(at, node)| (*at, node.hittable)).collect();
        assert_eq!(shown[2..5], [(2, false), (5, true), (6, true)], "the menu shows and takes no tap, and the row that is found shows with what it holds");
        assert_eq!(shown[5..], [(8, true), (10, true), (13, true), (14, true)], "of the other rows the one that is found, and nothing of the panel");
    }

    /// Frames of a menu picker in a SwiftUI form on iOS 26.5, which opens only by its value on the right.
    #[test]
    fn a_tap_goes_where_the_app_says_the_element_takes_it_unless_that_is_covered() {
        let picker = |kind| Element { activation: Some(Point { x: 310.0, y: 17.0 }), ..el(2, kind, "Fruit", [20.0, 185.0, 350.0, 34.0]) };
        let at = |over: &[Element], kind| tap(&read(&[app().as_slice(), &[picker(kind)], over].concat(), SCREEN, false), "Fruit");
        let (value, center) = (Some(Point { x: 330.0, y: 202.0 }), Some(Point { x: 195.0, y: 202.0 }));
        assert_eq!(at(&[], BUTTON), value);
        assert_eq!(at(&[el(2, POPOVER, "", [300.0, 150.0, 90.0, 100.0])], BUTTON), center);
        assert_eq!(at(&[], SLIDER), center, "the thumb of a slider");
    }

    #[test]
    fn the_content_of_a_link_or_a_heading_of_a_page_is_not_another_one() {
        const TITLE: u64 = 1 << trait_bit::HEADING;
        const WORDS: u64 = 1 << trait_bit::STATIC_TEXT;
        const ANCHOR: u64 = 1 << trait_bit::LINK;
        const PICTURE: u64 = 1 << trait_bit::IMAGE;
        let mut elements = app();
        elements.push(el(2, WEB_VIEW, "", [0.0, 100.0, 390.0, 600.0]));
        for (depth, traits, label, y) in [
            (3, TITLE, "Title", 120.0),
            (4, TITLE | WORDS, "Title", 120.0),
            (3, ANCHOR, "Read more", 200.0),
            (4, ANCHOR | WORDS, "Read", 200.0),
            (3, TITLE, "News", 300.0),
            (4, TITLE | ANCHOR, "News", 300.0),
            (5, TITLE | ANCHOR | WORDS, "News", 300.0),
            (3, ANCHOR, "Logo Terms", 400.0),
            (4, ANCHOR | PICTURE, "Logo", 400.0),
            (4, ANCHOR | TITLE, "Terms", 400.0),
            (5, ANCHOR | TITLE | WORDS, "Terms", 400.0),
        ] {
            elements.push(Element { traits, ..el(depth, element_kind(0, traits, "NSObject"), label, [20.0, y, 200.0, 30.0]) });
        }
        let tree = read(&elements, SCREEN, false);
        let page: Vec<_> = tree.nodes.iter().skip_while(|node| node.role != "WebView").skip(1).map(|node| (node.role.as_str(), node.heading)).collect();
        const TEXT: (&str, bool) = ("StaticText", false);
        const LINK: (&str, bool) = ("Link", false);
        const HEADING: (&str, bool) = ("Other", true);
        assert_eq!(page, [HEADING, TEXT, LINK, TEXT, HEADING, LINK, TEXT, LINK, ("Image", false), HEADING, TEXT]);
    }

    /// Traits of the header of a SwiftUI `DisclosureGroup` on iOS 26.2, and of the title of a navigation bar.
    #[test]
    fn a_button_that_is_a_heading_too_is_read_as_a_button() {
        let traits = |bits: &[u32]| bits.iter().fold(0, |traits, bit| traits | 1 << bit);
        let mut elements = app();
        elements.push(Element { traits: traits(&[trait_bit::HEADING]), ..el(2, STATIC_TEXT, "Settings", [155.0, 74.0, 92.0, 21.0]) });
        elements.push(Element { traits: traits(&[trait_bit::BUTTON, trait_bit::HEADING]), ..el(2, BUTTON, "Advanced", [16.0, 727.0, 358.0, 52.0]) });
        let tree = read(&elements, SCREEN, false);
        assert!(node(&tree, "Settings").heading);
        assert!(!node(&tree, "Advanced").heading);
    }

    /// What iOS 26.2 lists for the Done button of a SwiftUI toolbar, and for a React Native view around a button of its own.
    #[test]
    fn a_view_named_after_the_button_it_holds_gives_its_name_to_the_button_alone() {
        let named =
            |depth: u32, kind: u16, identifier: &str, label: &str, frame: [f64; 4]| Element { identifier: identifier.into(), ..el(depth, kind, label, frame) };
        let bar = [316.0, 66.0, 66.0, 36.0];
        let mut elements = app();
        elements.extend([
            named(2, OTHER, "native-done", "Done", bar),
            el(3, OTHER, "", bar),
            named(4, BUTTON, "native-done", "Done", bar),
            named(2, OTHER, "row", "Row", [0.0, 200.0, 390.0, 60.0]),
            named(3, BUTTON, "row", "Open", [300.0, 210.0, 80.0, 40.0]),
        ]);
        let tree = read(&elements, SCREEN, false);
        let found: Vec<_> = tree.nodes.iter().skip(2).map(|node| (node.role.as_str(), node.identifier.as_deref(), node.label.as_deref())).collect();
        let done = (Some("native-done"), Some("Done"));
        assert_eq!(
            found,
            [
                ("Other", None, None),
                ("Other", None, None),
                ("Button", done.0, done.1),
                ("Other", Some("row"), Some("Row")),
                ("Button", Some("row"), Some("Open"))
            ]
        );
    }

    #[test]
    fn a_row_that_is_not_laid_out_yet_is_not_where_its_table_starts() {
        let mut elements = app();
        elements.push(el(2, TABLE, "table", [0.0, 150.0, 390.0, 694.0]));
        for (cell, label, text) in
            [([20.0, 200.0, 350.0, 70.0], "shown", [36.0, 216.0, 58.0, 20.0]), ([20.0, 1012.0, 350.0, 70.0], "below", [0.0, 150.0, 65.0, 20.0])]
        {
            elements.push(el(3, CELL, "", cell));
            elements.push(el(4, STATIC_TEXT, label, text));
            elements.push(el(4, BUTTON, &format!("{label} button"), text));
        }
        let labels: Vec<_> = read(&elements, SCREEN, false).nodes.into_iter().filter_map(|node| node.label).collect();
        assert_eq!(labels, ["App", "table", "shown", "shown button"]);
    }

    #[test]
    fn a_control_in_front_of_a_list_takes_the_tap_of_the_row_behind_it() {
        let list = el(2, SCROLL_VIEW, "list", [0.0, 0.0, 390.0, 761.0]);
        let row = |frame| el(3, BUTTON, "row", frame);
        let footer = |kind| [el(2, OTHER, "", [0.0, 677.0, 390.0, 84.0]), el(3, kind, "Checkout", [0.0, 685.0, 390.0, 76.0])];
        let seen = |parts: &[&[Element]]| tap(&read(&[&app(), parts.concat().as_slice()].concat(), SCREEN, false), "row");
        let half_covered = [list.clone(), row([0.0, 672.0, 390.0, 36.0])];
        assert_eq!(seen(&[&half_covered, &footer(BUTTON)]), Some(Point { x: 195.0, y: 678.5 }), "the part above the footer");
        assert_eq!(seen(&[&[list.clone(), row([0.0, 690.0, 390.0, 36.0])], &footer(BUTTON)]), None, "all of it is behind the footer");
        let same_frame = |label| [list.clone(), row([0.0, 685.0, 390.0, 76.0]), el(2, BUTTON, label, [0.0, 685.0, 390.0, 76.0])];
        assert_eq!(seen(&[&same_frame("Checkout")]), None, "another control that fills the same frame");
        assert_eq!(seen(&[&same_frame("row")]), Some(Point { x: 195.0, y: 723.0 }), "the same control, listed twice");
        let holder = el(3, OTHER, "row", [0.0, 672.0, 390.0, 36.0]);
        let with_own = [list.clone(), holder, el(4, BUTTON, "More", [150.0, 672.0, 90.0, 13.0])];
        assert_eq!(seen(&[&with_own, &footer(BUTTON)]), Some(Point { x: 315.0, y: 678.5 }), "beside its own button");

        let center = Some(Point { x: 195.0, y: 690.0 });
        assert_eq!(seen(&[&half_covered, &footer(OTHER)]), center, "a view that only holds others");
        let cell = [
            list.clone(),
            el(3, CELL, "", [0.0, 672.0, 390.0, 36.0]),
            el(4, SCROLL_VIEW, "", [0.0, 672.0, 390.0, 36.0]),
            el(5, STATIC_TEXT, "row", [0.0, 672.0, 390.0, 36.0]),
            el(4, SWITCH, "Notify", [150.0, 675.0, 90.0, 30.0]),
        ];
        assert_eq!(seen(&[&cell]), center, "a control of the same cell");
        let inside = [list.clone(), row([0.0, 672.0, 390.0, 36.0]), el(4, BUTTON, "Edit", [150.0, 675.0, 90.0, 30.0])];
        assert_eq!(seen(&[&inside]), center, "a control inside it");
        let around = Element { identifier: "PopoverDismissRegion".into(), ..el(2, BUTTON, "dismiss popup", [0.0, 0.0, 390.0, 844.0]) };
        assert_eq!(seen(&[&half_covered, &[around]]), center, "what dismisses the popover that the list is in");
        let above = el(2, SCROLL_VIEW, "", [0.0, 0.0, 390.0, 600.0]);
        assert_eq!(seen(&[&half_covered, &[above, el(3, BUTTON, "scrolled out", [0.0, 680.0, 390.0, 40.0])]]), center, "a row that another list hides");
    }

    /// Frames of the first screen of Settings on an iPhone 17 Pro with iOS 27.
    #[test]
    fn a_tap_stays_clear_of_what_a_floating_search_bar_takes_beyond_its_frame() {
        let phone = ViewportSize { width: 402.0, height: 874.0 };
        let full = [0.0, 0.0, 402.0, 874.0];
        let seen = |y: f64, bar: [f64; 4], kind| {
            let elements = [
                el(0, APPLICATION, "Settings", full),
                el(1, WINDOW, "", full),
                el(2, COLLECTION_VIEW, "", full),
                el(3, CELL, "General", [16.0, y, 370.0, 52.0]),
                el(2, TOOLBAR, "", full),
                el(3, OTHER, "", [0.0, 62.0, 0.0, 0.0]),
                el(4, OTHER, "", bar),
                el(5, kind, "Search", [bar[0], bar[1] + 10.0, bar[2], 28.0]),
            ];
            tap(&read(&elements, phone, false), "General")
        };
        let floating = [28.0, 798.0, 346.0, 48.0];
        assert_eq!(seen(755.0, floating, SEARCH_FIELD), Some(Point { x: 201.0, y: 761.5 }));
        assert_eq!(seen(700.0, floating, SEARCH_FIELD), Some(Point { x: 201.0, y: 726.0 }), "clear of the bar");
        assert_eq!(seen(766.0, floating, SEARCH_FIELD), None, "no part of it is clear");
        assert_eq!(seen(755.0, floating, BUTTON), Some(Point { x: 201.0, y: 781.0 }), "a toolbar without a search field");
        assert_eq!(seen(755.0, [0.0, 798.0, 402.0, 76.0], SEARCH_FIELD), Some(Point { x: 201.0, y: 781.0 }), "a bar that does not float");
    }

    /// Frames and classes of New Contact in Contacts on iOS 27: a sheet over a list, whose own bar is where the sheet's is.
    #[test]
    fn a_sheet_is_in_front_of_the_bars_of_the_screen_behind_it() {
        let full = [0.0, 0.0, 390.0, 844.0];
        let sheet = [0.0, 47.0, 390.0, 797.0];
        let of = |class: &str, element: Element| Element { class: class.into(), ..element };
        let mut elements = app();
        elements.extend([
            of(PRESENTATION, el(2, OTHER, "", full)),
            of(PRESENTED, el(3, OTHER, "", full)),
            el(4, NAVIGATION_BAR, "Contacts", [0.0, 47.0, 390.0, 54.0]),
            el(5, BUTTON, "Back", [16.0, 47.0, 44.0, 44.0]),
            el(4, COLLECTION_VIEW, "", full),
            el(5, BUTTON, "Kate Bell", [2.0, 242.0, 372.0, 65.0]),
            of(PRESENTATION, el(2, OTHER, "", full)),
            el(3, OTHER, "dimming", [-390.0, -844.0, 1170.0, 2532.0]),
            of(PRESENTED, el(3, OTHER, "", sheet)),
            el(4, BUTTON, "Sheet Grabber", [145.0, 43.0, 100.0, 24.0]),
            el(4, OTHER, "", sheet),
            el(5, NAVIGATION_BAR, "New Contact", [0.0, 63.0, 390.0, 54.0]),
            el(6, BUTTON, "close", [20.0, 67.0, 36.0, 36.0]),
            el(6, BUTTON, "Done", [334.0, 67.0, 36.0, 36.0]),
            el(5, OTHER, "", sheet),
            el(6, TABLE, "", sheet),
            el(7, BUTTON, "add address", [16.0, 63.0, 358.0, 51.0]),
            el(7, BUTTON, "add date", [2.0, 242.0, 372.0, 65.0]),
            // Empty, and behind the navigation bar.
            el(6, TOOLBAR, "Toolbar", [0.0, 68.0, 390.0, 48.0]),
        ]);
        let hittable = |elements: &[Element]| -> Vec<String> {
            let tree = read(elements, SCREEN, false);
            tree.nodes.into_iter().filter(|node| node.hittable && node.role == "Button").filter_map(|node| node.label).collect()
        };
        assert_eq!(hittable(&elements), ["Sheet Grabber", "close", "Done", "add date"]);
        // Without the sheet the list is in front again.
        assert_eq!(hittable(&elements[..8]), ["Back", "Kate Bell"]);
        // A window over the app may let touches through, so its views hide nothing in the window before.
        let overlay = [el(1, WINDOW, "", full), of(PRESENTATION, el(2, OTHER, "", full)), of(PRESENTED, el(3, OTHER, "", full))];
        assert_eq!(hittable(&[&elements[..8], &overlay].concat()), ["Back", "Kate Bell"]);
        // The poster on a contact's card is a scene of its own, with the same views as a sheet.
        let poster = [of("_UIScenePresentationView", el(5, OTHER, "", full)), of(PRESENTATION, el(6, OTHER, "", full)), of(PRESENTED, el(7, OTHER, "", full))];
        assert_eq!(hittable(&[&elements[..8], &poster].concat()), ["Back", "Kate Bell"]);
        // A sheet of half the height leaves what it does not reach, and has its content further down.
        elements[10..].iter_mut().for_each(|element| element.frame.y += 375.0);
        assert!(hittable(&elements).contains(&"Kate Bell".to_owned()));
    }

    /// Frames and classes of Bluesky on iOS 26.2, whose composer is a sheet that was just closed.
    #[test]
    fn a_sheet_that_goes_away_keeps_the_touches_until_its_presentation_is_gone() {
        let full = [0.0, 0.0, 402.0, 874.0];
        let of = |class: &str, element: Element| Element { class: class.into(), ..element };
        let mut elements = app();
        elements.extend([
            of(PRESENTATION, el(2, OTHER, "", full)),
            of(PRESENTED, el(3, OTHER, "", full)),
            el(4, BUTTON, "Sign out", [380.0, 120.0, 6.0, 6.0]),
            of(PRESENTATION, el(2, OTHER, "", full)),
            of(DIMMING, el(3, OTHER, "", [-402.0, -874.0, 1206.0, 2622.0])),
            of(PRESENTED, el(3, OTHER, "", [0.0, 874.0, 402.0, 812.0])),
            el(4, BUTTON, "Publish", [310.0, 882.0, 76.0, 34.0]),
        ]);
        let hittable = |elements: &[Element]| node(&read(elements, SCREEN, false), "Sign out").hittable;
        assert!(!hittable(&elements), "the sheet left, and what held it did not");
        assert!(!hittable(&elements[..6]), "a full screen that dims nothing");
        assert!(hittable(&elements[..5]));
        // A tab bar controller holds the screen of its tab in a view of the same class, after the bar.
        let tabs = [el(2, OTHER, "", full), el(3, BUTTON, "Sign out", [0.0, 791.0, 402.0, 83.0]), of(PRESENTATION, el(3, OTHER, "", full))];
        assert!(hittable(&[app().as_slice(), &tabs].concat()));
    }

    /// Frames and classes of a UIKit page sheet on iOS 26.2. A tap at an offset from the dimmed part starts at its corner.
    #[test]
    fn the_view_that_dims_what_is_behind_a_sheet_reaches_no_further_than_the_screen() {
        let of = |class: &str, element: Element| Element { class: class.into(), ..element };
        let mut elements = app();
        elements.extend([
            of(PRESENTATION, el(2, OTHER, "", [0.0, 0.0, 390.0, 844.0])),
            of(DIMMING, Element { identifier: AROUND_POPOVER.into(), ..el(3, OTHER, "", [-390.0, -844.0, 1170.0, 2532.0]) }),
            of(PRESENTED, el(3, OTHER, "", [0.0, 422.0, 390.0, 422.0])),
            el(4, BUTTON, "Close", [20.0, 500.0, 300.0, 40.0]),
        ]);
        let tree = read(&elements, SCREEN, false);
        let dimmed = tree.nodes.iter().find(|node| node.identifier.as_deref() == Some(AROUND_POPOVER)).expect("the dimmed part");
        assert_eq!(dimmed.rect, SCREEN.rect());
        assert_eq!(node(&tree, "Close").rect, elements[5].frame);
    }

    #[test]
    fn touches_are_dropped_while_a_view_controller_comes_or_goes_but_not_while_a_tab_does() {
        let part = |depth, class: &str| Element { class: class.into(), in_transition: true, ..el(depth, OTHER, "", [0.0, 0.0, 1032.0, 1376.0]) };
        let window = || Element { class: "UIWindow".into(), ..part(1, "") };
        let app = |parts: Vec<Element>| [vec![part(0, "UIApplication"), Element { kind: WINDOW, ..window() }, part(2, PRESENTATION)], parts].concat();
        let switches = || vec![part(6, TABS), part(6, PRESENTATION), part(7, "UINavigationTransitionView")];
        assert!(!drops_touches(&app(switches())));
        assert!(drops_touches(&app([switches(), vec![part(8, PUSHED)]].concat())), "pushed in a tab");
        assert!(drops_touches(&app([switches(), vec![part(2, PRESENTATION)]].concat())), "presented over the tabs");
        assert!(drops_touches(&app(vec![])), "no tabs");
        let sheet = Element { address: "0x51".into(), ..part(2, PRESENTATION) };
        let button = Element { address: "0x52".into(), ..part(3, "UIButton") };
        assert_ne!(controllers(&app(vec![])), controllers(&app(vec![sheet.clone()])), "a sheet came");
        assert_eq!(controllers(&app(vec![sheet.clone()])), controllers(&app(vec![sheet, button])), "a view of it did");
        let settled: Vec<_> = app(vec![part(2, PRESENTATION)]).into_iter().map(|part| Element { in_transition: false, ..part }).collect();
        assert!(!drops_touches(&settled));
    }

    /// Frames and classes of a popover on an iPad, on iOS 26.5.
    #[test]
    fn a_popover_takes_the_taps_around_it() {
        let pad = ViewportSize { width: 1032.0, height: 1376.0 };
        let full = [0.0, 0.0, 1032.0, 1376.0];
        let of = |class: &str, element: Element| Element { class: class.into(), ..element };
        let elements = [
            el(1, WINDOW, "", full),
            of(PRESENTATION, el(2, OTHER, "", full)),
            el(3, BUTTON, "Behind", [490.0, 268.0, 53.0, 21.0]),
            of(PRESENTATION, el(2, OTHER, "", full)),
            Element { identifier: AROUND_POPOVER.into(), ..el(3, OTHER, "dismiss popup", full) },
            el(3, POPOVER, "", [423.0, 88.0, 186.0, 136.0]),
            el(4, BUTTON, "Pop action", [476.0, 151.0, 81.0, 21.0]),
        ];
        let hittable = |elements: &[Element], label: &str| node(&read(elements, pad, false), label).hittable;
        assert!(hittable(&elements, "Pop action") && hittable(&elements, "dismiss popup"));
        assert!(!hittable(&elements, "Behind"));
        assert!(hittable(&elements[..3], "Behind"));
    }

    /// Frames and classes of a menu that a button opened, on iOS 26.5.
    #[test]
    fn a_menu_has_each_item_once_and_takes_the_taps_around_it() {
        let of = |class: &str, element: Element| Element { class: class.into(), ..element };
        let elements = [
            el(2, BUTTON, "Behind", [139.0, 363.0, 125.0, 80.0]),
            of("UIKit._UIMorphAnimationContainerView", el(2, OTHER, "", [0.0, 0.0, 390.0, 844.0])),
            of(MORPH, el(3, OTHER, "", [76.0, 110.0, 250.0, 272.0])),
            of("UIAccessibilityElement", el(4, OTHER, "Copy", [76.0, 120.0, 250.0, 42.0])),
            of(MENU, el(2, OTHER, "", [0.0, 0.0, 390.0, 844.0])),
            el(3, BUTTON, "Copy", [76.0, 120.0, 250.0, 42.0]),
        ];
        let tree = read(&[app(), elements.to_vec()].concat(), SCREEN, false);
        assert!(node(&tree, "Copy").hittable && !node(&tree, "Behind").hittable, "a tap around the menu dismisses it");
        let items: Vec<_> = tree.nodes.iter().filter(|node| node.label.as_deref() == Some("Copy")).map(|node| node.role.as_str()).collect();
        assert_eq!(items, ["Button"]);
    }

    /// Classes and frames of UIKit on iOS 26.5: a page sheet or one that dims nothing, and a sheet over it that closes.
    #[test]
    fn a_sheet_that_closes_brings_back_only_what_no_other_modal_screen_is_in_front_of() {
        let full = [0.0, 0.0, 390.0, 844.0];
        let of = |class: &str, address: &str, element: Element| Element { class: class.into(), address: address.into(), ..element };
        let held = |name: &str, top: f64| {
            let row = |y: f64| el(5, BUTTON, "row", [0.0, y, 390.0, 40.0]);
            vec![
                of(PRESENTATION, name, el(2, OTHER, "", full)),
                of(DIMMING, "", el(3, OTHER, "", [-390.0, -844.0, 1170.0, 2532.0])),
                of(PRESENTED, "", el(3, OTHER, "", [0.0, top, 390.0, 782.0])),
                el(4, BUTTON, name, [20.0, top + 20.0, 300.0, 40.0]),
                // Scrolled so far that a row it hides is where the screen is.
                el(4, TABLE, "", [0.0, top + 100.0, 390.0, 600.0]),
                row(top - 400.0),
            ]
        };
        let screen = |parts: &[&[Element]]| [app(), parts.concat()].concat();
        let (root, page, closing) = (held("root", 0.0), held("page", 62.0), held("closing", 844.0));
        let (front, springboard) = (std::process::id() as i32, std::os::unix::process::parent_id() as i32);
        let left = |modals: &Modals, pid: i32| {
            let mut elements = screen(&[&root, &page, &closing]);
            modals.leave_out_what_is_behind(pid, &mut elements);
            elements.into_iter().filter(|element| element.kind == BUTTON && element.depth == 4).map(|element| element.label).collect::<Vec<_>>()
        };

        assert!(shows_what_is_behind(&screen(&[&closing])));
        assert!(!shows_what_is_behind(&screen(&[&held("closing", 62.0)])), "it is up");
        assert!(!shows_what_is_behind(&screen(&[&root, &closing])), "what is behind it is listed");
        let mut unplaced = screen(&[&closing]);
        unplaced[0].frame = Rect::default();
        assert!(!shows_what_is_behind(&unplaced));

        let mut modals = Modals::default();
        modals.note(front, &screen(&[&root]));
        modals.note(front, &screen(&[&page]));
        modals.note(front, &screen(&[&held("closing", 62.0)]));
        assert_eq!(left(&modals, front), ["page", "closing"]);
        let mut elements = screen(&[&root, &page, &closing]);
        modals.leave_out_what_is_behind(front, &mut elements);
        let listed: Vec<_> = elements.iter().filter(|element| element.class == PRESENTATION).map(|element| element.address.as_str()).collect();
        assert_eq!((listed, elements.len()), (vec!["root", "page", "closing"], app().len() + 1 + page.len() + closing.len()));
        // An alert of SpringBoard, which runs beside the app.
        modals.note(springboard, &screen(&[&held("alert", 0.0)]));
        assert_eq!(left(&modals, front), ["page", "closing"]);
        assert_eq!(left(&modals, springboard), ["root", "page", "closing"], "the same addresses in another process");
        // The user dragged it to a height at which the screen behind it can be used.
        modals.note(front, &screen(&[&root, &page]));
        assert_eq!(left(&modals, front), ["root", "page", "closing"]);
    }

    /// An alert over a login screen, which shows the password field dimmed.
    #[test]
    fn a_password_field_behind_a_modal_screen_is_still_found() {
        let secure = |address: &str, y: f64, height: f64| Element { address: address.into(), ..el(2, SECURE_TEXT_FIELD, "", [20.0, y, 300.0, height]) };
        let (behind, front) = (secure("behind", 80.0, 44.0), secure("front", 400.0, 44.0));
        let plain = el(2, TEXT_FIELD, "", [20.0, 200.0, 300.0, 44.0]);
        let unplaced = secure("unplaced", 80.0, 0.0);
        let everything = [app(), vec![behind.clone(), front.clone(), plain, unplaced.clone()]].concat();
        assert_eq!(secure_left_out(&[app(), vec![front.clone()]].concat(), &everything), [behind.frame, unplaced.frame]);
        assert_eq!(
            secure_left_out(&[app(), vec![behind, secure("front", 410.0, 44.0)]].concat(), &everything),
            [front.frame, unplaced.frame],
            "it moved in between"
        );
    }

    #[test]
    fn the_first_presentation_is_listed_again_without_what_it_holds_while_a_modal_screen_hides_it() {
        let full = [0.0, 0.0, 390.0, 844.0];
        let held = |address: &str, class: &str| {
            let part = |class: &str, address: &str, depth: u32| Element { class: class.into(), address: address.into(), ..el(depth, OTHER, "", full) };
            vec![part(PRESENTATION, address, 2), part(class, "", 3)]
        };
        let pid = std::process::id() as i32;
        let mut modals = Modals::default();
        for (listed, read) in [
            (vec![held("root", PRESENTED)], vec!["root"]),
            (vec![held("page", DIMMING)], vec!["root", "page"]),
            (vec![held("over", "UIView")], vec!["root", "over"]),
            (vec![held("root", PRESENTED), held("undimmed", DIMMING)], vec!["root", "undimmed"]),
            // The app shows its home screen in place of the login screen.
            (vec![held("page", DIMMING)], vec!["root", "page"]),
            (vec![held("home", PRESENTED)], vec!["home"]),
        ] {
            let mut elements = [app(), listed.concat()].concat();
            let count = elements.len();
            modals.note(pid, &elements);
            modals.stand_in_for_first(pid, &mut elements);
            let shown: Vec<_> = elements.iter().filter(|element| element.class == PRESENTATION).map(|element| element.address.as_str()).collect();
            assert_eq!((shown, elements.len()), (read.clone(), count + read.len() - listed.len()));
        }

        let mut elements = [app(), held("login", DIMMING)].concat();
        elements[1].address = "window".into();
        let mut modals = Modals::default();
        modals.note(pid, &elements);
        modals.stand_in_for_first(pid, &mut elements);
        let shown: Vec<_> = elements[2..].iter().map(|element| (element.class.as_str(), element.address.as_str())).collect();
        assert_eq!(shown, [(PRESENTATION, "window"), (PRESENTATION, "login"), (DIMMING, "")], "the app came up with a modal screen");
    }

    /// Classes of UIKit on iOS 26.2: a screen that fills the display over the first one, and a sheet of half the height over it.
    #[test]
    fn a_screen_in_front_of_a_modal_one_is_read_though_uikit_leaves_it_out() {
        let held = |class: &str, address: &str, inside: &str| {
            let part = |class: &str, address: &str, depth: u32| Element {
                class: class.into(),
                address: address.into(),
                ..el(depth, OTHER, "", [0.0, 0.0, 390.0, 844.0])
            };
            vec![part(PRESENTATION, address, 2), part(class, "", 3), el(4, BUTTON, inside, [20.0, 500.0, 300.0, 40.0])]
        };
        let screen = |parts: &[&[Element]]| {
            let mut elements = app();
            elements[1].address = "window".into();
            [elements, parts.concat()].concat()
        };
        let windows = |parts: &[&[Element]]| screen(parts).into_iter().filter(|element| element.depth <= 2).collect::<Vec<_>>();
        let (root, cover, sheet) = (held(PRESENTED, "root", "Open"), held("UIView", "cover", "Behind"), held(DIMMING, "sheet", "Close"));
        let pid = std::process::id() as i32;
        let mut modals = Modals::default();
        modals.note(pid, &screen(&[&root]));
        assert_eq!(modals.hides(pid, &screen(&[&root])), None);
        // UIKit lists the modal screen alone, with the sheet over it or without.
        let read = screen(&[&cover]);
        modals.note(pid, &read);
        assert_eq!(modals.hides(pid, &read), Some(false));
        assert!(!has_in_front_of_modal(&read, &windows(&[&root, &cover])));
        assert!(has_in_front_of_modal(&read, &windows(&[&root, &cover, &sheet])));
        assert!(!has_in_front_of_modal(&read, &windows(&[&root, &sheet])), "the modal screen went in between");
        let mut everything = screen(&[&root, &cover, &sheet]);
        modals.leave_out_what_is_behind(pid, &mut everything);
        let buttons: Vec<_> = everything.iter().filter(|element| element.kind == BUTTON).map(|element| element.label.as_str()).collect();
        assert_eq!(buttons, ["Behind", "Close"]);
    }

    /// Classes of UIKit on iOS 26.2: the popover of a compact date picker over the screen that holds the picker.
    #[test]
    fn a_popover_leaves_the_rest_of_the_screen_to_read_and_takes_its_touches() {
        let full = [0.0, 0.0, 390.0, 844.0];
        let of = |class: &str, address: &str, depth: u32| Element { class: class.into(), address: address.into(), ..el(depth, OTHER, "", full) };
        let mut window = app();
        window[1].address = "window".into();
        let root = [
            of(PRESENTATION, "root", 2),
            of(PRESENTED, "", 3),
            el(4, STATIC_TEXT, "date: 2026-01-01", [20.0, 100.0, 300.0, 20.0]),
            el(4, BUTTON, "Under", [40.0, 320.0, 100.0, 40.0]),
            el(4, BUTTON, "Save", [20.0, 700.0, 300.0, 40.0]),
        ];
        let picker = [
            of(PRESENTATION, "picker", 2),
            of("_UIDatePickerContainerView", "", 3),
            of("UIView", "", 4),
            Element { class: DATE_PLATTER.into(), ..el(5, OTHER, "", [20.0, 300.0, 350.0, 330.0]) },
            el(6, BUTTON, "15", [100.0, 400.0, 40.0, 40.0]),
            Element { identifier: AROUND_POPOVER.into(), ..el(4, BUTTON, "dismiss popup", full) },
        ];
        let screen = |parts: &[&[Element]]| [window.as_slice(), parts.concat().as_slice()].concat();
        let pid = std::process::id() as i32;
        let mut modals = Modals::default();
        modals.note(pid, &screen(&[&root]));
        // UIKit lists the popover alone.
        let read_alone = screen(&[&picker]);
        modals.note(pid, &read_alone);
        assert_eq!(modals.hides(pid, &read_alone), Some(true));
        let mut everything = screen(&[&root, &picker]);
        modals.leave_out_what_is_behind(pid, &mut everything);
        let tree = read(&everything, SCREEN, false);
        let hittable: Vec<_> = tree.nodes.iter().skip(1).filter_map(|node| Some((node.label.as_deref()?, node.hittable))).collect();
        assert_eq!(hittable, [("date: 2026-01-01", false), ("Save", false), ("15", true), ("dismiss popup", true)]);
    }

    /// A screen that fills the display can open a popover before it was read once. UIKit lists the popover alone then, and no
    /// read has said that the screen in between hides the first one.
    #[test]
    fn a_popover_brings_back_nothing_from_behind_the_screen_it_opened_on() {
        let full = [0.0, 0.0, 390.0, 844.0];
        let of = |class: &str, address: &str, depth: u32| Element { class: class.into(), address: address.into(), ..el(depth, OTHER, "", full) };
        let mut window = app();
        window[1].address = "window".into();
        let root = [of(PRESENTATION, "root", 2), of(PRESENTED, "", 3), el(4, STATIC_TEXT, "first screen", [20.0, 100.0, 300.0, 20.0])];
        let cover = [of(PRESENTATION, "cover", 2), of("UIView", "", 3), el(4, STATIC_TEXT, "date: 2026-01-01", [20.0, 100.0, 300.0, 20.0])];
        let picker = [
            of(PRESENTATION, "picker", 2),
            of("_UIDatePickerContainerView", "", 3),
            of("UIView", "", 4),
            Element { class: DATE_PLATTER.into(), ..el(5, OTHER, "", [20.0, 300.0, 350.0, 330.0]) },
            el(6, BUTTON, "15", [100.0, 400.0, 40.0, 40.0]),
            Element { identifier: AROUND_POPOVER.into(), ..el(4, BUTTON, "dismiss popup", full) },
        ];
        let screen = |parts: &[&[Element]]| [window.as_slice(), parts.concat().as_slice()].concat();
        let pid = std::process::id() as i32;
        for cover_was_read in [false, true] {
            let mut modals = Modals::default();
            modals.note(pid, &screen(&[&root]));
            if cover_was_read {
                modals.note(pid, &screen(&[&cover]));
            }
            modals.note(pid, &screen(&[&picker]));
            let mut everything = screen(&[&root, &cover, &picker]);
            modals.leave_out_what_is_behind(pid, &mut everything);
            let tree = read(&everything, SCREEN, false);
            let shown: Vec<_> = tree.nodes.iter().skip(1).filter_map(|node| Some((node.label.as_deref()?, node.hittable))).collect();
            assert_eq!(shown, [("date: 2026-01-01", false), ("15", true), ("dismiss popup", true)], "the screen was read before: {cover_was_read}");
        }
    }

    /// UIKit gives the address of a view that is gone to the next one, and that one need not be modal.
    #[test]
    fn a_dismissed_modal_screen_and_an_app_that_ended_are_forgotten() {
        let held = |address: &&str| {
            let part = |class: &str, address: &str, depth: u32| Element {
                class: class.into(),
                address: address.into(),
                ..el(depth, OTHER, "", [0.0, 0.0, 390.0, 844.0])
            };
            vec![part(PRESENTATION, address, 2), part(if *address == "root" { PRESENTED } else { DIMMING }, "", 3)]
        };
        let (ended, running) = (i32::MAX, std::process::id() as i32);
        let mut modals = Modals::default();
        modals.note(ended, &[app(), held(&"root")].concat());
        assert!(modals.0.contains_key(&ended));
        for (listed, left) in [
            (vec!["root"], vec!["root"]),
            (vec!["page"], vec!["root", "page"]),
            (vec!["over", "undimmed"], vec!["root", "page", "over"]),
            (vec!["page"], vec!["root", "page"]),
            (vec!["root", "page"], vec!["root"]),
            (vec!["page"], vec!["root", "page"]),
            (vec![], vec![]),
        ] {
            modals.note(running, &[app(), listed.iter().flat_map(held).collect()].concat());
            let known: Vec<_> = modals.0.iter().flat_map(|(pid, windows)| windows.values().flatten().map(|address| (*pid, address.as_str()))).collect();
            assert_eq!(known, left.into_iter().map(|address| (running, address)).collect::<Vec<_>>(), "{listed:?}");
        }
        assert!(modals.0.is_empty());
    }

    /// Frames of the home screen of Bluesky on iOS 26.2, and of General in Settings.
    #[test]
    fn a_navigation_bar_covers_the_rows_under_it_only_when_it_shows_something() {
        let header = [0.0, 62.0, 390.0, 54.0];
        let mut elements = app();
        elements.push(el(2, NAVIGATION_BAR, "", header));
        elements.push(el(3, OTHER, "", [0.0; 4]));
        elements.push(el(2, BUTTON, "Open drawer menu", [13.0, 67.7, 33.0, 33.0]));
        assert!(node(&read(&elements, SCREEN, false), "Open drawer menu").hittable);
        for shown in [el(3, BUTTON, "Settings", [16.0, 62.0, 44.0, 44.0]), el(3, STATIC_TEXT, "General", [170.0, 73.7, 62.0, 20.7])] {
            elements[3] = shown;
            assert!(!node(&read(&elements, SCREEN, false), "Open drawer menu").hittable, "{} is on the bar", elements[3].label);
        }
    }

    /// Frames and classes of an iPad Air on iOS 26.5, with a screen pushed in a tab of Router Tester.
    #[test]
    fn a_floating_tab_bar_is_in_front_of_the_navigation_bar_it_shares_the_top_with() {
        let tablet = ViewportSize { width: 1024.0, height: 1366.0 };
        let full = [0.0, 0.0, 1024.0, 1366.0];
        let of = |class: &str, element: Element| Element { class: class.into(), ..element };
        let elements = [
            el(0, APPLICATION, "Router Tester", full),
            el(1, WINDOW, "", full),
            of(FLOATING_TAB_BAR, el(2, OTHER, "", [0.0, 32.0, 1024.0, 44.0])),
            of("_UIFloatingTabBarItemCell", el(3, CELL, "Home", [429.25, 36.0, 78.5, 36.0])),
            el(2, NAVIGATION_BAR, "Library details", [0.0, 32.0, 1024.0, 100.0]),
            el(3, BUTTON, "Library root", [10.0, 32.0, 143.0, 44.0]),
            el(2, SCROLL_VIEW, "", full),
            el(3, CELL, "Row", [0.0, 80.0, 1024.0, 44.0]),
        ];
        let tree = read(&elements, tablet, false);
        assert_eq!(["Home", "Library root", "Row"].map(|label| node(&tree, label).hittable), [true, true, false]);

        let window = || el(1, WINDOW, "", full);
        let presentation = || of(PRESENTATION, el(2, OTHER, "", full));
        for over in [vec![presentation()], vec![window(), presentation()], vec![window()]] {
            let bar = [el(3, NAVIGATION_BAR, "Over it", [0.0, 32.0, 1024.0, 100.0]), el(4, BUTTON, "Done", [900.0, 36.0, 80.0, 36.0])];
            let tree = read(&[&elements[..], &over, &bar].concat(), tablet, false);
            assert_eq!(["Home", "Done"].map(|label| node(&tree, label).hittable), [false, true]);
        }
    }

    /// Frames and classes of an iPad Air on iOS 26.5, with the split view of Expo Router.
    #[test]
    fn a_navigation_bar_in_a_split_view_covers_nothing_in_the_columns_that_float_over_its_own() {
        let tablet = ViewportSize { width: 1024.0, height: 1366.0 };
        let full = [0.0, 0.0, 1024.0, 1366.0];
        let column = |frame| Element { class: SPLIT_COLUMN.into(), ..el(2, OTHER, "", frame) };
        let elements = [
            el(0, APPLICATION, "Router Tester", full),
            el(1, WINDOW, "", full),
            column([10.0, 32.0, 320.0, 1324.0]),
            el(3, NAVIGATION_BAR, "Sidebar", [10.0, 32.0, 320.0, 54.0]),
            el(4, BUTTON, "Hide Sidebar", [272.0, 36.0, 54.0, 36.0]),
            el(3, CELL, "Sidebar row", [30.0, 40.0, 280.0, 38.0]),
            column(full),
            el(3, NAVIGATION_BAR, "Detail", [0.0, 32.0, 1024.0, 54.0]),
            el(4, STATIC_TEXT, "Detail", [659.0, 44.0, 46.0, 21.0]),
            el(3, CELL, "Detail row", [350.0, 54.0, 654.0, 17.0]),
        ];
        let tree = read(&elements, tablet, false);
        assert_eq!(["Hide Sidebar", "Sidebar row", "Detail row"].map(|label| node(&tree, label).hittable), [true, false, false]);
    }

    #[test]
    fn a_push_shows_by_the_view_that_a_navigation_controller_holds() {
        let full = [0.0, 0.0, 390.0, 844.0];
        let at = |address: &str, class: &str, element: Element| Element { address: address.into(), class: class.into(), ..element };
        let holder = || at("holder", CONTROLLER_HOLDER, el(2, OTHER, "", full));
        // The first screen has a navigation controller of its own.
        let first = || {
            vec![
                at("first", "UIView", el(3, OTHER, "", full)),
                at("inner", CONTROLLER_HOLDER, el(4, OTHER, "", full)),
                at("tab", "UIView", el(5, OTHER, "", full)),
            ]
        };
        let second = || vec![at("second", "UIView", el(3, OTHER, "", full)), at("button", "UIButton", el(4, BUTTON, "Continue", full))];
        let screens = |views: Vec<Element>| -> Vec<String> {
            read(&[app(), vec![holder()], views].concat(), SCREEN, false).nodes.into_iter().filter_map(|node| node.window_id).collect()
        };
        assert_eq!(screens(first()), ["first", "tab"]);
        assert_eq!(screens([first(), second()].concat()), ["first", "tab", "second"]);
        assert_eq!(screens(second()), ["second"]);
    }

    #[test]
    fn a_sheet_that_only_authenticates_has_nothing_to_press() {
        let all = [0.0, 0.0, 390.0, 844.0];
        let mut elements =
            vec![el(0, APPLICATION, "", all), Element { identifier: "authentication_ui".into(), ..el(1, OTHER, "", all) }, el(2, STATIC_TEXT, "Face ID", all)];
        assert!(only_authenticates(&elements));
        elements.push(el(2, BUTTON, "Try Face ID Again", all));
        assert!(!only_authenticates(&elements));
        assert!(!only_authenticates(&elements[..1]));
    }

    #[test]
    fn what_is_off_the_screen_is_left_out() {
        let mut elements = app();
        elements.push(el(2, SCROLL_VIEW, "list", [0.0, 100.0, 390.0, 500.0]));
        elements.push(el(3, OTHER, "content", [0.0, -900.0, 390.0, 9000.0]));
        elements.push(el(4, BUTTON, "scrolled past", [0.0, 40.0, 390.0, 56.0]));
        elements.push(el(4, BUTTON, "cut by the edge", [0.0, 580.0, 390.0, 56.0]));
        elements.push(el(4, BUTTON, "rendered ahead", [0.0, 640.0, 390.0, 56.0]));
        elements.push(el(5, OTHER, "of no size, ahead", [0.0; 4]));
        elements.push(el(2, OTHER, "of no size, here", [0.0; 4]));
        elements.push(el(2, OTHER, "moved out", [0.0, 900.0, 390.0, 50.0]));
        elements.push(el(3, BUTTON, "hangs over", [0.0, 800.0, 390.0, 150.0]));
        let tree = read(&elements, SCREEN, false);
        let labels: Vec<_> = tree.nodes.iter().filter_map(|node| node.label.as_deref()).collect();
        assert_eq!(labels, ["App", "list", "content", "cut by the edge", "of no size, here", "moved out", "hangs over"]);
        assert!(node(&tree, "list").hidden_above && node(&tree, "list").hidden_below);
    }

    #[test]
    fn an_alert_takes_every_touch_until_it_is_answered() {
        let mut elements = app();
        elements.push(el(2, BUTTON, "behind", [0.0, 700.0, 390.0, 40.0]));
        elements.push(el(2, ALERT, "Open?", [50.0, 300.0, 290.0, 200.0]));
        elements.push(el(3, BUTTON, "Cancel", [60.0, 440.0, 130.0, 44.0]));
        elements.push(el(3, BUTTON, "Open", [200.0, 440.0, 130.0, 44.0]));
        elements.push(el(2, BUTTON, "Open", [200.0, 440.0, 130.0, 44.0]));
        let tree = read(&elements, SCREEN, false);
        assert!(!node(&tree, "behind").hittable);
        assert_eq!(tree.nodes.iter().filter(|node| node.hittable && node.label.as_deref() == Some("Open")).count(), 2);
    }

    #[test]
    fn a_keyboard_covers_what_is_behind_it_only_while_it_is_on_screen() {
        let with = |y: f64| {
            let mut elements = app();
            elements.push(el(2, BUTTON, "submit", [0.0, 700.0, 390.0, 40.0]));
            elements.push(Element { class: KEYBOARD_WINDOW.into(), ..el(1, WINDOW, "", [0.0, 0.0, 390.0, 844.0]) });
            elements.push(el(2, OTHER, "holder", [0.0, 0.0, 390.0, 844.0]));
            elements.push(el(3, KEYBOARD, "", [0.0, y, 390.0, 227.0]));
            elements.push(el(4, KEY, "a", [5.0, y + 5.0, 30.0, 50.0]));
            elements.push(el(3, BUTTON, "Dictate", [313.0, y + 216.0, 68.0, 69.0]));
            read(&elements, SCREEN, false)
        };
        let shown = with(559.0);
        assert_eq!(shown.keyboard, KeyboardInfo::Visible { frame: Rect { x: 0.0, y: 559.0, width: 390.0, height: 285.0 } });
        assert!(!node(&shown, "submit").hittable && node(&shown, "a").hittable);
        assert!(node(&shown, "Dictate").on_keyboard && !node(&shown, "submit").on_keyboard);
        assert!(!node(&shown, "holder").on_keyboard, "a list above the keys can still be swiped");
        let gone = with(888.0);
        assert_eq!(gone.keyboard, KeyboardInfo::Absent);
        assert!(node(&gone, "submit").hittable);
    }

    #[test]
    fn a_keyboard_that_was_dismissed_is_hidden_whichever_way_the_device_is_turned() {
        let sideways = ViewportSize { width: 844.0, height: 390.0 };
        let shown = |y: f64, viewport| {
            let board = el(2, KEYBOARD, "", [75.0, y, 694.0, 180.0]);
            let elements = [vec![el(0, APPLICATION, "App", [0.0, 0.0, 844.0, 390.0])], vec![board]].concat();
            let snapshot = matches!(read(&elements, viewport, false).keyboard, KeyboardInfo::Visible { .. });
            assert_eq!(shows_keyboard(&elements, viewport), snapshot, "both answer alike");
            snapshot
        };
        assert!(shown(210.0, sideways));
        // It waits just below the screen, whose longer side would still hold it.
        assert!(!shown(390.0, sideways) && !shown(844.0, SCREEN));
    }

    /// Frames of a permission prompt on an iPhone held in landscape. Turning the device once more leaves the windows of
    /// SpringBoard upright and turns only the application.
    #[test]
    fn a_system_alert_is_where_the_user_sees_it_in_landscape() {
        const WINDOW: u16 = 0;
        let alert = |application: [f64; 4]| {
            vec![
                el(0, APPLICATION, "SpringBoard", application),
                el(1, WINDOW, "", [0.0, 0.0, 1170.0, 2532.0]),
                el(1, WINDOW, "", [0.0, 0.0, 390.0, 844.0]),
                el(2, ALERT, "Allow “Maps” to use your location?", [29.0, 262.0, 353.0, 320.0]),
                el(3, BUTTON, "Allow Once", [100.0, 278.0, 48.0, 288.0]),
                el(3, BUTTON, "Don’t Allow", [45.0, 278.0, 48.0, 288.0]),
            ]
        };
        let (upright, sideways) = ([0.0, 0.0, 390.0, 844.0], [0.0, 0.0, 844.0, 390.0]);
        for application in [upright, sideways] {
            for (orientation, frame) in [
                (Orientation::LandscapeLeft, Rect { x: 262.0, y: 8.0, width: 320.0, height: 353.0 }),
                (Orientation::LandscapeRight, Rect { x: 262.0, y: 29.0, width: 320.0, height: 353.0 }),
            ] {
                let mut elements = alert(application);
                face_user(&mut elements, orientation, SCREEN);
                assert_eq!(elements[0].frame, Rect { x: 0.0, y: 0.0, width: 844.0, height: 390.0 });
                assert_eq!(elements[3].frame, frame, "{orientation:?}");
                let button = alert_button(&elements, AlertAction::Dismiss).expect("the alert has it");
                let drawn = alert(application)[5].frame.center();
                assert_eq!(super::super::hid::upright(button.frame.center(), orientation, SCREEN), drawn, "the finger lands where it is drawn");
                let viewport = ViewportSize { width: SCREEN.height, height: SCREEN.width };
                assert!(node(&read(&elements, viewport, false), "Don’t Allow").hittable);
            }
        }
        let mut held_upright = alert(upright);
        face_user(&mut held_upright, Orientation::Portrait, SCREEN);
        assert_eq!(held_upright[3].frame, alert(upright)[3].frame);
    }

    #[test]
    fn a_window_of_the_home_screen_that_turned_already_stays_beside_one_that_did_not() {
        let mut elements = vec![
            el(0, APPLICATION, "SpringBoard", [0.0, 0.0, 844.0, 390.0]),
            el(1, 0, "", [0.0, 0.0, 844.0, 390.0]),
            el(2, BUTTON, "Icon", [400.0, 300.0, 100.0, 44.0]),
            el(1, 0, "", [0.0, 0.0, 390.0, 844.0]),
            // A window that does not fill the screen is listed as the one before it.
            el(1, 0, "", [0.0, 0.0, 390.0, 50.0]),
        ];
        face_user(&mut elements, Orientation::LandscapeLeft, SCREEN);
        assert_eq!(elements[2].frame, Rect { x: 400.0, y: 300.0, width: 100.0, height: 44.0 });
        assert_eq!(elements[4].frame, Rect { x: 0.0, y: 0.0, width: 50.0, height: 390.0 });
    }

    #[test]
    fn an_alert_with_the_same_buttons_that_asks_something_else_is_another_one() {
        let asks = |title: &str| {
            let button = el(3, BUTTON, "Don’t Allow", [60.0, 440.0, 130.0, 44.0]);
            [app(), vec![el(2, ALERT, title, [50.0, 300.0, 290.0, 200.0]), button]].concat()
        };
        let camera = asks("“App” Would Like to Access the Camera");
        assert!(same_alert(&camera, &asks("“App” Would Like to Access the Camera")));
        assert!(!same_alert(&asks("“App” Would Like to Access the Microphone"), &camera));
        assert!(!same_alert(&app(), &camera) && !same_alert(&app(), &app()));
        let button = alert_button(&camera, AlertAction::Dismiss).expect("the alert has it");
        let mut moved = camera.clone();
        moved[3].frame.y += 40.0;
        assert_eq!(same_button(&moved, &camera, &button), Some(&moved[3]));
        assert_eq!(same_button(&asks("“App” Would Like to Access the Microphone"), &camera, &button), None, "it came up while the first one settled");
    }

    #[test]
    fn only_the_question_whether_to_open_a_link_is_answered_in_any_language() {
        let german =
            LinkPrompt { title: "In „%@“ öffnen?".into(), title_with_source: "Die App „%@“ möchte „%@“ öffnen".into(), open: "Öffnen".into() };
        let prompts = [german, LinkPrompt::english()];
        let answered = |title: &str, buttons: [&str; 2]| {
            let mut elements = app();
            elements.push(el(2, ALERT, title, [50.0, 300.0, 290.0, 200.0]));
            elements.push(el(3, BUTTON, buttons[0], [60.0, 440.0, 130.0, 44.0]));
            elements.push(el(3, BUTTON, buttons[1], [200.0, 440.0, 130.0, 44.0]));
            link_button(&elements, &prompts).map(|button| button.label)
        };
        assert_eq!(answered("Open in “Bench”?", ["Cancel", "Open"]).as_deref(), Some("Open"));
        assert_eq!(answered("In „Bench“ öffnen?", ["Abbrechen", "Öffnen"]).as_deref(), Some("Öffnen"));
        assert_eq!(answered("“Safari” wants to open “Bench”", ["Cancel", "Open"]).as_deref(), Some("Open"));
        assert_eq!(answered("“Bench” Would Like to Send You Notifications", ["Don’t Allow", "Allow"]), None);
        assert_eq!(answered("„Bench“ möchte dir Mitteilungen senden", ["Nicht erlauben", "Erlauben"]), None);
        assert_eq!(answered("Allow “Bench” to paste?", ["Don’t Allow Paste", "Allow Paste"]), None);
        assert_eq!(answered("Open in “”?", ["Cancel", "Open"]), None);
        assert_eq!(answered("Open in “Bench”?", ["Cancel", "Allow"]), None);
    }

    #[test]
    fn a_scroller_tells_what_it_hides() {
        let read = |parts: Vec<Element>| {
            let list = el(2, SCROLL_VIEW, "list", [0.0, 100.0, 390.0, 500.0]);
            let tree = super::read(&[app(), vec![list], parts].concat(), SCREEN, false);
            assert!(tree.nodes.iter().all(|node| node.subrole.as_deref() != Some(SCROLL_INDICATOR)));
            let list = node(&tree, "list");
            (list.hidden_above, list.hidden_below)
        };
        let indicator = |label: &str, value: &str| {
            vec![Element { class: SCROLL_INDICATOR.into(), value: value.into(), ..el(3, OTHER, label, [357.0, 100.0, 30.0, 500.0]) }]
        };
        assert_eq!(read(indicator("Vertical scroll bar, 3 pages", "0%")), (false, true));
        assert_eq!(read(indicator("Vertical scroll bar, 3 pages", "40%")), (true, true));
        assert_eq!(read(indicator("Vertical scroll bar, 3 pages", "100%")), (true, false));
        assert_eq!(read(indicator("Vertical scroll bar, 1 page", "0%")), (false, false));
        assert_eq!(read(vec![el(3, BUTTON, "above", [0.0, 40.0, 390.0, 50.0]), el(3, BUTTON, "shown", [0.0, 200.0, 390.0, 50.0])]), (true, false));
        // A list that is turned over says 0% at its bottom.
        let row = |y: f64| vec![el(3, BUTTON, "row", [0.0, y, 390.0, 50.0])];
        let turned = |value: &str, y: f64| read([row(300.0), row(y), indicator("Vertical scroll bar, 3 pages", value)].concat());
        assert_eq!([turned("0%", 20.0), turned("40%", 20.0), turned("100%", 700.0)], [(true, false), (true, true), (false, true)]);
        assert_eq!([turned("0%", 700.0), turned("100%", 20.0)], [(false, true), (true, false)]);
        // A list in the scroller keeps its own rows above both.
        let inner = [el(3, SCROLL_VIEW, "inner", [0.0, 100.0, 390.0, 200.0]), el(4, BUTTON, "row", [0.0, 20.0, 390.0, 50.0])];
        assert_eq!(read([inner.to_vec(), indicator("Vertical scroll bar, 3 pages", "0%")].concat()), (false, true));
        // The next card of a carousel is beside the screen, not below it.
        assert_eq!(read(vec![el(3, BUTTON, "card", [400.0, 700.0, 300.0, 50.0])]), (false, false));
    }

    #[test]
    fn leaving_out_layout_keeps_each_control_under_its_nearest_kept_ancestor() {
        let mut elements = app();
        elements.push(el(2, SCROLL_VIEW, "list", [0.0, 0.0, 390.0, 844.0]));
        elements.push(el(3, OTHER, "", [0.0, 0.0, 390.0, 100.0]));
        elements.push(el(4, BUTTON, "deep", [0.0, 0.0, 390.0, 50.0]));
        elements.push(el(2, OTHER, "", [0.0, 0.0, 390.0, 100.0]));
        elements.push(el(3, BUTTON, "beside", [0.0, 0.0, 390.0, 50.0]));
        let tree = read(&elements, SCREEN, true);
        let shape: Vec<_> = tree.nodes.iter().map(|node| (node.index, node.depth, node.label.as_deref().unwrap_or_default())).collect();
        assert_eq!(shape, [(0, 0, "App"), (1, 1, "list"), (2, 2, "deep"), (3, 1, "beside")]);
        let kept = |kind| is_interactive(&el(2, kind, "", [0.0, 0.0, 10.0, 10.0]));
        assert!(![ANY, GROUP, STATUS_BAR, PAGE_INDICATOR, PROGRESS_INDICATOR, ACTIVITY_INDICATOR, IMAGE, STATIC_TEXT, REMOTE].into_iter().any(kept));
        assert!([ICON, TAB_BAR, LINK, PICKER_WHEEL, ElementType::TableColumn as u16, ElementType::Splitter as u16].into_iter().all(kept));
    }

    #[test]
    fn an_alert_is_answered_by_name_and_else_by_place() {
        let answer = |buttons: &[(&str, [f64; 4])], action| {
            let mut elements = app();
            elements.push(el(2, ALERT, "Allow?", [50.0, 300.0, 290.0, 200.0]));
            elements.extend(buttons.iter().map(|(label, frame)| el(3, BUTTON, label, *frame)));
            alert_button(&elements, action).map(|button| button.label)
        };
        let (left, right) = ([60.0, 440.0, 130.0, 44.0], [200.0, 440.0, 130.0, 44.0]);
        let row = [("Abbrechen", left), ("Öffnen", right)];
        assert_eq!(answer(&row, AlertAction::Accept).as_deref(), Some("Öffnen"));
        assert_eq!(answer(&row, AlertAction::Dismiss).as_deref(), Some("Abbrechen"));
        let stack =
            [("Allow Once", [60.0, 340.0, 270.0, 44.0]), ("Allow While Using App", [60.0, 390.0, 270.0, 44.0]), ("Don’t Allow", [60.0, 440.0, 270.0, 44.0])];
        assert_eq!(answer(&stack, AlertAction::Accept).as_deref(), Some("Allow While Using App"));
        assert_eq!(answer(&stack, AlertAction::Dismiss).as_deref(), Some("Don’t Allow"));
        // A label that says no leaves the other one, wherever it is.
        let paste = [("Allow Paste", left), ("Don’t Allow Paste", right)];
        assert_eq!(answer(&paste, AlertAction::Accept).as_deref(), Some("Allow Paste"));
        // The only button does both.
        assert_eq!(answer(&[("OK", left)], AlertAction::Dismiss).as_deref(), Some("OK"));
        assert!(alert_button(&app(), AlertAction::Accept).is_none());
    }

    /// Frames of a banner on an iPhone with iOS 26. The home screen lists it in two holders, each with its platter twice.
    #[test]
    fn the_banner_of_a_notification_is_listed_once_over_the_app_and_takes_the_touches_there() {
        let (full, frame) = ([0.0, 0.0, 402.0, 874.0], [8.0, 59.0, 386.0, 66.0]);
        let named =
            |depth, kind, identifier: &str, label: &str, frame| Element { identifier: identifier.into(), in_transition: true, ..el(depth, kind, label, frame) };
        let platter = || {
            let button = named(8, BUTTON, "ShortLook.Platter.Content.Seamless", "now, Lab order-9 is ready, Press to open it.", frame);
            vec![
                named(7, OTHER, "ShortLook.Platter", "", frame),
                button,
                named(9, STATIC_TEXT, "NotificationTitle", "Lab order-9 is ready", [72.0, 73.0, 270.0, 18.0]),
            ]
        };
        let holder = || {
            let look = named(6, OTHER, BANNER, "E2E BENCHMARK, now, Lab order-9 is ready, Press to open it.", frame);
            [vec![el(4, OTHER, "Notification", frame), el(5, OTHER, "", frame), look], platter(), platter()].concat()
        };
        let home = [vec![el(0, APPLICATION, " ", full), el(1, WINDOW, "", full), el(2, OTHER, "", full), el(3, OTHER, "", frame)], holder(), holder()].concat();
        let listed = banner(&home).expect("it is up");
        let parts: Vec<_> = listed.iter().map(|element| (element.depth, element.identifier.as_str())).collect();
        assert_eq!(parts, [(1, BANNER), (2, "ShortLook.Platter"), (3, "ShortLook.Platter.Content.Seamless"), (4, "NotificationTitle")]);
        assert!(listed.iter().all(|element| element.system && !element.in_transition));
        assert!(banner(&home[..4]).is_none());

        let mut elements = vec![el(0, APPLICATION, "App", full), el(1, WINDOW, "", full), el(2, NAVIGATION_BAR, "", [0.0, 54.0, 402.0, 44.0])];
        elements.push(el(3, BUTTON, "Back", [16.0, 60.0, 44.0, 44.0]));
        elements.push(el(2, BUTTON, "Schedule", [16.0, 400.0, 370.0, 44.0]));
        let (under, beside) = (Point { x: 207.0, y: 82.0 }, Point { x: 207.0, y: 422.0 });
        assert!(!is_on_banner(&elements, under));
        elements.extend(listed);
        assert!(is_on_banner(&elements, under) && !is_on_banner(&elements, beside));
        let mut next = elements.clone();
        next.last_mut().unwrap().label = "Lab order-7 is ready".into();
        assert!(same_banner(&elements, &elements) && !same_banner(&next, &elements), "another notification in the same frame is another banner");
        let tree = read(&elements, ViewportSize { width: 402.0, height: 874.0 }, false);
        let title = node(&tree, "Lab order-9 is ready");
        assert!(title.hittable && title.bundle_id.as_deref() == Some(HOME_SCREEN), "the bar of the app is behind it");
        assert!(!node(&tree, "Back").hittable && node(&tree, "Schedule").hittable);
        assert!(node(&tree, "Schedule").bundle_id.is_none());
    }

    /// Parts of what the home screen lists while the prompt for notifications is up, on an iPhone with iOS 26.
    #[test]
    fn a_system_alert_is_listed_over_the_app_it_covers_and_keeps_every_touch_from_it() {
        let full = [0.0, 0.0, 402.0, 874.0];
        let named = |depth, identifier: &str| Element { identifier: identifier.into(), ..el(depth, OTHER, "", full) };
        let home = vec![
            el(0, APPLICATION, " ", full),
            el(1, WINDOW, "", full),
            named(2, "AppSwitcherContentView"),
            named(3, "card:dev.e2e.benchmark:sceneID:dev.e2e.benchmark-default"),
            el(1, WINDOW, "", full),
            el(2, OTHER, "", full),
            el(3, ALERT, "Send You Notifications", [66.0, 331.0, 270.0, 212.0]),
            el(4, STATIC_TEXT, "Notifications may include alerts", [82.0, 351.0, 238.0, 44.0]),
            el(4, BUTTON, "Don’t Allow", [66.0, 499.0, 135.0, 44.0]),
            el(4, BUTTON, "Allow", [201.0, 499.0, 135.0, 44.0]),
        ];
        let alert = system_alert(&home, "dev.e2e.benchmark").expect("it is up over the app");
        let parts: Vec<_> = alert.iter().map(|element| (element.depth, element.label.as_str())).collect();
        assert_eq!(parts, [(1, "Send You Notifications"), (2, "Notifications may include alerts"), (2, "Don’t Allow"), (2, "Allow")]);
        assert!(alert.iter().all(|element| element.system));
        // Over the home screen, or over another app, nothing of this app shows.
        assert!(system_alert(&home, "com.apple.Preferences").is_none());
        assert!(system_alert(&home[..6], "dev.e2e.benchmark").is_none());
        // An alert that was answered leaves the home screen in front for a moment, and the app still shows under it.
        assert!(shows_app(&home[..6], "dev.e2e.benchmark") && !shows_app(&home[..6], "com.apple.Preferences"));
        assert!(!shows_app(&home[..3], "dev.e2e.benchmark"), "the home screen itself");
        let (on_button, beside) = (Point { x: 268.0, y: 521.0 }, Point { x: 201.0, y: 700.0 });
        assert!(is_on_alert(&home, on_button) && !is_on_alert(&home, beside) && !is_on_alert(&home[..6], on_button));

        let mut elements = vec![el(0, APPLICATION, "App", full), el(1, WINDOW, "", full)];
        elements.push(el(2, BUTTON, "Under", [16.0, 400.0, 370.0, 44.0]));
        elements.push(el(2, BUTTON, "Beside", [16.0, 700.0, 370.0, 44.0]));
        elements.extend(alert);
        let tree = read(&elements, ViewportSize { width: 402.0, height: 874.0 }, false);
        assert!(!node(&tree, "Under").hittable && !node(&tree, "Beside").hittable);
        assert!(node(&tree, "Allow").hittable && node(&tree, "Allow").bundle_id.as_deref() == Some(HOME_SCREEN));
        assert!(node(&tree, "Beside").bundle_id.is_none());
    }

    #[test]
    fn an_app_behind_the_one_in_front_is_listed_after_it_where_nobody_sees_or_touches_it() {
        let front = [app(), vec![el(2, BUTTON, "Done", [16.0, 47.0, 44.0, 44.0])]].concat();
        let behind = [app(), vec![el(2, STATIC_TEXT, "backgrounds: 1", [16.0, 100.0, 200.0, 20.0]), el(2, BUTTON, "Done", [16.0, 47.0, 44.0, 44.0])]].concat();
        let mut nodes = read(&front, SCREEN, false).nodes;
        let shown = nodes.len();
        put_behind(&mut nodes, read(&behind, SCREEN, false).nodes, "dev.e2e.benchmark");
        assert!(nodes.iter().enumerate().all(|(at, node)| node.index as usize == at), "a node is found by its place in the list");
        assert!(nodes[..shown].iter().all(|node| node.bundle_id.is_none() && !node.invisible && !node.behind));
        let hidden = &nodes[shown..];
        assert!(hidden.iter().all(|node| node.behind && node.invisible && !node.hittable && node.bundle_id.as_deref() == Some("dev.e2e.benchmark")));
        assert_eq!(hidden.iter().filter_map(|node| node.label.as_deref()).collect::<Vec<_>>(), ["App", "backgrounds: 1", "Done"]);
        assert_eq!(hidden[0].depth, 0, "it is no part of the app in front");
    }

    #[test]
    fn going_back_aims_for_the_button_of_the_screen_in_front_and_an_alert_keeps_it_out_of_reach() {
        let back = |label: &str, frame| Element { identifier: "BackButton".into(), ..el(3, BUTTON, label, frame) };
        let bar = el(2, NAVIGATION_BAR, "", [0.0, 47.0, 390.0, 44.0]);
        let screens = [app(), vec![bar.clone(), back("Home", [0.0; 4]), bar, back("Drafts", [16.0, 47.0, 44.0, 44.0])]].concat();
        let button = back_button(&read(&screens, SCREEN, false).nodes).expect("the screen in front has one");
        assert_eq!(button.label.as_deref(), Some("Drafts"));
        let reached = |elements: &[Element]| button.find(&read(elements, SCREEN, false).nodes, None).map(|node| node.hittable);
        assert_eq!(reached(&screens), Some(true));
        let asks =
            [screens, vec![el(2, ALERT, "Discard this draft?", [50.0, 300.0, 290.0, 200.0]), el(3, BUTTON, "Keep", [60.0, 440.0, 130.0, 44.0])]].concat();
        assert_eq!(reached(&asks), Some(false));
        assert!(back_button(&read(&app(), SCREEN, false).nodes).is_none());
    }

    /// Frames of a confirmation dialog on an iPhone with iOS 26.
    #[test]
    fn a_sheet_of_actions_with_no_button_to_cancel_it_is_dismissed_beside_it() {
        let (screen, card) = ([0.0, 0.0, 402.0, 874.0], [81.0, 346.0, 240.0, 180.0]);
        let sheet = |title: &str, buttons: &[(&str, [f64; 4])]| {
            let mut elements = vec![el(0, APPLICATION, "App", screen), el(1, WINDOW, "", screen), el(2, OTHER, "", screen)];
            elements.push(Element { identifier: AROUND_POPOVER.into(), ..el(3, OTHER, "dismiss popup", screen) });
            elements.extend([el(3, POPOVER, "", card), el(4, OTHER, "", card), el(5, SHEET, title, card)]);
            elements.extend(buttons.iter().map(|(label, frame)| el(6, BUTTON, label, *frame)));
            elements
        };
        let (first, second) = ([97.0, 406.0, 208.0, 48.0], [97.0, 462.0, 208.0, 48.0]);
        let asked = sheet("Delete this draft?", &[("Delete draft", first), ("Archive", second)]);
        assert_eq!(alert_answer(&asked, AlertAction::Dismiss), Some(Ok(Answer::Around)));
        let at = answer_point(&asked, &asked, &Answer::Around).expect("the sheet is still up");
        let mut dimmed = asked.clone();
        dimmed[3].frame = Rect { x: -402.0, y: -874.0, width: 1206.0, height: 2622.0 };
        assert_eq!(answer_point(&dimmed, &dimmed, &Answer::Around), Some(at), "what dims the screen is larger than it");
        let [x, y, width, height] = card;
        assert!(!Rect { x, y, width, height }.contains(at) && at.x > 0.0 && at.x < 402.0 && at.y > 0.0 && at.y < 874.0, "{at:?}");
        assert_eq!(alert_button(&asked, AlertAction::Accept).map(|button| button.label).as_deref(), Some("Delete draft"));
        assert_eq!(answer_point(&sheet("Leave this page?", &[("Leave", first)]), &asked, &Answer::Around), None, "another one took its place");
        // One that names its way out is answered there.
        let named = sheet("Delete this draft?", &[("Delete draft", first), ("Cancel", second)]);
        assert_eq!(alert_button(&named, AlertAction::Dismiss).map(|button| button.label).as_deref(), Some("Cancel"));
        // A name that refuses is an action all the same: this one throws the changes away.
        let unsaved = sheet("Save the changes?", &[("Save", first), ("Don\u{2019}t Save", second)]);
        assert_eq!(alert_answer(&unsaved, AlertAction::Dismiss), Some(Ok(Answer::Around)));
        assert_eq!(alert_button(&unsaved, AlertAction::Accept).map(|button| button.label).as_deref(), Some("Save"));
        // A sheet that fills the width of an older iPhone has nothing around it to tap, and its last button is an action too.
        let full = [app(), vec![el(2, SHEET, "Delete this draft?", card), el(3, BUTTON, "Delete draft", first), el(3, BUTTON, "Archive", second)]].concat();
        assert_eq!(alert_answer(&full, AlertAction::Dismiss), Some(Err(NoWayOut)));
        assert_eq!(alert_button(&full, AlertAction::Accept).map(|button| button.label).as_deref(), Some("Delete draft"));
    }

    #[test]
    fn what_takes_the_place_of_a_sheet_with_no_way_out_is_not_answered_for_it() {
        let asks = |kind, title: &str, address: &str, buttons: &[&str]| {
            let mut elements = app();
            elements.push(Element { address: address.into(), ..el(2, kind, title, [8.0, 600.0, 374.0, 200.0]) });
            let row = |(at, label): (usize, &&str)| el(3, BUTTON, label, [8.0, 640.0 + 50.0 * at as f64, 374.0, 44.0]);
            elements.extend(buttons.iter().enumerate().map(row));
            elements
        };
        let search = |reads: Vec<Vec<Element>>| {
            let mut search = AlertSearch::new(AlertAction::Dismiss);
            let _ = reads.into_iter().any(|read| search.read(read));
            search.answer()
        };
        let code = |reads| search(reads).map_err(|failure| failure.code);
        let sheet = |address| asks(SHEET, "Delete this draft?", address, &["Delete draft", "Archive"]);
        let prompt = |address| asks(ALERT, "“App” Would Like to Access the Camera", address, &["Don’t Allow", "Allow"]);
        assert!(code(vec![prompt("0x2")]).is_ok(), "a prompt that was there from the start is answered");
        let gone = Err(DriverErrorCode::ElementNotFound);
        assert_eq!(code(vec![sheet("0x1"), prompt("0x2")]), gone, "a permission prompt took its place");
        assert_eq!(code(vec![sheet(""), prompt("")]), gone, "the system gave no addresses");
        assert_eq!(code(vec![sheet("0x1"), app(), prompt("0x2")]), gone, "the prompt came up after the sheet had left");
        assert_eq!(code(vec![sheet("0x1"), app()]), gone);
        let other = |address| asks(SHEET, "Leave this page?", address, &["Leave", "Cancel"]);
        assert_eq!(code(vec![sheet("0x1"), other("0x2")]), gone);
        assert_eq!(code(vec![sheet("0x1"), other("0x1")]), gone, "a view that is gone can leave its address to another");
        let same_words = asks(SHEET, "Delete this draft?", "0x2", &["Delete draft", "Archive", "Cancel"]);
        assert_eq!(code(vec![sheet("0x1"), same_words]), gone, "a second sheet that says the same");

        assert_eq!(code(vec![sheet("0x1"), sheet("0x1")]), Err(DriverErrorCode::ElementNotActionable));
        for address in ["0x1", ""] {
            let whole = asks(SHEET, "Delete this draft?", address, &["Delete draft", "Archive", "Cancel"]);
            let (answer, asked) = search(vec![sheet(address), sheet(address), whole.clone()]).expect("the sheet has come in");
            assert_eq!((answer.tap().as_str(), asked == whole), ("a tap on \"Cancel\"", true));
        }
    }

    #[test]
    fn a_bar_button_of_another_name_covers_the_one_behind_it() {
        let mut elements = app();
        elements.push(el(2, BUTTON, "Save", [16.0, 47.0, 44.0, 44.0]));
        elements.push(el(2, NAVIGATION_BAR, "", [0.0, 47.0, 390.0, 44.0]));
        elements.push(el(3, BUTTON, "Cancel", [16.0, 47.0, 44.0, 44.0]));
        let tree = read(&elements, SCREEN, false);
        let save = tree.nodes.iter().find(|node| node.label.as_deref() == Some("Save")).unwrap();
        assert!(!save.hittable, "a bar button with a different label and the same frame covers the button behind it");
    }

    #[test]
    fn a_scroller_that_does_not_clip_keeps_its_overflow_controls_hittable() {
        let mut elements = app();
        elements.push(Element { overflows: true, ..el(2, SCROLL_VIEW, "bar", [20.0, 100.0, 300.0, 60.0]) });
        elements.push(el(3, BUTTON, "inside", [30.0, 110.0, 200.0, 40.0]));
        elements.push(el(3, BUTTON, "below", [30.0, 180.0, 200.0, 40.0]));
        elements.push(el(3, BUTTON, "off-screen", [30.0, 900.0, 200.0, 40.0]));
        elements.push(el(2, SCROLL_VIEW, "clipped", [20.0, 300.0, 300.0, 60.0]));
        elements.push(el(3, BUTTON, "clipped-below", [30.0, 380.0, 200.0, 40.0]));
        let tree = read(&elements, SCREEN, false);
        assert!(node(&tree, "inside").hittable);
        assert!(node(&tree, "below").hittable);
        assert!(node(&tree, "bar").hidden_below);
        assert!(!tree.nodes.iter().any(|n| n.label.as_deref() == Some("off-screen")));
        assert!(!tree.nodes.iter().any(|n| n.label.as_deref() == Some("clipped-below")));
        assert!(node(&tree, "clipped").hidden_below);
    }

    #[test]
    fn overflow_candidates_and_proof_separate_overflow_from_clipped_content() {
        let screen = SCREEN.rect();
        let scroller = Rect { x: 20.0, y: 100.0, width: 300.0, height: 60.0 };
        let below = Rect { x: 30.0, y: 180.0, width: 200.0, height: 40.0 };
        let partial = Rect { x: 30.0, y: 150.0, width: 200.0, height: 40.0 };
        assert!(proves_overflow(scroller, below, screen, Point { x: 130.0, y: 200.0 }));
        assert!(proves_overflow(scroller, partial, screen, Point { x: 130.0, y: 170.0 }));
        assert!(!proves_overflow(scroller, partial, screen, Point { x: 50.0, y: 154.0 }), "visible point stays inside the clipping scroller");
        assert!(!proves_overflow(scroller, below, screen, Point { x: -1.0, y: -1.0 }));
        assert!(!proves_overflow(scroller, below, screen, Point { x: f64::NAN, y: 200.0 }));

        let mut elements = app();
        elements.push(el(2, COLLECTION_VIEW, "bar", [20.0, 100.0, 300.0, 60.0]));
        // What takes no tap is not asked about, wherever it is: any list has text and rows beyond its edge.
        elements.push(el(3, OTHER, "below", [30.0, 180.0, 200.0, 40.0]));
        elements.push(el(3, STATIC_TEXT, "below", [30.0, 180.0, 200.0, 40.0]));
        elements.push(el(3, CELL, "below", [30.0, 180.0, 200.0, 40.0]));
        elements.push(el(3, BUTTON, "inside", [30.0, 110.0, 200.0, 40.0]));
        elements.push(el(3, BUTTON, "straddles", [30.0, 150.0, 200.0, 40.0]));
        elements.push(el(3, BUTTON, "below", [30.0, 180.0, 200.0, 40.0]));
        elements.push(el(4, STATIC_TEXT, "below", [30.0, 180.0, 200.0, 40.0]));
        elements.push(el(3, BUTTON, "off-screen", [30.0, 900.0, 200.0, 40.0]));
        // A row of a list as large as the screen straddles both edges.
        elements.push(el(2, TABLE, "full", [0.0, 0.0, 390.0, 844.0]));
        elements.push(el(3, BUTTON, "edge-row", [0.0, 830.0, 390.0, 50.0]));
        // A named cell that reaches past its scroller does not stand in for the button that hangs out of it.
        elements.push(el(2, COLLECTION_VIEW, "cell-bar", [20.0, 240.0, 300.0, 60.0]));
        elements.push(Element { identifier: "cell-wrapper".into(), ..el(3, CELL, "", [20.0, 240.0, 300.0, 140.0]) });
        elements.push(el(4, BUTTON, "cell-below", [30.0, 320.0, 200.0, 40.0]));
        assert_eq!(overflow_candidates(&elements, screen), [(2, vec![8]), (13, vec![15])]);
    }

    #[test]
    fn overflow_candidates_caps_each_scroller_without_preallocating_the_global_budget() {
        let mut elements = app();
        for bar in 0..4 {
            let y = 100.0 + 150.0 * f64::from(bar);
            elements.push(el(2, SCROLL_VIEW, "bar", [20.0, y, 300.0, 60.0]));
            elements.extend((0..4).map(|button| el(3, BUTTON, "below", [30.0 + 50.0 * f64::from(button), y + 80.0, 40.0, 40.0])));
        }
        let expected: Vec<_> = (0..4).map(|bar| (2 + 5 * bar, (3 + 5 * bar..6 + 5 * bar).collect::<Vec<_>>())).collect();
        assert_eq!(overflow_candidates(&elements, SCREEN.rect()), expected);
    }
}
