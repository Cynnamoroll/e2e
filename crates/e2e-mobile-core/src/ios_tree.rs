//! What the elements of an iOS app mean, however they were read: through a simulator's own bridge or an XCTest runner.

use crate::types::{AlertAction, Checked, Mixed, RawNode};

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

/// The button of an alert whose label says that it accepts or dismisses it. `None` in a language not listed here, where the
/// place of a button has to tell.
pub fn alert_button(labels: &[&str], action: AlertAction) -> Option<usize> {
    // What people tap, the likeliest first.
    const ACCEPTS: [&str; 9] = ["allow while using app", "allow full access", "allow", "ok", "open", "continue", "yes", "install", "allow once"];
    const REFUSES: [&str; 11] = ["don't allow", "cancel", "not now", "no", "close", "ask app not to track", "deny", "later", "dismiss", "decline", "skip"];
    let labels: Vec<String> = labels.iter().map(|label| label.trim().replace('\u{2019}', "'").to_lowercase()).collect();
    let named = |known: &[&str]| known.iter().find_map(|known| labels.iter().position(|label| label == known));
    let refuses = |label: &String| REFUSES.contains(&label.as_str()) || label.starts_with("don't ") || label.starts_with("ask app not to");
    match action {
        // Beside a button that refuses, any other one agrees.
        AlertAction::Accept => named(&ACCEPTS).or_else(|| labels.iter().any(refuses).then(|| labels.iter().position(|label| !refuses(label))).flatten()),
        AlertAction::Dismiss => named(&REFUSES).or_else(|| labels.iter().position(refuses)),
    }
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
}
