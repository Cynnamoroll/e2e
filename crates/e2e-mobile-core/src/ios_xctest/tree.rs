//! Turns the runner's snapshot into the engine's.
//!
//! The runner reports what accessibility says and decides nothing. What a tap reaches, what the keyboard covers, and
//! what React Native means by a value are worked out here.

use crate::ios_tree::{self, Asked, ElementType, Found, Spoken, clear_part, name_held_alone, spoken, subtree_ends, toggled};
use crate::settle::in_place;
use crate::types::{CoordinateUnit, KeyboardInfo, Orientation, Outcome, Point, RawNode, RawSnapshot, Rect, ViewportSize};
use serde::Deserialize;
use serde::de::{Deserializer, Error, IgnoredAny, SeqAccess, Visitor};
use std::ops::Range;

pub const SPRINGBOARD: &str = "com.apple.springboard";
/// The identifier UIKit gives to what is around a sheet or a popover, where a tap dismisses it.
const AROUND_PRESENTED: &str = "PopoverDismissRegion";

/// What SpringBoard calls the banner of a notification.
const BANNER: &str = "NotificationShortLookView";
/// The least of the screen beside a popover that a finger finds.
const CLEAR_PART: f64 = 44.0;

/// What the runner answers to `snapshot`.
#[derive(Debug, Deserialize)]
pub struct Capture {
    pub app: String,
    /// `UIInterfaceOrientation`'s raw value, or 0 when the runner cannot read it.
    orientation: u8,
    scale: f64,
    /// The display in points, whichever way the runner itself is turned.
    screen: (f64, f64),
    truncated: bool,
    #[serde(rename = "keyboardTruncated")]
    keyboard_truncated: Option<bool>,
    nodes: Vec<Row>,
    /// The rows of the screen that a popover in front of it leaves in view. The popover takes their touches.
    #[serde(skip)]
    behind_popover: Range<usize>,
    /// The app that the session opened, read first while another one is in front of it.
    #[serde(default)]
    opened: Option<Box<Capture>>,
    /// A service that draws inside the app, such as the browser of a sign in session.
    #[serde(default)]
    over: Option<Box<Capture>>,
}

#[derive(Debug, Default)]
struct Row {
    depth: u32,
    kind: u32,
    flags: u32,
    rect: Rect,
    /// The identifier, label, value, and placeholder. Trailing empty ones are left out.
    texts: [Option<String>; 4],
}

impl<'de> Deserialize<'de> for Row {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Cells;
        impl<'de> Visitor<'de> for Cells {
            type Value = Row;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a node's row")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut cells: A) -> Result<Row, A::Error> {
                fn next<'de, T: Deserialize<'de>, A: SeqAccess<'de>>(cells: &mut A) -> Result<T, A::Error> {
                    cells.next_element()?.ok_or_else(|| A::Error::custom("a node's row is short"))
                }
                let mut row = Row { depth: next(&mut cells)?, kind: next(&mut cells)?, flags: next(&mut cells)?, ..Row::default() };
                // The runner has no number for a frame that is not finite. An empty one keeps the node, and lets no tap at it.
                let frame: [Option<f64>; 4] = [next(&mut cells)?, next(&mut cells)?, next(&mut cells)?, next(&mut cells)?];
                if let [Some(x), Some(y), Some(width), Some(height)] = frame {
                    row.rect = Rect { x, y, width, height };
                }
                for text in &mut row.texts {
                    let Some(read) = cells.next_element::<String>()? else { return Ok(row) };
                    *text = (!read.is_empty()).then_some(read);
                }
                while cells.next_element::<IgnoredAny>()?.is_some() {}
                Ok(row)
            }
        }
        deserializer.deserialize_seq(Cells)
    }
}

/// What the runner says of a node beside its type, as bits of a row's flags.
mod flag {
    pub const DISABLED: u32 = 1;
    pub const SELECTED: u32 = 2;
    pub const FOCUSED: u32 = 4;
    pub const HEADING: u32 = 8;
    pub const OVERFLOWS: u32 = 16;
    pub const LINK: u32 = 32;
    /// UIKit gives it to a text field, also a disabled one, and to a text view only while that can be edited.
    pub const TAKES_TEXT: u32 = 64;
    /// UIKit gives it to a text view, unless its app sets the traits.
    pub const TEXT_VIEW: u32 = 128;
}

/// Takes the trait of a heading or a link from what is part of one that says the same: React Native lists the words of a
/// text again under it, and all that is in a link or a heading of a web page has its trait too.
fn leave_parts(rows: &mut [Row]) {
    let label = |row: &Row| row.texts[1].clone().unwrap_or_default();
    let mut open: Vec<usize> = Vec::new();
    let mut parts: Vec<u32> = Vec::with_capacity(rows.len());
    for (at, row) in rows.iter().enumerate() {
        while open.pop_if(|last| rows[*last].depth >= row.depth).is_some() {}
        let is_part_of = |flag: &u32| open.iter().any(|holder| rows[*holder].flags & flag != 0 && label(&rows[*holder]).contains(&label(row)));
        parts.push([flag::HEADING, flag::LINK].into_iter().filter(|flag| row.flags & flag != 0).filter(is_part_of).sum());
        open.push(at);
    }
    for (row, parts) in rows.iter_mut().zip(parts) {
        row.flags &= !parts;
    }
}

/// How far the size of a scene may be from the size of the view that holds it.
const SCENE_FIT: f64 = 1.0;

/// Moves what another process draws in the app, as the share sheet is, to where it shows. The runner lists such a scene
/// from a corner of its own: the view that fills the one that holds it reads at 0, 0, and all that is in it from there.
fn place_scenes(rows: &mut [Row]) {
    // The rows around the current one, and the scenes around it with their depth and how far each is moved.
    let mut open: Vec<usize> = Vec::new();
    let mut scenes: Vec<(u32, f64, f64)> = Vec::new();
    for at in 0..rows.len() {
        let (depth, listed) = (rows[at].depth, rows[at].rect);
        while open.pop_if(|last| rows[*last].depth >= depth).is_some() {}
        while scenes.pop_if(|(scene, ..)| *scene >= depth).is_some() {}
        let (mut x, mut y) = scenes.last().map_or((0.0, 0.0), |(_, x, y)| (*x, *y));
        let fills = |holder: &Rect| {
            let same_size = (holder.width - listed.width).abs() <= SCENE_FIT && (holder.height - listed.height).abs() <= SCENE_FIT;
            !listed.is_empty() && (listed.x, listed.y) == (0.0, 0.0) && same_size && (holder.x, holder.y) != (x, y)
        };
        if let Some(holder) = open.last().map(|holder| rows[*holder].rect).filter(fills) {
            (x, y) = (holder.x, holder.y);
            scenes.push((depth, x, y));
        }
        // A row that the runner gave no frame keeps none.
        if listed != Rect::default() {
            rows[at].rect.x += x;
            rows[at].rect.y += y;
        }
        open.push(at);
    }
}

/// A popover that hides the screen it opened on from VoiceOver, as the calendar of a compact date picker does. UIKit lists
/// it alone then, with a button around it that dismisses it. A sheet has a view there that dims, and is larger than the
/// screen.
struct Popover {
    /// Where the child of its window that holds it starts.
    held: usize,
    /// What it covers of the screen.
    panel: Rect,
    /// Its window lists nothing before it.
    alone: bool,
}

impl Popover {
    fn of(rows: &[Row]) -> Option<Self> {
        let kind = |row: &Row| ElementType::from_raw(row.kind);
        let around = rows.iter().position(|row| row.texts[0].as_deref() == Some(AROUND_PRESENTED) && kind(row) == ElementType::Button)?;
        let window = rows[..around].iter().rposition(|row| kind(row) == ElementType::Window)?;
        let held = rows[..around].iter().rposition(|row| row.depth == rows[window].depth + 1).filter(|held| *held > window)?;
        // The views that hold the panel fill the screen, as the button around it does.
        let panel = rows[held..around].iter().map(|row| row.rect).find(|rect| !rect.is_empty() && *rect != rows[held].rect)?;
        Some(Self { held, panel, alone: held == window + 1 })
    }
}

/// Which rows of a screen a panel in front of it leaves in view: those with a part on the screen that it does not reach,
/// and the ones they are in. A row with nothing to see says nothing of the ones it is in.
fn in_view(rows: &[Row], screen: Rect, panel: Rect) -> Vec<bool> {
    let mut kept = vec![false; rows.len()];
    let mut open: Vec<usize> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        while open.pop_if(|last| rows[*last].depth >= row.depth).is_some() {}
        let seen = row.rect.clip(&screen);
        if !seen.is_empty() && !panel.overlaps(&seen) {
            open.iter().chain([&at]).for_each(|at| kept[*at] = true);
        }
        open.push(at);
    }
    kept
}

/// What the runner answers to `elements_at`: for each point the element that accessibility finds there, as `[type, x, y,
/// width, height, identifier, label]`, null where it finds nothing, or false where it did not answer. All of it is null
/// when the runner cannot ask.
#[derive(Debug, Deserialize)]
pub struct Hits(Option<Vec<Option<Hit>>>);

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Hit {
    Element(u32, Option<f64>, Option<f64>, Option<f64>, Option<f64>, String, String),
    /// Whether accessibility answered. The runner says so only where it did not.
    Answered(bool),
}

/// What accessibility finds at a point, which may be nothing, or no answer.
pub type Answer = Option<Option<RawNode>>;

impl Hits {
    /// The answer for each of the `asked` points, with an element as a node of a tree would read.
    pub fn into_answers(self, asked: usize) -> Vec<Answer> {
        let text = |text: String| (!text.is_empty()).then_some(text);
        let read = |hit: Option<Hit>| match hit {
            None => Some(None),
            Some(Hit::Answered(answered)) => answered.then_some(None),
            Some(Hit::Element(kind, x, y, width, height, identifier, label)) => {
                let rect = x.zip(y).zip(width.zip(height)).map(|((x, y), (width, height))| Rect { x, y, width, height }).unwrap_or_default();
                Some(Some(node(0, Row { kind, rect, texts: [text(identifier), text(label), None, None], ..Row::default() })))
            }
        };
        let mut answers: Vec<Answer> = self.0.unwrap_or_default().into_iter().map(read).collect();
        answers.resize(asked, None);
        answers
    }
}

pub fn takes_text(role: &str) -> bool {
    matches!(role, "TextField" | "SecureTextField" | "SearchField" | "TextView")
}

fn scrolls(role: &str) -> bool {
    matches!(role, "ScrollView" | "Table" | "CollectionView" | "WebView")
}

fn node(index: usize, row: Row) -> RawNode {
    let has = |flag: u32| row.flags & flag != 0;
    // A text that its app says is a link, as React Native does for a `Text` with that role. UIKit types it by what it draws.
    let kind = match ElementType::from_raw(row.kind) {
        ElementType::StaticText if has(flag::LINK) => ElementType::Link,
        kind => kind,
    };
    let role = kind.name();
    let [identifier, label, value, placeholder] = row.texts;
    let mut node = RawNode::new(index as u32, row.depth, role);
    node.rect = row.rect;
    node.enabled = !has(flag::DISABLED);
    node.selected = has(flag::SELECTED);
    node.focused = has(flag::FOCUSED);
    // A button that is a heading as well stays a button, as the header of a SwiftUI group that opens is: the role says what
    // a tap does.
    node.heading = has(flag::HEADING) && kind != ElementType::Button;
    node.scrollable = scrolls(role);
    node.overflows = node.scrollable && has(flag::OVERFLOWS);
    node.secure = role == "SecureTextField";
    node.editable = match takes_text(role) {
        true if has(flag::TAKES_TEXT) => Some(true),
        true if role == "TextView" && has(flag::TEXT_VIEW) => Some(false),
        _ => None,
    };
    match role {
        "Switch" | "Toggle" | "CheckBox" | "RadioButton" => node.checked = value.as_deref().and_then(toggled),
        role if takes_text(role) => node.hint_showing = placeholder.is_some() && (value == placeholder || value.is_none()),
        "Other" | "Button" => {
            let Spoken { role, checked } = value.as_deref().map(spoken).unwrap_or_default();
            node.role_description = role.map(Into::into);
            node.checked = checked;
        }
        _ => {}
    }
    node.identifier = identifier;
    node.label = label;
    node.placeholder = placeholder;
    node.value = value.filter(|_| !node.secure);
    node
}

/// Whether a web view shows a page, and not its scroll bars alone.
pub fn has_web_content(nodes: &[RawNode]) -> bool {
    let ends = subtree_ends(nodes);
    let page = |at: usize| nodes[at + 1..ends[at]].iter().any(|node| node.label.is_some() && scroll_bar(node).is_none());
    (0..nodes.len()).any(|at| nodes[at].role == "WebView" && page(at))
}

/// Whether an element at a place belongs to an alert or a sheet.
pub fn is_presented(nodes: &[RawNode], rect: Rect) -> bool {
    let ends = subtree_ends(nodes);
    let presented = |at: usize| matches!(nodes[at].role.as_str(), "Alert" | "Sheet") && !nodes[at].rect.is_empty();
    (0..nodes.len()).filter(|at| presented(*at)).any(|at| nodes[at..ends[at]].iter().any(|node| node.rect == rect))
}

/// The first alert on the screen.
pub fn alert(nodes: &[RawNode]) -> Option<usize> {
    nodes.iter().position(|node| node.role == "Alert" && !node.rect.is_empty())
}

/// The alert in front: an alert, or the sheet of actions that UIKit and SwiftUI ask a question with.
pub fn question(nodes: &[RawNode]) -> Option<usize> {
    nodes.iter().rposition(|node| matches!(node.role.as_str(), "Alert" | "Sheet") && !node.rect.is_empty())
}

/// A point beside the popover that holds the alert at `at`, where a tap dismisses it. iOS 26 shows a sheet of actions that way
/// on an iPhone too, and leaves out the button that cancels it. `None` for an alert that nothing dismisses but a button.
pub fn beside_popover(nodes: &[RawNode], at: usize) -> Option<Point> {
    let ends = subtree_ends(nodes);
    let popover = (0..at).rev().find(|holder| nodes[*holder].role == "Popover" && ends[*holder] > at)?;
    let depth = nodes[popover].depth;
    let siblings = nodes[..popover].iter().rev().take_while(|node| node.depth >= depth);
    let around = siblings.filter(|node| node.depth == depth).find(|node| node.identifier.as_deref() == Some(AROUND_PRESENTED))?.rect;
    clear_part(around, &[nodes[popover].rect], CLEAR_PART).map(|part| part.center())
}

impl Capture {
    /// How many characters the password field that has the focus holds, or else the one at a point: it shows a dot for each.
    /// The count alone leaves here, and never the value. The page of a sign in session is drawn by a service over the app,
    /// so its fields come first, and a field of the app under a window of the service is not the one at the point.
    pub fn secret_length(&self, point: Point) -> Option<usize> {
        fn last(rows: &[Row], is: impl Fn(&Row) -> bool) -> Option<&Row> {
            rows.iter().rfind(|row| ElementType::from_raw(row.kind) == ElementType::SecureTextField && is(row))
        }
        let service = self.over.as_deref().map_or(&[][..], |service| &service.nodes);
        let covered = service.iter().any(|row| row.depth == 1 && row.rect.contains(point));
        let (focused, here) = (|row: &Row| row.flags & 4 != 0, |row: &Row| row.rect.contains(point));
        let at_point = || last(service, here).or_else(|| last(&self.nodes, here).filter(|_| !covered));
        let field = last(service, focused).or_else(|| last(&self.nodes, focused)).or_else(at_point)?;
        let [.., value, placeholder] = &field.texts;
        Some(value.as_ref().filter(|value| Some(*value) != placeholder.as_ref()).map_or(0, |value| value.chars().count()))
    }

    /// Whether this read has a popover alone, which hides the screen it opened on from VoiceOver. One that comes with that
    /// screen hides nothing.
    pub fn has_popover_alone(&self) -> bool {
        Popover::of(&self.nodes).is_some_and(|popover| popover.alone)
    }

    /// Puts behind a popover what it leaves in view of the screen it opened on, out of a read of `everything`. That is what
    /// its window holds right before it: what is further back was behind that screen already.
    pub fn with_screen_behind_popover(mut self, everything: Capture) -> Self {
        let (Some(here), Some(there)) = (Popover::of(&self.nodes), Popover::of(&everything.nodes)) else { return self };
        let mut rows = everything.nodes;
        let top = rows[there.held].depth;
        let behind = rows[..there.held].iter().rposition(|row| row.depth <= top).filter(|behind| rows[*behind].depth == top);
        let Some(behind) = behind.filter(|_| self.nodes[here.held].depth == top) else { return self };
        let mut kept = in_view(&rows[behind..there.held], rows[0].rect, there.panel).into_iter();
        let shown: Vec<Row> = rows.drain(behind..there.held).filter(|_| kept.next() == Some(true)).collect();
        self.behind_popover = here.held..here.held + shown.len();
        self.nodes.splice(here.held..here.held, shown);
        self.truncated |= everything.truncated;
        self
    }

    /// What the app that the session opened showed behind the one in front.
    pub fn take_opened(&mut self) -> Option<Capture> {
        self.opened.take().map(|opened| *opened)
    }

    pub fn into_snapshot(mut self, capture_ms: f64) -> RawSnapshot {
        let service = self.over.take().map(|over| over.into_snapshot(0.0));
        let root = self.nodes.first().map(|row| row.rect).unwrap_or_default();
        let orientation = match self.orientation {
            1 => Orientation::Portrait,
            2 => Orientation::PortraitUpsideDown,
            3 => Orientation::LandscapeLeft,
            4 => Orientation::LandscapeRight,
            _ if root.width > root.height => Orientation::LandscapeLeft,
            _ => Orientation::Portrait,
        };
        let (mut short, mut long) = (self.screen.0.min(self.screen.1), self.screen.0.max(self.screen.1));
        // An iPhone on its side can report a display smaller than the app that fills it. A window on an iPad is never larger.
        let sideways = matches!(orientation, Orientation::LandscapeLeft | Orientation::LandscapeRight);
        if sideways && (root.x, root.y) == (0.0, 0.0) && root.width >= long && root.height >= short {
            (short, long) = (root.height, root.width);
        }
        let viewport = match orientation {
            Orientation::Portrait | Orientation::PortraitUpsideDown => ViewportSize { width: short, height: long },
            Orientation::LandscapeLeft | Orientation::LandscapeRight => ViewportSize { width: long, height: short },
        };
        if self.app == SPRINGBOARD {
            let frames = self.nodes.iter_mut().map(|row| (row.depth, &mut row.rect));
            crate::facing::face_user(frames, orientation, ViewportSize { width: short, height: long });
        }
        // UIKit makes the view that dims what is behind a sheet three times as wide and as tall as the screen. All of it that
        // is there to see or to tap is on the screen.
        let screen = viewport.rect();
        let around = self.nodes.iter_mut().filter(|row| row.texts[0].as_deref() == Some(AROUND_PRESENTED));
        around.for_each(|row| row.rect = row.rect.clip(&screen));
        place_scenes(&mut self.nodes);
        leave_parts(&mut self.nodes);
        let mut nodes: Vec<RawNode> = self.nodes.into_iter().enumerate().map(|(index, row)| node(index, row)).collect();
        let ends = subtree_ends(&nodes);
        type_menu_buttons(&mut nodes, &ends);
        name_held_alone(&mut nodes, &ends);
        leave_page_fields(&mut nodes, &ends);
        let keyboard = mark_keyboard(&mut nodes, &ends, viewport, self.keyboard_truncated.unwrap_or(self.truncated));
        mark_hidden(&mut nodes, &ends);
        mark_hittable(&mut nodes, &ends, viewport, keyboard, &self.behind_popover);
        mark_invisible(&mut nodes, viewport);
        let app = RawSnapshot {
            app_name: nodes.first().and_then(|root| root.label.clone()),
            app_bundle_id: (!self.app.is_empty()).then_some(self.app),
            nodes,
            hidden_secure: None,
            viewport,
            scale: self.scale,
            unit: CoordinateUnit::Pt,
            orientation,
            keyboard,
            truncated: self.truncated,
            warnings: Vec::new(),
            capture_ms,
        };
        match service {
            Some(service) => under_service(app, service),
            None => app,
        }
    }
}

/// Types the button of a SwiftUI menu as the pop-up button it is, which iOS 27 types as any other button. It is the button
/// around the one that opens the menu and has no name, and that one alone is in it.
fn type_menu_buttons(nodes: &mut [RawNode], ends: &[usize]) {
    for at in 0..nodes.len().saturating_sub(1) {
        let inside = &nodes[at + 1];
        let opens = inside.role == "Button" && inside.identifier.is_none() && inside.label.is_none() && ends[at + 1] == ends[at];
        if opens && nodes[at].role == "Button" {
            nodes[at].role = ElementType::PopUpButton.name().into();
        }
    }
}

/// Says nothing of whether a field of a web page takes text: WebKit gives it the trait whether it is read-only or not.
fn leave_page_fields(nodes: &mut [RawNode], ends: &[usize]) {
    for page in 0..nodes.len() {
        if nodes[page].role == "WebView" {
            nodes[page + 1..ends[page]].iter_mut().for_each(|node| node.editable = None);
        }
    }
}

/// Finds the keyboard, its suggestion bar included, and marks its nodes.
fn mark_keyboard(nodes: &mut [RawNode], ends: &[usize], viewport: ViewportSize, keyboard_truncated: bool) -> KeyboardInfo {
    let screen = viewport.rect();
    let mut frame: Option<Rect> = None;
    let mut keys = false;
    let mut at = 0;
    while at < nodes.len() {
        let keyboard = nodes[at].role == "Keyboard";
        if !keyboard && nodes[at].identifier.as_deref() != Some("SystemInputAssistantView") {
            at += 1;
            continue;
        }
        let end = ends[at];
        let shown = nodes[at].rect.clip(&screen);
        if !shown.is_empty() {
            keys |= keyboard;
            frame = Some(frame.map_or(shown, |frame| frame.union(&shown)));
        }
        nodes[at..end].iter_mut().for_each(|node| node.on_keyboard = true);
        if let Some(frame) = frame.as_mut().filter(|_| keyboard && !shown.is_empty()) {
            // The keys that switch the keyboard and dictate are under it, and beside it in its window.
            let window = (0..at).rfind(|&window| nodes[window].role == "Window" && ends[window] > at).map_or(at..at, |window| window + 1..ends[window]);
            for node in &mut nodes[window] {
                let within_keyboard_width = node.rect.x < shown.x + shown.width && node.rect.x + node.rect.width > shown.x;
                if matches!(node.role.as_str(), "Button" | "Key")
                    && node.rect.height < screen.height * 0.4
                    && node.rect.center().y >= shown.y + shown.height
                    && node.rect.overlaps(&screen)
                    && within_keyboard_width
                {
                    node.on_keyboard = true;
                    if shown.width >= screen.width * 0.95 {
                        *frame = frame.union(&node.rect.clip(&screen));
                    }
                }
            }
        }
        at = end;
    }
    match frame {
        // With a hardware keyboard attached, the suggestion bar alone is no keyboard.
        Some(frame) if keys => KeyboardInfo::Visible { frame },
        _ if keyboard_truncated => KeyboardInfo::Unknown,
        _ => KeyboardInfo::Absent,
    }
}

/// Says which vertical scrollers have content above or below, from where their children are and from the scroll bar.
fn mark_hidden(nodes: &mut [RawNode], ends: &[usize]) {
    for at in 0..nodes.len() {
        if !nodes[at].scrollable || nodes[at].rect.is_empty() {
            continue;
        }
        let frame = nodes[at].rect;
        let (top, bottom) = (frame.y, frame.y + frame.height);
        let (mut above, mut below) = (false, false);
        for child in &nodes[at + 1..ends[at]] {
            let rect = child.rect;
            if rect.is_empty() || child.on_keyboard {
                continue;
            }
            if let Some(bar) = scroll_bar(child) {
                if bar.vertical && bar.pages > 1 {
                    above |= bar.position > 0.0;
                    below |= bar.position < 100.0;
                }
            } else if rect.x < frame.x + frame.width && rect.x + rect.width > frame.x {
                above |= rect.y + rect.height <= top;
                below |= rect.y >= bottom;
            }
        }
        (nodes[at].hidden_above, nodes[at].hidden_below) = (above, below);
    }
}

struct ScrollBar {
    vertical: bool,
    /// How far along it is, in percent.
    position: f64,
    pages: u32,
}

/// Reads a scroll bar. It names itself in the user's language (`Vertical scroll bar, 2 pages`), so its shape, its number of
/// pages, and its value say what it is.
fn scroll_bar(node: &RawNode) -> Option<ScrollBar> {
    let Rect { width, height, .. } = node.rect;
    if !matches!(node.role.as_str(), "Other" | "ScrollBar") || width.min(height) > 40.0 {
        return None;
    }
    let position = node.value.as_deref()?.strip_suffix('%')?.trim_end().parse().ok()?;
    let pages: String = node.label.as_deref()?.chars().skip_while(|char| !char.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    Some(ScrollBar { vertical: height > width, position, pages: pages.parse().ok()? })
}

/// Marks what a tap reaches, at its center or on the part of it that shows.
fn mark_hittable(nodes: &mut [RawNode], ends: &[usize], viewport: ViewportSize, keyboard: KeyboardInfo, behind_popover: &Range<usize>) {
    let alert = alert(nodes).map(|at| at..ends[at]);
    let bars: Vec<Bar> = (0..nodes.len()).filter_map(|at| Bar::at(nodes, ends, at, viewport)).collect();
    // The scrollers around the current node.
    let mut around: Vec<Scroller> = Vec::new();
    for (at, node) in nodes.iter_mut().enumerate() {
        while around.last().is_some_and(|(outer, ..)| *outer >= node.depth) {
            around.pop();
        }
        let shown = shown_part(node.rect, viewport, &around);
        let tap = shown.map_or(node.rect.center(), |shown| shown.center());
        let under = is_under(node, at, !around.is_empty(), tap, keyboard, &bars);
        let behind_alert = alert.as_ref().is_some_and(|alert| !alert.contains(&at));
        node.hittable = node.enabled && shown.is_some() && !under && !behind_alert && !behind_popover.contains(&at);
        if node.scrollable && !node.rect.is_empty() {
            around.push((node.depth, node.rect, !node.overflows));
        }
    }
}

/// A scroller around a node: its depth, its frame, and whether it clips to its bounds.
type Scroller = (u32, Rect, bool);

/// What a tap aims at the middle of: the node, or the part of it that shows when the edge of the screen or of a scroller
/// around it cuts its center off. Nothing when too little of it shows.
fn shown_part(rect: Rect, viewport: ViewportSize, around: &[Scroller]) -> Option<Rect> {
    let clip = shown_through(viewport, around);
    if rect.is_empty() || clip.contains(rect.center()) {
        return Some(rect).filter(|rect| !rect.is_empty());
    }
    Some(clip.clip(&rect)).filter(|shown| shown.width >= ios_tree::CLEAR_PART && shown.height >= ios_tree::CLEAR_PART)
}

/// The part of the screen that shows what is in the scrollers `around` it: what none of those that clip cuts off.
fn shown_through(viewport: ViewportSize, around: &[Scroller]) -> Rect {
    around.iter().filter(|(.., clips)| *clips).fold(viewport.rect(), |clip, (_, frame, _)| clip.clip(frame))
}

/// Whether the keyboard takes a tap at `tap` that is meant for the node at `at`, or a bar that the node slides under in
/// its scroller does.
fn is_under(node: &RawNode, at: usize, in_scroller: bool, tap: Point, keyboard: KeyboardInfo, bars: &[Bar]) -> bool {
    let under_keyboard = matches!(keyboard, KeyboardInfo::Visible { frame } if !node.on_keyboard && frame.contains(tap));
    under_keyboard || in_scroller && bars.iter().any(|bar| bar.covers(at, tap))
}

/// The scrollers around the node at `at`.
fn scrollers_around(nodes: &[RawNode], at: usize) -> Vec<Scroller> {
    let mut around: Vec<Scroller> = Vec::new();
    for node in &nodes[..at] {
        while around.last().is_some_and(|(outer, ..)| *outer >= node.depth) {
            around.pop();
        }
        if node.scrollable && !node.rect.is_empty() {
            around.push((node.depth, node.rect, !node.overflows));
        }
    }
    around.retain(|(outer, ..)| *outer < nodes[at].depth);
    around
}

/// The part of the node at `at` that the screen and the scrollers around it show, which is empty when they show none of
/// it.
pub fn shown_rect(nodes: &[RawNode], at: usize, viewport: ViewportSize) -> Rect {
    shown_through(viewport, &scrollers_around(nodes, at)).clip(&nodes[at].rect)
}

/// Where a tap on the node at `at` goes, which is where `mark_hittable` found that one reaches it.
pub fn tap_point(nodes: &[RawNode], at: usize, viewport: ViewportSize) -> Point {
    shown_part(nodes[at].rect, viewport, &scrollers_around(nodes, at)).unwrap_or(nodes[at].rect).center()
}

/// Whether a tap at `point` goes to the node at `at` of a screen, by what `mark_hittable` goes by at the point it marks:
/// the screen and the scrollers that cut the node off, the keyboard, and a bar over its scroller. What it marked holds for
/// that point, and a node that never stops is touched ahead of it.
pub fn takes_tap_at(screen: &RawSnapshot, at: usize, point: Point) -> bool {
    let nodes = &screen.nodes;
    let ends = subtree_ends(nodes);
    let bars: Vec<Bar> = (0..nodes.len()).filter_map(|bar| Bar::at(nodes, &ends, bar, screen.viewport)).collect();
    let around = scrollers_around(nodes, at);
    shown_through(screen.viewport, &around).contains(point) && !is_under(&nodes[at], at, !around.is_empty(), point, screen.keyboard, &bars)
}

/// Whether a node has a name, or takes a tap itself: one that accessibility can be asked about, unlike a view that only
/// holds others, which the runner lists and accessibility does not find.
fn is_named(node: &RawNode) -> bool {
    node.label.is_some() || takes_text(&node.role) || matches!(node.role.as_str(), "Button" | "Link" | "Switch" | "Toggle" | "CheckBox" | "RadioButton")
}

/// Whether a node of the tree is an element that was read alone.
fn is_same(node: &RawNode, hit: &RawNode) -> bool {
    node.role == hit.role && node.identifier == hit.identifier && node.label == hit.label && in_place(&node.rect, &hit.rect)
}

fn found(nodes: &[RawNode], ends: &[usize], at: usize, hit: Option<&RawNode>) -> Found {
    // Nothing is found where a view that is no element lies over the node, as the bar that SwiftUI pins over a list.
    let Some(hit) = hit else { return Found::Other };
    let mut places: Vec<usize> = (0..nodes.len()).filter(|place| is_same(&nodes[*place], hit)).collect();
    if places.is_empty() && hit.role == "StaticText" {
        // The runner lists a button without the text in it, and that text is what accessibility finds on the button.
        let holds = |node: &&RawNode| {
            let names = hit.label.as_ref().zip(node.label.as_ref()).is_some_and(|(text, label)| label.contains(text.as_str()));
            names && in_place(&node.rect.clip(&hit.rect), &hit.rect)
        };
        let innermost = nodes.iter().filter(holds).min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()));
        places.extend(innermost.map(|node| node.index as usize));
    }
    if places.iter().any(|place| (at..ends[at]).contains(place)) {
        return Found::Own;
    }
    let node = &nodes[at];
    // A text is found for each link in it, and is listed beside them.
    let reads_out = |holder: &RawNode| {
        let names = node.label.as_ref().zip(holder.label.as_ref()).is_some_and(|(label, whole)| whole.contains(label.as_str()));
        names && in_place(&holder.rect.clip(&node.rect), &node.rect)
    };
    let holds = |place: &usize| (*place < at && ends[*place] > at) || reads_out(&nodes[*place]);
    if places.is_empty() || places.iter().any(holds) { Found::Around } else { Found::Other }
}

/// Where a tap reaches a node that reads as clear, by what accessibility finds on it: see `ios_tree::reached`. `hit` asks
/// the runner about points, and has an answer for each. A page is left as it is: WebKit places its elements by
/// rules of its own. So is a node of another app, such as a banner or the browser that a service draws inside the app:
/// what is found there is compared with the tree of the app in front.
///
/// A view without a name is no element, and accessibility finds what it is in, so it is left as it is too. Unless it was
/// looked for in an element, the one at `holder`, as the box of a checkbox is: a tap on it is for that element, and reaches
/// it where that element is found.
pub fn reached<Hit>(nodes: &[RawNode], at: usize, holder: Option<usize>, tap: Point, viewport: ViewportSize, hit: Hit) -> Outcome<Option<Point>>
where
    Hit: FnMut(&[Point]) -> Outcome<Vec<Answer>>,
{
    let node = &nodes[at];
    let ends = subtree_ends(nodes);
    let in_page = nodes[..at].iter().zip(&ends).any(|(holder, end)| *end > at && holder.role == "WebView");
    let asked = if is_named(node) { Some(at) } else { holder.filter(|holder| is_named(&nodes[*holder])) };
    let Some(asked) = asked.filter(|_| !(node.on_keyboard || in_page || node.bundle_id.is_some())) else { return Ok(Some(tap)) };
    ios_tree::reached(viewport.rect().clip(&node.rect), tap, &mut Asking { nodes, ends, at: asked, hit })
}

/// Asks the runner about the node at `at`.
struct Asking<'a, Hit> {
    nodes: &'a [RawNode],
    ends: Vec<usize>,
    at: usize,
    hit: Hit,
}

impl<Hit: FnMut(&[Point]) -> Outcome<Vec<Answer>>> Asked for Asking<'_, Hit> {
    fn find(&mut self, points: &[Point]) -> Outcome<Vec<Found>> {
        let answers = (self.hit)(points)?;
        let read = |answer: &Answer| answer.as_ref().map_or(Found::Unread, |hit| found(self.nodes, &self.ends, self.at, hit.as_ref()));
        Ok(answers.iter().map(read).collect())
    }

    /// A part of the scroller that accessibility finds where the node is too says that it is the one in front.
    fn scroller_in_front(&mut self, tap: Point) -> Outcome<Option<Rect>> {
        let Self { nodes, ends, at, hit } = self;
        let frame = nodes[*at].rect;
        for (place, scroller) in nodes.iter().enumerate() {
            let is_apart = !(place..ends[place]).contains(at) && !(*at..ends[*at]).contains(&place);
            if !(is_apart && scroller.scrollable && scroller.rect.contains(tap)) {
                continue;
            }
            let tells =
                |part: &&RawNode| !part.rect.is_empty() && is_named(part) && frame.contains(part.rect.center()) && scroller.rect.contains(part.rect.center());
            let Some(part) = nodes[place + 1..ends[place]].iter().find(tells) else { continue };
            let found = hit(&[part.rect.center()])?.into_iter().next().flatten().flatten();
            if found.is_some_and(|found| nodes[place..ends[place]].iter().any(|part| is_same(part, &found))) {
                return Ok(Some(scroller.rect));
            }
        }
        Ok(None)
    }
}

/// How many nodes outside a view they are in are asked about in one read. Each costs some 8 ms in every read, so there is
/// a limit. The rest stay as they were read, which is visible, and the order of the tree decides which they are. So the
/// limit is well above the four that the fullest screen of the benchmark has.
const MAX_OUTSIDE_PROBES: usize = 16;

/// The nodes with a name that lie wholly outside a view they are in, on the screen. UIKit lists such a node the same
/// whether that view cuts it off or lets it show, and only what accessibility finds where it lies tells the two apart.
///
/// A node of a page is left out, as it is where a tap asks: see `reached`. A page has many that lie outside what holds
/// them, and they would take every turn there is.
pub fn outside_candidates(nodes: &[RawNode], viewport: ViewportSize) -> Vec<usize> {
    let screen = viewport.rect();
    let mut open: Vec<usize> = Vec::new();
    let mut candidates = Vec::new();
    for (at, node) in nodes.iter().enumerate() {
        while open.pop_if(|last| nodes[*last].depth >= node.depth).is_some() {}
        let is_outside = |holder: &usize| !nodes[*holder].rect.is_empty() && !nodes[*holder].rect.overlaps(&node.rect);
        let in_page = open.iter().any(|holder| nodes[*holder].role == "WebView");
        let asked = is_named(node) && !in_page && !node.invisible && !node.on_keyboard && node.bundle_id.is_none() && screen.contains(node.rect.center());
        if asked && open.iter().any(is_outside) && candidates.len() < MAX_OUTSIDE_PROBES {
            candidates.push(at);
        }
        open.push(at);
    }
    candidates
}

/// Takes off the screen each of `candidates` where accessibility finds something else, and not what the node is in: a view
/// cuts it off whole, so nothing of it shows though its frame is on the screen.
///
/// What is in such a node goes with it, since nothing of it was asked about. A node in it that was asked about tells of
/// its own place, and the middle of the node around it tells nothing of that place: a badge may lie there, over a menu
/// that shows. So one that is found where it lies is put back as it was read, with what is in it, and each node around it
/// shows again, as one does that still shows a child. A node that something else was found on takes no tap for that.
pub fn hide_cut_off(nodes: &mut [RawNode], candidates: &[usize], hits: &[Option<RawNode>]) {
    let ends = subtree_ends(nodes);
    let read: Vec<(bool, bool)> = nodes.iter().map(|node| (node.invisible, node.hittable)).collect();
    // A node comes after each node around it, so what was found on it is the last word on it.
    for (at, hit) in candidates.iter().zip(hits) {
        let Some(hit) = hit else { continue };
        match found(nodes, &ends, *at, Some(hit)) {
            Found::Other => nodes[*at..ends[*at]].iter_mut().for_each(|node| (node.invisible, node.hittable) = (true, false)),
            Found::Own => {
                for place in *at..ends[*at] {
                    (nodes[place].invisible, nodes[place].hittable) = read[place];
                }
                for around in (0..*at).filter(|around| ends[*around] > *at) {
                    nodes[around].invisible = read[around].0;
                }
            }
            Found::Around | Found::Unread => {}
        }
    }
}

/// Marks what is wholly scrolled away or off the screen, since iOS does not say so. What still shows a child is not.
fn mark_invisible(nodes: &mut [RawNode], viewport: ViewportSize) {
    let screen = viewport.rect();
    // The scrollers around the current node, with their depth and the part of them that shows.
    let mut around: Vec<(u32, Rect)> = Vec::new();
    let mut parents: Vec<usize> = Vec::new();
    for at in 0..nodes.len() {
        let depth = nodes[at].depth;
        while around.last().is_some_and(|(outer, _)| *outer >= depth) {
            around.pop();
        }
        while parents.last().is_some_and(|parent| nodes[*parent].depth >= depth) {
            parents.pop();
        }
        let part = nodes[at].rect.clip(around.last().map_or(&screen, |(_, part)| part));
        let empty = nodes[at].rect.is_empty();
        nodes[at].invisible = !empty && part.is_empty();
        if !empty && !part.is_empty() {
            for parent in parents.iter().rev() {
                nodes[*parent].invisible = false;
            }
        }
        if nodes[at].scrollable && !nodes[at].overflows && !empty {
            around.push((depth, part));
        }
        parents.push(at);
    }
}

/// A bar along an edge of the screen, which the content of a scroller slides under.
struct Bar {
    /// The bar and what is in it.
    nodes: Range<usize>,
    /// The content the bar belongs to: the largest container around it inside its window. A sheet over that content has a
    /// branch of its own, which the bar does not cover.
    over: Range<usize>,
    rect: Rect,
}

impl Bar {
    fn at(nodes: &[RawNode], ends: &[usize], at: usize, viewport: ViewportSize) -> Option<Self> {
        let bar = &nodes[at];
        // A toolbar can span the screen and hold nothing but its buttons.
        if !matches!(bar.role.as_str(), "NavigationBar" | "TabBar" | "Toolbar") || bar.rect.height >= viewport.height / 4.0 {
            return None;
        }
        let mut depth = bar.depth;
        let mut owner = None;
        for (position, node) in nodes[..at].iter().enumerate().rev() {
            if node.depth >= depth {
                continue;
            }
            if matches!(node.role.as_str(), "Window" | "Application") {
                break;
            }
            depth = node.depth;
            owner = Some(position);
        }
        let owner = owner?;
        Some(Self { nodes: at..ends[at], over: owner..ends[owner], rect: bar.rect })
    }

    fn covers(&self, at: usize, center: Point) -> bool {
        self.over.contains(&at) && !self.nodes.contains(&at) && self.rect.contains(center)
    }
}

/// Puts a system alert, which SpringBoard draws, over the app it covers. Without an app, the alert is the whole tree.
pub fn over(app: Option<RawSnapshot>, mut system: RawSnapshot, alert: usize) -> RawSnapshot {
    let end = subtree_ends(&system.nodes)[alert];
    let truncated = system.truncated;
    let shift = system.nodes[alert].depth.saturating_sub(1);
    let mut shown: Vec<RawNode> = system.nodes.drain(alert..end).collect();
    for node in &mut shown {
        node.depth -= shift.min(node.depth);
        node.bundle_id = Some(SPRINGBOARD.into());
    }
    let mut under = app.unwrap_or_else(|| {
        system.nodes.truncate(1);
        system
    });
    under.truncated |= truncated;
    under.nodes.iter_mut().for_each(|node| node.hittable = false);
    under.nodes.append(&mut shown);
    number(&mut under.nodes);
    under
}

/// Puts what a service draws inside an app after the app's own elements. The app lists nothing of it, and no touch reaches
/// what is under a window of the service.
fn under_service(mut app: RawSnapshot, mut service: RawSnapshot) -> RawSnapshot {
    let owner = service.app_bundle_id.take();
    let windows: Vec<Rect> = service.nodes.iter().filter(|node| node.depth == 1 && !node.rect.is_empty()).map(|node| node.rect).collect();
    leave_under(&mut app.nodes, app.viewport, |tap| windows.iter().any(|window| window.contains(tap)));
    app.nodes.extend(service.nodes.into_iter().skip(1).map(|node| RawNode { bundle_id: owner.clone(), ..node }));
    number(&mut app.nodes);
    app.truncated |= service.truncated;
    if matches!(service.keyboard, KeyboardInfo::Visible { .. }) {
        app.keyboard = service.keyboard;
    }
    app
}

/// The banner of a notification among the nodes of SpringBoard, which draws it over the app in front. SpringBoard lists a
/// banner, and the platter in it, more than once.
pub fn banner(home: &[RawNode]) -> Option<Vec<RawNode>> {
    let at = home.iter().rposition(|node| node.identifier.as_deref() == Some(BANNER) && !node.rect.is_empty())?;
    let (end, shift) = (subtree_ends(home)[at], home[at].depth.saturating_sub(1));
    let mut banner: Vec<RawNode> = Vec::new();
    let mut repeated: Option<u32> = None;
    for node in &home[at..end] {
        let depth = node.depth - shift;
        if repeated.is_some_and(|holder| depth > holder) {
            continue;
        }
        let is_same = |kept: &RawNode| {
            (kept.depth, &kept.role, &kept.identifier, &kept.label, kept.rect) == (depth, &node.role, &node.identifier, &node.label, node.rect)
        };
        repeated = (node.identifier.is_some() && banner.iter().any(is_same)).then_some(depth);
        if repeated.is_none() {
            banner.push(RawNode { depth, bundle_id: Some(SPRINGBOARD.into()), hittable: !node.rect.is_empty(), invisible: false, ..node.clone() });
        }
    }
    Some(banner)
}

/// Whether a point is on the banner of a notification. Over an app its elements name SpringBoard, and on the home screen
/// they are of the app in front, which is SpringBoard then.
pub fn is_on_banner(screen: &RawSnapshot, point: Point) -> bool {
    let home = screen.app_bundle_id.as_deref() == Some(SPRINGBOARD);
    let drawn_by_system = |node: &RawNode| node.bundle_id.as_deref().map_or(home, |owner| owner == SPRINGBOARD);
    screen.nodes.iter().any(|node| node.identifier.as_deref() == Some(BANNER) && drawn_by_system(node) && node.rect.contains(point))
}

/// Lists a banner in the window of the app that it is drawn over. It takes the touches where it is.
pub fn under_banner(nodes: &mut Vec<RawNode>, viewport: ViewportSize, mut banner: Vec<RawNode>) {
    let Some(rect) = banner.first().map(|node| node.rect) else { return };
    leave_under(nodes, viewport, |tap| rect.contains(tap));
    nodes.append(&mut banner);
    number(nodes);
}

/// Takes the tap from each node that reads as clear where `covers` says something of another process is drawn. That is
/// asked of the point that a tap goes to, which is not the middle of a node that an edge cuts off: its middle can lie
/// outside the screen and what shows of it under the cover.
fn leave_under(nodes: &mut [RawNode], viewport: ViewportSize, covers: impl Fn(Point) -> bool) {
    for at in 0..nodes.len() {
        nodes[at].hittable = nodes[at].hittable && !covers(tap_point(nodes, at, viewport));
    }
}

/// Leaves out what only holds text or layout. The nodes that stay close up, so each is under the nearest one that also stayed.
pub fn keep_interactive(nodes: &mut Vec<RawNode>) {
    let mut kept: Vec<RawNode> = Vec::new();
    // The depths, before and after, of the kept nodes around the current one.
    let mut around: Vec<(u32, u32)> = Vec::new();
    for at in 0..nodes.len() {
        let leaf = nodes.get(at + 1).is_none_or(|next| next.depth <= nodes[at].depth);
        if at > 0 && !is_interactive(&nodes[at], leaf) {
            continue;
        }
        let mut node = nodes[at].clone();
        while around.last().is_some_and(|(before, _)| *before >= node.depth) {
            around.pop();
        }
        let depth = around.last().map_or(0, |(_, after)| after + 1);
        around.push((node.depth, depth));
        node.depth = depth;
        kept.push(node);
    }
    number(&mut kept);
    *nodes = kept;
}

fn is_interactive(node: &RawNode, leaf: bool) -> bool {
    match node.role.as_str() {
        "StaticText" | "Image" | "Window" | "Group" | "NavigationBar" | "TabBar" | "Toolbar" | "StatusBar" | "ScrollBar" | "ActivityIndicator"
        | "ProgressIndicator" | "PageIndicator" | "LayoutArea" | "LayoutItem" | "Any" | "Table" | "CollectionView" | "ScrollView" => {
            node.scrollable && (node.hidden_above || node.hidden_below)
        }
        // An app's own control: accessibility hides what is inside it, and keeps its label.
        "Other" => node.role_description.is_some() || node.checked.is_some() || leaf && node.label.is_some() && scroll_bar(node).is_none(),
        _ => true,
    }
}

fn number(nodes: &mut [RawNode]) {
    for (index, node) in nodes.iter_mut().enumerate() {
        node.index = index as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Checked, Mixed};
    use serde_json::{Value, json};

    fn snapshot(orientation: u8, rows: Value) -> RawSnapshot {
        let capture =
            json!({ "app": "com.example.shop", "orientation": orientation, "scale": 3.0, "screen": [400.0, 800.0], "truncated": false, "nodes": rows });
        serde_json::from_value::<Capture>(capture).unwrap().into_snapshot(1.0)
    }

    /// The labels of what a tap reaches.
    fn hittable(snapshot: &RawSnapshot) -> Vec<&str> {
        snapshot.nodes.iter().filter(|node| node.hittable).filter_map(|node| node.label.as_deref()).collect()
    }

    #[test]
    fn a_row_becomes_a_node_and_its_missing_texts_stay_missing() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800, "", "Shop"],
                [1, 9, 3, 10, 20, 100, 40, "buy"],
                [1, 48, 8, 0, 0, 1, 1, "", "Title", "", "", "later"],
                [1, 999, 0, 0, 0, 0, 0]
            ]),
        );
        assert_eq!((read.app_name.as_deref(), read.app_bundle_id.as_deref()), (Some("Shop"), Some("com.example.shop")));
        let button = &read.nodes[1];
        assert_eq!((button.role.as_str(), button.identifier.as_deref(), button.label.as_deref(), button.index), ("Button", Some("buy"), None, 1));
        assert!(!button.enabled && button.selected && !button.hittable);
        assert!(read.nodes[2].heading);
        assert_eq!(read.nodes[3].role, "Other");
        assert!(serde_json::from_value::<Row>(json!([1, 9, 0, 10])).is_err());
    }

    /// Rows of a React Native `Text` with a role on an iPhone 16 with iOS 27.3: the words are listed again under it.
    #[test]
    fn a_text_that_is_a_heading_or_a_link_is_one_and_the_words_under_it_are_not_another() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800, "", "Shop"],
                [1, 48, 8, 12, 262, 378, 18, "heading-main", "Invoices"],
                [2, 48, 8, 12, 262, 378, 18, "", "Invoices"],
                [1, 48, 32, 129, 301, 75, 18, "link-out", "Billing help"],
                [2, 48, 32, 129, 301, 75, 18, "", "Billing help"],
                [1, 48, 0, 12, 400, 300, 48, "terms", "Read the Terms of Service."],
                [2, 42, 32, 100, 400, 75, 24, "", "Terms of Service"],
                [1, 1, 8, 12, 500, 300, 48, "", "Plans"],
                [2, 48, 8, 12, 500, 300, 20, "", "Monthly"],
                [1, 9, 8, 16, 600, 370, 52, "advanced-group", "Advanced"]
            ]),
        );
        let roles: Vec<_> = read.nodes.iter().skip(1).map(|node| (node.role.as_str(), node.heading)).collect();
        let (text, link) = (("StaticText", false), ("Link", false));
        assert_eq!(roles, [("StaticText", true), text, link, text, text, link, ("Other", true), ("StaticText", true), ("Button", false)]);
    }

    /// As an iPhone 16 with iOS 27.3 reports the dimmed part around a UIKit page sheet: one screen further out on every side.
    #[test]
    fn the_view_that_dims_what_is_behind_a_sheet_reaches_no_further_than_the_screen() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800, "", "Shop"],
                [1, 1, 0, -400, -800, 1200, 2400, "PopoverDismissRegion"],
                [1, 1, 0, 0, 400, 400, 400, "", "sheet"],
                [2, 9, 0, 20, 500, 300, 40, "", "Close"]
            ]),
        );
        assert_eq!(read.nodes[1].rect, Rect { x: 0.0, y: 0.0, width: 400.0, height: 800.0 });
        assert_eq!(read.nodes[3].rect, Rect { x: 20.0, y: 500.0, width: 300.0, height: 40.0 });
    }

    /// As an iPhone 16 with iOS 27.3 lists the share sheet: all that is in it from the corner of the sheet, which is at 9, 465.
    #[test]
    fn what_another_process_draws_in_the_app_is_placed_where_it_shows() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 393, 852, "", "Shop"],
                [1, 4, 0, 0, 0, 393, 852],
                [2, 1, 0, 0, 0, 393, 852],
                [3, 1, 0, 0, 0, 393, 852, "PopoverDismissRegion", "dismiss popup"],
                [3, 18, 0, 9, 465, 375, 378],
                [4, 1, 0, 9, 465, 375, 378, "ShareSheet.RemoteContainerView"],
                [5, 1, 0, 0, 0, 375, 378],
                [6, 1, 0, 0, 0, 375, 378],
                [7, 1, 0, 105, 48, 245, 20, "LP.CaptionBar.BottomCaption", "Benchmark share text"],
                [7, 75, 0, 18, 244, 82, 134, "actionGroupCell", "Copy"],
                [8, 43, 0, 0, 0, 0, 0],
                [3, 1, 0, 0, 0, 200, 100, "", "In a corner of the screen"]
            ]),
        );
        let placed: Vec<_> = read.nodes[5..].iter().map(|node| (node.rect.x, node.rect.y)).collect();
        assert_eq!(placed, [(9.0, 465.0), (9.0, 465.0), (9.0, 465.0), (114.0, 513.0), (27.0, 709.0), (0.0, 0.0), (0.0, 0.0)]);
        assert_eq!(outside_candidates(&read.nodes, read.viewport), [] as [usize; 0], "nothing in the sheet lies outside it");
    }

    /// A closed section keeps its rows, and each of them is asked about, not the first few in the tree.
    #[test]
    fn every_row_outside_the_view_that_holds_it_is_asked_about() {
        let mut rows = vec![json!([0, 2, 0, 0, 0, 400, 800, "", "Shop"]), json!([1, 1, 0, 0, 100, 400, 1])];
        rows.extend((0..6).map(|row| json!([2, 9, 0, 0, 110 + 50 * row, 400, 44, "", format!("row {row}")])));
        let read = snapshot(1, Value::Array(rows));
        assert_eq!(outside_candidates(&read.nodes, read.viewport), [2, 3, 4, 5, 6, 7]);
        // WebKit places the elements of a page by rules of its own, and what is found where one lies is not held against it.
        let page = json!([[0, 2, 0, 0, 0, 400, 800, "", "Shop"], [1, 58, 0, 0, 0, 400, 800], [2, 1, 0, 0, 100, 400, 1], [3, 9, 0, 0, 110, 400, 44, "", "row"]]);
        let read = snapshot(1, page);
        assert_eq!(outside_candidates(&read.nodes, read.viewport), [] as [usize; 0], "no node of a page is asked about");
    }

    /// As an iPhone 16 with iOS 27.3 lists the calendar of a compact date picker: alone, and in a read of everything after
    /// the screen it opened on, which comes after a view of the window that holds none of the app.
    #[test]
    fn a_popover_leaves_the_rest_of_the_screen_to_read_and_takes_its_touches() {
        let capture = |rows: &[&[Value]]| {
            let nodes = [&[json!([0, 2, 0, 0, 0, 400, 800, "", "Shop"]), json!([1, 4, 0, 0, 0, 400, 800])], rows.concat().as_slice()].concat();
            let read = json!({ "app": "com.example.shop", "orientation": 1, "scale": 3.0, "screen": [400.0, 800.0], "truncated": false, "nodes": nodes });
            serde_json::from_value::<Capture>(read).unwrap()
        };
        let screen = [
            json!([2, 1, 0, 0, 0, 400, 800]),
            json!([3, 9, 0, 20, 40, 100, 40, "", "Back"]),
            json!([2, 1, 0, 0, 0, 400, 800]),
            json!([3, 1, 0, 0, 0, 400, 800]),
            json!([4, 48, 0, 20, 100, 300, 20, "", "date: 2026-01-01"]),
            json!([4, 9, 0, 40, 320, 100, 40, "", "Under"]),
            json!([4, 9, 0, 40, 380, 100, 40, "", "Under, with an empty image"]),
            json!([5, 43, 0, 0, 0, 0, 0]),
            json!([4, 46, 0, 40, 440, 300, 100, "", "Under, with a card past the screen"]),
            json!([5, 9, 0, 430, 450, 100, 80, "", "Card past the screen"]),
            json!([3, 9, 0, 20, 700, 300, 40, "", "Save"]),
        ];
        let popover = [
            json!([2, 1, 0, 0, 0, 400, 800]),
            json!([3, 1, 0, 0, 0, 400, 800]),
            json!([4, 1, 0, 20, 300, 350, 330]),
            json!([5, 9, 0, 100, 400, 40, 40, "", "15"]),
            json!([3, 9, 0, 0, 0, 400, 800, "PopoverDismissRegion", "dismiss popup"]),
        ];
        let alone = capture(&[&popover]);
        assert!(alone.has_popover_alone() && !capture(&[&screen]).has_popover_alone() && !capture(&[&screen, &popover]).has_popover_alone());
        let read = alone.with_screen_behind_popover(capture(&[&screen, &popover])).into_snapshot(1.0);
        let taps: Vec<_> = read.nodes.iter().skip(1).filter_map(|node| Some((node.label.as_deref()?, node.hittable))).collect();
        assert_eq!(taps, [("date: 2026-01-01", false), ("Save", false), ("15", true), ("dismiss popup", true)]);
        // A sheet has no button around it, and is all there is to read.
        let sheet = [json!([2, 1, 0, 0, 0, 400, 800]), json!([3, 1, 0, -400, -800, 1200, 2400, "PopoverDismissRegion"]), json!([3, 1, 0, 0, 400, 400, 400])];
        assert!(!capture(&[&sheet]).has_popover_alone());
    }

    /// As an iPhone 16 with iOS 27.3 lists a SwiftUI menu and a plain button in the rows of a list.
    #[test]
    fn the_button_around_the_one_that_opens_a_menu_is_a_pop_up_button() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800, "", "Shop"],
                [1, 9, 0, 16, 153, 361, 52, "actions-menu", "Actions"],
                [2, 9, 0, 36, 169, 57, 20],
                [3, 48, 0, 36, 169, 57, 20, "", "Actions"],
                [1, 9, 0, 16, 263, 361, 52, "context-row", "Quarterly report"],
                [2, 48, 0, 39, 278, 159, 23, "", "Quarterly report"],
                [1, 9, 0, 16, 373, 361, 52, "", "Stepper"],
                [2, 9, 0, 36, 389, 57, 20, "", "Increment"],
                [1, 9, 0, 16, 483, 361, 52, "", "Last"]
            ]),
        );
        let roles: Vec<_> = read.nodes.iter().skip(1).map(|node| node.role.as_str()).collect();
        assert_eq!(roles, ["PopUpButton", "Button", "StaticText", "Button", "StaticText", "Button", "Button", "Button"]);
    }

    /// As iOS 26.2 lists the Done button of a SwiftUI toolbar on a simulator, and a React Native view around a button of its
    /// own. No iPhone with iOS 26 was there to read one from.
    #[test]
    fn a_view_named_after_the_button_it_holds_gives_its_name_to_the_button_alone() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800, "", "Shop"],
                [1, 1, 0, 316, 66, 66, 36, "native-done", "Done"],
                [2, 1, 0, 316, 66, 66, 36],
                [3, 9, 0, 316, 66, 66, 36, "native-done", "Done"],
                [1, 1, 0, 0, 200, 390, 60, "row", "Row"],
                [2, 9, 0, 300, 210, 80, 40, "row", "Open"]
            ]),
        );
        let found: Vec<_> = read.nodes.iter().skip(1).map(|node| (node.role.as_str(), node.identifier.as_deref(), node.label.as_deref())).collect();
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
    fn a_field_says_whether_it_takes_text_where_uikit_does() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800, "", "Shop"],
                [1, 49, 64, 13, 100, 376, 42, "", "field"],
                [1, 49, 65, 13, 150, 376, 42, "", "disabled"],
                [1, 50, 64, 13, 200, 376, 42, "", "password"],
                [1, 52, 192, 13, 250, 376, 42, "", "notes"],
                [1, 52, 128, 13, 300, 376, 42, "", "terms"],
                [1, 52, 0, 13, 350, 376, 42, "", "own traits"],
                [1, 9, 64, 13, 400, 376, 42, "", "button"],
                [1, 58, 0, 0, 450, 400, 300, "", "page"],
                [2, 49, 64, 13, 500, 376, 42, "", "of a page"]
            ]),
        );
        let editable: Vec<_> = read.nodes.iter().skip(1).map(|node| (node.label.as_deref().unwrap_or_default(), node.editable)).collect();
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
                ("page", None),
                ("of a page", None)
            ]
        );
        assert!(!read.nodes[2].enabled);
    }

    /// SpringBoard turns with the device, and the window of its alert does not.
    #[test]
    fn a_system_alert_is_where_the_user_sees_it_in_landscape() {
        let rows = json!([
            [0, 2, 0, 0, 0, 800, 400],
            [1, 4, 0, 0, 0, 1200, 2400],
            [1, 4, 0, 0, 0, 400, 800],
            [2, 7, 0, 30, 240, 360, 320, "", "Allow location?"],
            [3, 9, 0, 40, 260, 50, 280, "", "Don\u{2019}t Allow"]
        ]);
        let read = |app: &str, orientation: u8| {
            let capture = json!({ "app": app, "orientation": orientation, "scale": 3.0, "screen": [400.0, 800.0], "truncated": false, "nodes": rows });
            serde_json::from_value::<Capture>(capture).unwrap().into_snapshot(1.0)
        };
        let left = read(SPRINGBOARD, 3);
        assert_eq!(left.nodes[3].rect, Rect { x: 240.0, y: 10.0, width: 320.0, height: 360.0 });
        assert_eq!(left.nodes[4].rect, Rect { x: 260.0, y: 310.0, width: 280.0, height: 50.0 });
        assert!(left.nodes[4].hittable);
        assert_eq!(read(SPRINGBOARD, 4).nodes[4].rect, Rect { x: 260.0, y: 40.0, width: 280.0, height: 50.0 });
        // An app's frames are the user's already.
        assert_eq!(read("com.example.shop", 3).nodes[4].rect, Rect { x: 40.0, y: 260.0, width: 50.0, height: 280.0 });
    }

    #[test]
    fn a_frame_that_is_no_number_costs_its_own_node_and_no_other() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 9, 0, null, 100, 400, 40, "", "Broken"],
                [2, 9, 0, 0, null, null, null, "", "Inside"],
                [1, 9, 0, 0, 200, 400, 40, "", "Fine"]
            ]),
        );
        assert_eq!(read.nodes.iter().map(|node| node.depth).collect::<Vec<_>>(), [0, 1, 2, 1]);
        assert_eq!((read.nodes[1].rect, read.nodes[2].rect), (Rect::default(), Rect::default()));
        assert_eq!(hittable(&read), ["Fine"]);
    }

    #[test]
    fn a_password_field_tells_how_long_its_content_is() {
        let length = |value: &str, placeholder: &str| {
            let rows = json!([[0, 2, 0, 0, 0, 400, 800], [1, 50, 4, 0, 100, 400, 40, "", "", value, placeholder]]);
            let capture = json!({ "app": "a", "orientation": 1, "scale": 3.0, "screen": [400.0, 800.0], "truncated": false, "nodes": rows });
            serde_json::from_value::<Capture>(capture).unwrap().secret_length(Point { x: 1.0, y: 1.0 })
        };
        assert_eq!([length("\u{2022}\u{2022}\u{2022}", "PIN"), length("PIN", "PIN"), length("", "")], [Some(3), Some(0), Some(0)]);
    }

    /// The page of a sign in session is a service's, with a window over the app.
    #[test]
    fn a_password_field_of_the_service_over_the_app_tells_its_length_and_one_of_the_app_under_it_does_not() {
        let capture =
            |app: &str, rows: Value| json!({ "app": app, "orientation": 1, "scale": 3.0, "screen": [400.0, 800.0], "truncated": false, "nodes": rows });
        let length = |page: Value, point: Point| {
            let mut read = capture("shop", json!([[0, 2, 0, 0, 0, 400, 800], [1, 50, 0, 0, 100, 400, 40, "", "", "\u{2022}", "PIN"]]));
            read["over"] = capture("service", json!([[0, 2, 0, 0, 0, 400, 800], [1, 4, 0, 0, 0, 400, 800], page]));
            serde_json::from_value::<Capture>(read).unwrap().secret_length(point)
        };
        let field = |flags: u32, y: u32| json!([2, 50, flags, 0, y, 400, 40, "", "", "\u{2022}\u{2022}\u{2022}", "Password"]);
        let (on_both, elsewhere) = (Point { x: 200.0, y: 120.0 }, Point { x: 200.0, y: 700.0 });
        assert_eq!(length(field(4, 300), on_both), Some(3), "the one with the focus is in the page");
        assert_eq!(length(field(0, 100), on_both), Some(3), "the page is in front at the point");
        assert_eq!(length(field(0, 300), elsewhere), None);
        assert_eq!(length(field(0, 300), on_both), None, "the one of the app is under the window of the page");
    }

    #[test]
    fn what_react_native_spells_into_a_value_becomes_a_role_and_a_state() {
        let state = |kind: u32, value: &str| {
            let node = snapshot(1, json!([[0, kind, 0, 0, 0, 10, 10, "", "Label", value]])).nodes.remove(0);
            (node.role_description, node.checked, node.value)
        };
        let (on, off, mixed) = (Some(Checked::State(true)), Some(Checked::State(false)), Some(Checked::Mixed(Mixed::Mixed)));
        assert_eq!(state(1, "checkbox, checked"), (Some("checkbox".into()), on, Some("checkbox, checked".into())));
        assert_eq!(state(1, "checkbox, mixed").1, mixed);
        assert_eq!(state(1, "radio button, unchecked, busy").1, off);
        // The engine reads `expanded` and what follows from the value, which stays whole.
        assert_eq!(state(1, "combo box, collapsed, Red"), (Some("combo box".into()), None, Some("combo box, collapsed, Red".into())));
        assert_eq!(state(9, "checked"), (None, on, Some("checked".into())));
        assert_eq!((state(40, "1").1, state(40, "0").1), (on, off));
        // Text that only reads like a state.
        assert_eq!(state(48, "checked").1, None);
        assert_eq!(state(49, "checkbox, checked").0, None);
        assert_eq!((state(39, "Timer").0, state(75, "Checked").1), (None, None));
    }

    #[test]
    fn a_password_is_never_read_and_a_placeholder_is_no_content() {
        let fields = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 50, 0, 0, 0, 9, 9, "", "", "\u{2022}\u{2022}", "PIN"],
                [1, 49, 0, 0, 0, 9, 9, "", "", "Name", "Name"],
                [1, 49, 0, 0, 0, 9, 9, "", "", "Ada", "Name"],
                [1, 49, 0, 0, 0, 9, 9]
            ]),
        )
        .nodes;
        assert!(fields[1].secure && fields[1].value.is_none() && !fields[1].hint_showing);
        assert_eq!(fields[2..].iter().map(|field| field.hint_showing).collect::<Vec<_>>(), [true, false, false]);
    }

    #[test]
    fn the_viewport_turns_with_the_interface() {
        let turned = |orientation, width, height| {
            let read = snapshot(orientation, json!([[0, 2, 0, 0, 0, width, height]]));
            (read.orientation, read.viewport.width)
        };
        assert_eq!(turned(1, 400, 800), (Orientation::Portrait, 400.0));
        assert_eq!(turned(3, 800, 400), (Orientation::LandscapeLeft, 800.0));
        assert_eq!(turned(4, 800, 400), (Orientation::LandscapeRight, 800.0));
        // Public XCTest does not say, and the app's own frame does.
        assert_eq!(turned(0, 800, 400), (Orientation::LandscapeLeft, 800.0));
    }

    #[test]
    fn a_display_smaller_than_the_app_that_fills_it_hides_nothing_of_it() {
        let read = |orientation: u8, screen: [f64; 2], root: [f64; 4]| {
            let rows = json!([[0, 2, 0, root[0], root[1], root[2], root[3]], [1, 9, 0, 600, 310, 104, 40, "", "Pay"]]);
            let capture = json!({ "app": "a", "orientation": orientation, "scale": 3.0, "screen": screen, "truncated": false, "nodes": rows });
            let read = serde_json::from_value::<Capture>(capture).unwrap().into_snapshot(1.0);
            (read.viewport.width, read.viewport.height, read.nodes[1].hittable, read.nodes[1].invisible)
        };
        for orientation in [3, 4] {
            assert_eq!(read(orientation, [320.0, 844.0], [0.0, 0.0, 844.0, 390.0]), (844.0, 390.0, true, false));
        }
        // On an iPad the display stays what it is, however large the app's window.
        for window in [[0.0, 0.0, 694.0, 834.0], [0.0, 0.0, 1194.0, 500.0], [100.0, 60.0, 900.0, 700.0]] {
            assert_eq!(read(4, [834.0, 1194.0], window), (1194.0, 834.0, true, false));
        }
    }

    #[test]
    fn the_keyboard_takes_its_suggestions_along_and_covers_what_is_under_it() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 9, 0, 0, 100, 400, 40, "", "Above"],
                [1, 9, 0, 0, 600, 400, 40, "", "Under"],
                [1, 1, 0, 0, 500, 400, 50, "SystemInputAssistantView"],
                [2, 9, 0, 0, 500, 100, 50, "", "Suggestion"],
                [1, 19, 0, 0, 550, 400, 260],
                [2, 20, 0, 0, 600, 40, 50, "", "q"]
            ]),
        );
        assert_eq!(read.keyboard, KeyboardInfo::Visible { frame: Rect { x: 0.0, y: 500.0, width: 400.0, height: 300.0 } });
        assert_eq!(hittable(&read), ["Above", "Suggestion", "q"]);
        assert_eq!(read.nodes.iter().filter(|node| node.on_keyboard).count(), 4);
        // One that slid off the screen is still in the tree.
        assert_eq!(snapshot(1, json!([[0, 2, 0, 0, 0, 400, 800], [1, 19, 0, 0, 800, 400, 260]])).keyboard, KeyboardInfo::Absent);
    }

    #[test]
    fn the_keys_beside_the_keyboard_belong_to_it() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 4, 0, 0, 0, 400, 800],
                [2, 9, 0, 0, 750, 400, 40, "", "Continue"],
                [1, 4, 0, 0, 0, 400, 800],
                [2, 1, 0, 0, 500, 400, 300],
                [3, 9, 0, 0, 450, 400, 40, "", "Done"],
                [3, 19, 0, 0, 500, 400, 230],
                [4, 20, 0, 0, 600, 40, 50, "", "q"],
                [3, 9, 0, 0, 720, 60, 80, "", "Next keyboard"]
            ]),
        );
        assert_eq!(read.keyboard, KeyboardInfo::Visible { frame: Rect { x: 0.0, y: 500.0, width: 400.0, height: 300.0 } });
        assert_eq!(hittable(&read), ["Done", "q", "Next keyboard"]);
        assert!(!read.nodes[5].on_keyboard && read.nodes[8].on_keyboard);
    }

    #[test]
    fn a_floating_keyboard_does_not_fill_its_window() {
        let capture = json!({
            "app": "a", "orientation": 1, "scale": 2.0, "screen": [1024.0, 1366.0], "truncated": false,
            "nodes": [
                [0, 2, 0, 0, 0, 1024, 1366],
                [1, 4, 0, 0, 0, 1024, 1366],
                [2, 9, 0, 50, 500, 140, 44, "", "Keep editing"],
                [1, 4, 0, 0, 0, 1024, 1366],
                [2, 1, 0, 0, 0, 1024, 1366],
                [3, 19, 0, 500, 320, 300, 240],
                [4, 20, 0, 520, 400, 40, 40, "", "q"],
            ],
        });
        let read = serde_json::from_value::<Capture>(capture).unwrap().into_snapshot(1.0);
        assert_eq!(read.keyboard, KeyboardInfo::Visible { frame: Rect { x: 500.0, y: 320.0, width: 300.0, height: 240.0 } });
        assert!(read.nodes[2].hittable);
        assert!(!read.nodes[3].on_keyboard && !read.nodes[4].on_keyboard);
    }

    #[test]
    fn what_is_wholly_scrolled_away_is_invisible() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 46, 0, 0, 100, 400, 600],
                [2, 9, 0, 0, -900, 400, 40, "", "Far above"],
                [2, 9, 0, 0, 50, 400, 40, "", "Above the list"],
                [2, 9, 0, 0, 80, 400, 40, "", "Cut"],
                [2, 1, 0, 0, 760, 400, 40, "", "Holds one that shows"],
                [3, 9, 0, 0, 690, 400, 40, "", "Shows"],
                [1, 9, 0, 0, 750, 400, 40, "", "Footer"],
                [1, 9, 0, 400, 300, 400, 40, "", "Next page"]
            ]),
        );
        let gone: Vec<_> = read.nodes.iter().filter(|node| node.invisible).filter_map(|node| node.label.as_deref()).collect();
        assert_eq!(gone, ["Far above", "Above the list", "Next page"]);
    }

    #[test]
    fn a_cut_tree_does_not_say_that_the_keyboard_is_gone() {
        let mut cut = json!({ "app": "a", "orientation": 1, "scale": 3.0, "screen": [400.0, 800.0], "truncated": true, "nodes": [[0, 2, 0, 0, 0, 400, 800]] });
        assert_eq!(serde_json::from_value::<Capture>(cut.clone()).unwrap().into_snapshot(1.0).keyboard, KeyboardInfo::Unknown);
        cut["keyboardTruncated"] = json!(false);
        let read = serde_json::from_value::<Capture>(cut).unwrap().into_snapshot(1.0);
        assert!(read.truncated);
        assert_eq!(read.keyboard, KeyboardInfo::Absent);
    }

    #[test]
    fn a_cut_tree_stays_one_when_an_alert_is_put_over_the_app() {
        let read = |truncated: bool, role: u32| {
            let rows = json!([[0, 2, 0, 0, 0, 400, 800], [1, role, 0, 60, 300, 280, 180, "", "Allow?"]]);
            let capture = json!({ "app": "a", "orientation": 1, "scale": 3.0, "screen": [400.0, 800.0], "truncated": truncated, "nodes": rows });
            serde_json::from_value::<Capture>(capture).unwrap().into_snapshot(1.0)
        };
        for (app, system) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(over(Some(read(app, 9)), read(system, 7), 1).truncated, app || system, "app {app}, system {system}");
            assert_eq!(over(None, read(system, 7), 1).truncated, system, "system {system} alone");
        }
    }

    #[test]
    fn content_scrolled_out_or_under_a_bar_is_not_hittable() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 4, 0, 0, 0, 400, 800],
                [2, 1, 0, 0, 0, 400, 800],
                [3, 46, 0, 0, 0, 400, 700],
                [4, 9, 0, 0, 40, 400, 20, "", "Under the bar"],
                [4, 9, 0, 0, 300, 400, 40, "", "Row"],
                [4, 9, 0, 0, 740, 400, 40, "", "Below"],
                [4, 1, 0, 390, 0, 10, 700, "", "Vertical scroll bar, 3 pages", "0%"],
                [3, 21, 0, 0, 0, 400, 100],
                [4, 9, 0, 0, 40, 60, 40, "", "Back"],
                [2, 1, 0, 0, 0, 400, 800],
                [3, 46, 0, 0, 0, 400, 800],
                [4, 9, 0, 0, 40, 400, 40, "", "In a sheet"]
            ]),
        );
        assert_eq!(hittable(&read), ["Row", "Vertical scroll bar, 3 pages", "Back", "In a sheet"]);
        assert_eq!((read.nodes[3].hidden_above, read.nodes[3].hidden_below), (false, true));
    }

    /// A read marks what a tap reaches at the point it goes to. A node that never stops is touched ahead of that, and all
    /// that can take a tap from it is asked about for the point ahead: a bar over its scroller, the end of the scroller, and
    /// the keyboard.
    #[test]
    fn a_point_of_a_node_takes_its_tap_only_where_nothing_takes_it_from_the_node() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 4, 0, 0, 0, 400, 800],
                [2, 1, 0, 0, 0, 400, 800],
                [3, 46, 0, 0, 0, 400, 700],
                [4, 9, 0, 0, 60, 400, 680, "", "Row"],
                [3, 21, 0, 0, 0, 400, 100],
                [4, 9, 0, 0, 40, 60, 40, "", "Back"]
            ]),
        );
        let takes = |read: &RawSnapshot, at: usize, y: f64| takes_tap_at(read, at, Point { x: 200.0, y });
        assert!(read.nodes[4].hittable && takes(&read, 4, 400.0));
        assert!(!takes(&read, 4, 80.0), "the bar is over it there");
        assert!(!takes(&read, 4, 720.0), "its scroller has ended there");
        let read = snapshot(1, json!([[0, 2, 0, 0, 0, 400, 800], [1, 9, 0, 0, 300, 400, 300, "", "Tall"], [1, 19, 0, 0, 500, 400, 300]]));
        assert!(read.nodes[1].hittable && takes(&read, 1, 450.0));
        assert!(!takes(&read, 1, 550.0), "the keyboard is over it there");
    }

    #[test]
    fn an_overflowing_scroller_keeps_its_outside_on_screen_controls_visible_and_hittable() {
        let read = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 4, 0, 0, 0, 400, 800],
                [2, 1, 0, 0, 0, 400, 800],
                [3, 46, 16, 20, 100, 300, 60, "scroll-bar"],
                [4, 9, 0, 30, 40, 200, 20, "scroll-under-bar", "UnderBar"],
                [4, 9, 0, 30, 110, 200, 40, "scroll-inside", "Inside"],
                [4, 9, 0, 30, 180, 200, 40, "scroll-below", "Below"],
                [4, 9, 0, 30, 850, 200, 40, "scroll-off", "Off"],
                [3, 21, 0, 0, 0, 400, 90],
                [4, 9, 0, 0, 40, 60, 40, "", "Back"],
                [3, 46, 0, 20, 300, 300, 60, "clipped-bar"],
                [4, 9, 0, 30, 380, 200, 40, "clipped-below", "Clipped"]
            ]),
        );
        assert_eq!(hittable(&read), ["Inside", "Below", "Back"]);
        assert!(read.nodes[3].overflows);
        assert!(!read.nodes[6].invisible);
        assert!(read.nodes[7].invisible);
        assert!(read.nodes[11].invisible);
        assert_eq!((read.nodes[3].hidden_above, read.nodes[3].hidden_below), (true, true));
        assert_eq!((read.nodes[10].hidden_above, read.nodes[10].hidden_below), (false, true));
    }

    #[test]
    fn only_what_can_be_used_is_kept_and_it_closes_up() {
        let mut nodes = snapshot(
            1,
            json!([
                [0, 2, 0, 0, 0, 400, 800],
                [1, 4, 0, 0, 0, 400, 800],
                [2, 48, 0, 0, 0, 400, 20, "", "Text"],
                [2, 75, 0, 0, 100, 400, 60, "row"],
                [3, 1, 0, 0, 100, 400, 60],
                [4, 9, 0, 0, 100, 60, 60, "", "Buy"],
                [2, 1, 0, 0, 200, 400, 60, "", "Pressable"],
                [2, 1, 0, 390, 0, 10, 800, "", "Vertical scroll bar, 1 page", "0%"]
            ]),
        )
        .nodes;
        keep_interactive(&mut nodes);
        let kept: Vec<_> = nodes.iter().map(|node| (node.index, node.depth, node.role.as_str())).collect();
        assert_eq!(kept, [(0, 0, "Application"), (1, 1, "Cell"), (2, 2, "Button"), (3, 1, "Other")]);
    }
}
