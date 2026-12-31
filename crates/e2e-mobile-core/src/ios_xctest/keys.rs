//! The keys of the keyboard on the screen, for text that is typed the way a finger types it.
//!
//! iOS takes the keys that XCTest sends for those of a hardware keyboard. On a physical iPhone it puts its own keyboard
//! away while they come and brings it back a moment later, which an app sees as its keyboard closing, and it drops keys
//! that come while a field hands the focus on. A tap on a key of the keyboard does neither.

use crate::types::{KeyboardInfo, Point, RawNode, RawSnapshot};

/// A key as the keyboard showed it: where it is, and the two texts that tell it from whatever else may be there by the
/// time it is tapped.
#[derive(Debug, Clone, PartialEq)]
pub struct Keycap {
    pub at: Point,
    pub label: String,
    pub identifier: String,
}

/// What gets one character typed.
#[derive(Debug, PartialEq)]
pub enum Press {
    /// A tap on this key types it.
    Key(Keycap),
    /// A tap on the first key shows other keys, which may have it. That key looks the same whichever keys are up, so the
    /// second is one that types a character now: the tap is for the keys that have it.
    Plane(Keycap, Option<Keycap>),
    /// The keyboard has no key for it, or is not up.
    Missing,
}

/// Whether the keys stay as they are after one of them typed this: a capital lowers the letters again, and a space or a
/// mark can bring them back or raise them.
pub fn keeps_keys(typed: char) -> bool {
    typed.is_ascii_lowercase() || typed.is_ascii_digit()
}

/// Whether iOS is about to put another word in the place of the one a text ends with, and `None` while the bar above the
/// keys has yet to catch up with the last key. The bar offers the word as it was typed, in quotes, beside what iOS would
/// make of it, and the one that is selected goes into the field when a space follows or the field loses the focus.
pub fn replaces_last_word(screen: &RawSnapshot, text: &str) -> Option<bool> {
    let offered = offered(screen);
    if offered.iter().any(|word| word.selected) {
        return Some(true);
    }
    let in_word = |char: char| char.is_alphanumeric() || matches!(char, '\'' | '\u{2019}');
    let word = text.rsplit(|char| !in_word(char)).next().unwrap_or_default();
    let quoted = format!("\u{201c}{word}\u{201d}");
    // A keyboard with no bar offers nothing, and one that quotes the word has nothing else to make of it.
    (offered.is_empty() || offered.iter().any(|offer| offer.label.as_deref() == Some(quoted.as_str()))).then_some(false)
}

/// The marks that an English keyboard has behind its digits, and not beside them.
const BEHIND_DIGITS: &str = "[]{}#%^*+=_\\|~<>";

/// How many keys a text takes on a keyboard like the English one of iOS, which is what there is to go by before a key
/// is tapped: lowercase letters in front, capitals behind shift, the digits with most marks behind a key, and the other
/// marks behind those. A space brings the letters back. `None` for a text with a character that such a keyboard has no
/// key for. `letters` are the ones that the keys in view have beside a to z.
///
/// A keyboard that shows capitals where the text has a small letter takes a tap more than this says.
pub fn taps(text: &str, letters: &str) -> Option<u32> {
    let mut taps = 0;
    // The keys that show: 0 the letters, 1 the digits, 2 the marks behind them.
    let mut shown = 0u32;
    for typed in text.chars() {
        let (wanted, shift) = match typed {
            'a'..='z' => (0, 0),
            'A'..='Z' => (0, 1),
            '0'..='9' => (1, 0),
            ' ' | '\n' | '\u{8}' => (shown, 0),
            mark if mark.is_ascii_punctuation() => (if BEHIND_DIGITS.contains(mark) { 2 } else { 1 }, 0),
            small if letters.contains(small) => (0, 0),
            capital if capital.to_lowercase().all(|small| small != capital && letters.contains(small)) => (0, 1),
            _ => return None,
        };
        // One key leads from either kind of marks back to the letters.
        let moves = if wanted == 0 { shown.min(1) } else { shown.abs_diff(wanted) };
        taps += 1 + moves + shift;
        shown = if typed == ' ' { 0 } else { wanted };
    }
    Some(taps)
}

/// The letters beside a to z that the keys in view type, in lowercase.
fn own_letters(screen: &RawSnapshot) -> String {
    let typed = |node: &RawNode| {
        let mut label = node.label.as_deref().filter(|_| node.on_keyboard && node.role == "Key")?.chars();
        let letter = label.next().filter(|letter| label.next().is_none() && letter.is_alphabetic() && !letter.is_ascii())?;
        Some(letter.to_lowercase())
    };
    screen.nodes.iter().filter_map(typed).flatten().collect()
}

/// The buttons that the keyboard has above its keys, one for each word it offers.
fn bar(screen: &RawSnapshot) -> Vec<&RawNode> {
    let is_key = |node: &&RawNode| node.on_keyboard && node.role == "Key" && !node.rect.is_empty();
    let Some(top) = screen.nodes.iter().filter(is_key).map(|key| key.rect.y).reduce(f64::min) else { return Vec::new() };
    let above = |node: &&RawNode| node.on_keyboard && node.role == "Button" && !node.rect.is_empty() && node.rect.center().y < top;
    screen.nodes.iter().filter(above).collect()
}

/// The words that the keyboard offers above its keys. A button of the bar that has no word has nothing on it.
fn offered(screen: &RawSnapshot) -> Vec<&RawNode> {
    bar(screen).into_iter().filter(|word| word.label.as_deref().is_some_and(|word| !word.is_empty())).collect()
}

/// Whether iOS may make another text of letters that these keys type behind `before`, which is what the field holds.
///
/// It offers its words above the keys of a field that it corrects, from before the first key: `I`, `The` and `I’m` over
/// an empty one on the test iPhone. A field that it does not correct has the same buttons with nothing on them, or no
/// bar at all. So has one that it corrects while its text ends in a digit, which leaves iOS no word to offer: the
/// buttons with nothing on them tell the two apart only in a field that is empty or ends in a letter.
fn may_correct(screen: &RawSnapshot, before: &str) -> bool {
    let bar = bar(screen);
    let after_word = before.chars().next_back().is_none_or(char::is_alphabetic);
    !offered(screen).is_empty() || !(bar.is_empty() || after_word)
}

/// Whether the keys of the screen are the ones to type a text with behind what the field holds. The runner types any
/// other, which a physical iPhone puts its keyboard away for.
///
/// A tap on a key is what a finger does, and iOS corrects what it types as it does for a person. So a text with a letter
/// in it goes to those keys only where iOS corrects nothing (`may_correct`). Each key is a tap of its own, so a text of
/// more than `most` of them goes to the runner too, and so does one with a character that the keyboard has no key for.
pub fn suit(screen: &RawSnapshot, text: &str, before: &str, most: u32) -> bool {
    if !matches!(screen.keyboard, KeyboardInfo::Visible { .. }) {
        return false;
    }
    let corrected = text.chars().any(char::is_alphabetic) && may_correct(screen, before);
    !corrected && taps(text, &own_letters(screen)).is_some_and(|taps| taps <= most)
}

/// The next tap for a character. A key says what it types in its label. The ones that do something else have an
/// identifier that no language changes.
pub fn press(screen: &RawSnapshot, wanted: char) -> Press {
    let KeyboardInfo::Visible { frame } = screen.keyboard else { return Press::Missing };
    let shown = |node: &&RawNode| {
        node.on_keyboard && node.enabled && matches!(node.role.as_str(), "Key" | "Button") && !node.rect.is_empty() && frame.contains(node.rect.center())
    };
    let keys: Vec<&RawNode> = screen.nodes.iter().filter(shown).collect();
    let named = |name: &str| keys.iter().find(|key| key.identifier.as_deref() == Some(name));
    let at =
        |key: &&RawNode| Keycap { at: key.rect.center(), label: key.label.clone().unwrap_or_default(), identifier: key.identifier.clone().unwrap_or_default() };
    let function = match wanted {
        ' ' => Some("space"),
        '\n' => Some("Return"),
        '\u{8}' => Some("delete"),
        _ => None,
    };
    if let Some(name) = function {
        // A pad of digits calls its key `Delete` and gives it no identifier.
        let key = named(name).or_else(|| keys.iter().find(|key| key.label.as_deref().is_some_and(|label| label.eq_ignore_ascii_case(name))));
        return key.map_or(Press::Missing, |key| Press::Key(at(key)));
    }
    let mut text = [0; 4];
    let text: &str = wanted.encode_utf8(&mut text);
    // A suggestion above the keys is a button, and may read like the key for a word of one letter.
    let typing: Vec<&RawNode> = keys.iter().copied().filter(|key| key.role == "Key").collect();
    let types = |key: &&&RawNode| key.label.as_deref() == Some(text);
    if let Some(key) = typing.iter().find(types) {
        return Press::Key(at(key));
    }
    let one = |key: &&&RawNode| key.label.as_deref().is_some_and(|label| label.chars().count() == 1);
    let letter = |key: &&RawNode| one(&key) && key.label.as_deref().is_some_and(|label| label.chars().all(char::is_alphabetic));
    let other_case = |key: &&RawNode| key.label.as_deref().is_some_and(|label| label != text && (label == text.to_lowercase() || label == text.to_uppercase()));
    let has_letters = typing.iter().any(letter);
    let plane = if typing.iter().any(other_case) {
        named("shift")
    } else if wanted.is_alphabetic() == has_letters {
        // A letter that these letters do not have, or a mark that neither the digits nor the marks behind them have.
        named("shift").filter(|_| !has_letters)
    } else {
        named("more")
    };
    plane.map_or(Press::Missing, |key| Press::Plane(at(key), typing.iter().find(one).map(at)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CoordinateUnit, Orientation, Rect, ViewportSize};

    fn key(role: &str, label: &str, identifier: &str, x: f64) -> RawNode {
        let mut node = RawNode::new(0, 3, role);
        node.label = Some(label.into());
        node.identifier = (!identifier.is_empty()).then(|| identifier.into());
        node.rect = Rect { x, y: 600.0, width: 30.0, height: 40.0 };
        node.enabled = true;
        node.on_keyboard = true;
        node
    }

    fn keyboard(keys: &[(&str, &str, &str)]) -> RawSnapshot {
        let nodes = keys.iter().enumerate().map(|(at, (role, label, identifier))| key(role, label, identifier, 40.0 * at as f64)).collect();
        RawSnapshot {
            app_name: None,
            app_bundle_id: None,
            nodes,
            hidden_secure: None,
            viewport: ViewportSize { width: 400.0, height: 800.0 },
            scale: 3.0,
            unit: CoordinateUnit::Pt,
            orientation: Orientation::Portrait,
            keyboard: KeyboardInfo::Visible { frame: Rect { x: 0.0, y: 500.0, width: 400.0, height: 300.0 } },
            truncated: false,
            warnings: Vec::new(),
            capture_ms: 0.0,
        }
    }

    fn cap(keys: &RawSnapshot, at: usize) -> Keycap {
        let key = &keys.nodes[at];
        Keycap { at: Point { x: 40.0 * at as f64 + 15.0, y: 620.0 }, label: key.label.clone().unwrap(), identifier: key.identifier.clone().unwrap_or_default() }
    }

    fn key_at(keys: &RawSnapshot, at: usize) -> Press {
        Press::Key(cap(keys, at))
    }

    fn plane_at(keys: &RawSnapshot, at: usize) -> Press {
        Press::Plane(cap(keys, at), Some(cap(keys, 0)))
    }

    const LETTERS: [(&str, &str, &str); 7] = [
        ("Key", "q", ""),
        ("Key", "a", ""),
        ("Button", "shift", "shift"),
        ("Key", "delete", "delete"),
        ("Key", "numbers", "more"),
        ("Key", "space", "space"),
        ("Button", "go", "Return"),
    ];

    #[test]
    fn a_character_is_typed_by_the_key_that_shows_it_and_the_keys_that_do_something_else_by_their_identifier() {
        let letters = keyboard(&LETTERS);
        let typed = [('a', key_at(&letters, 1)), (' ', key_at(&letters, 5)), ('\n', key_at(&letters, 6)), ('\u{8}', key_at(&letters, 3))];
        for (wanted, press_) in typed {
            assert_eq!(press(&letters, wanted), press_, "{wanted:?}");
        }
        let pad = keyboard(&[("Key", "1", ""), ("Key", "Shift", ""), ("Key", "0", ""), ("Key", "Delete", "")]);
        assert_eq!(
            [press(&pad, '0'), press(&pad, '\u{8}'), press(&pad, 'a'), press(&pad, '\n')],
            [key_at(&pad, 2), key_at(&pad, 3), Press::Missing, Press::Missing]
        );
    }

    #[test]
    fn a_character_on_other_keys_is_reached_by_the_key_that_shows_them() {
        let letters = keyboard(&LETTERS);
        // A capital is behind shift, a digit or a mark behind the key for more, and an accent behind nothing.
        assert_eq!(
            [press(&letters, 'A'), press(&letters, '7'), press(&letters, '@'), press(&letters, 'ï')],
            [plane_at(&letters, 2), plane_at(&letters, 4), plane_at(&letters, 4), Press::Missing]
        );
        let capitals = keyboard(&[("Key", "Q", ""), ("Key", "A", ""), ("Button", "shift", "shift")]);
        assert_eq!([press(&capitals, 'A'), press(&capitals, 'a')], [key_at(&capitals, 1), plane_at(&capitals, 2)]);
        // The digits have their marks behind shift and the letters behind the key for more.
        let digits = keyboard(&[("Key", "1", ""), ("Key", "@", ""), ("Button", "symbols", "shift"), ("Key", "letters", "more")]);
        assert_eq!([press(&digits, '@'), press(&digits, '#'), press(&digits, 'a')], [key_at(&digits, 1), plane_at(&digits, 2), plane_at(&digits, 3)]);
    }

    #[test]
    fn a_suggestion_that_reads_like_a_key_is_not_tapped_for_it() {
        // The bar above the keys offers words as buttons, and `I` is one of them.
        let keys = keyboard(&[("Button", "I", ""), ("Key", "i", ""), ("Button", "shift", "shift")]);
        assert_eq!([press(&keys, 'i'), press(&keys, 'I')], [key_at(&keys, 1), Press::Plane(cap(&keys, 2), Some(cap(&keys, 1)))]);
    }

    #[test]
    fn a_text_costs_a_tap_for_each_key_and_one_more_where_the_keys_change() {
        let taps = |text: &str| taps(text, "").unwrap();
        assert_eq!(taps("abc"), 3);
        // Shift and the letter.
        assert_eq!(taps("Ab"), 3);
        // The key for the digits once, and a space that brings the letters back.
        assert_eq!(taps("a12 b"), 6);
        // A mark beside the digits, one behind them, and the way back to a digit.
        assert_eq!([taps("@"), taps("#"), taps("#7")], [2, 3, 5]);
        // What the test iPhone took 40 taps for.
        assert_eq!(taps("Hello World, 42 Main St. #7 ok"), 40);
        // A letter that the keys in view have is one of them, with its capital behind shift.
        assert_eq!([super::taps("aé", ""), super::taps("aé", "é"), super::taps("É", "é"), super::taps("a€", "é")], [None, Some(2), Some(2), None]);
    }

    #[test]
    fn the_keys_of_the_screen_suit_a_short_text_that_ios_will_not_correct() {
        // A word above the keys, as iOS offers them where it corrects, and the same bar with nothing on its buttons.
        let offer = |word: &str| {
            let mut offer = key("Button", word, "", 0.0);
            offer.rect.y = 520.0;
            offer
        };
        let (mut corrects, mut silent) = (keyboard(&LETTERS), keyboard(&LETTERS));
        corrects.nodes.push(offer("The"));
        silent.nodes.push(offer(""));
        let plain = keyboard(&LETTERS);
        assert_eq!(
            [suit(&corrects, "ab", "", 20), suit(&corrects, "12 34", "", 20), suit(&silent, "ab", "", 20), suit(&plain, "ab", "", 20)],
            [false, true, true, true]
        );
        // Behind a digit iOS has no word to offer in a field that it corrects either, so the buttons tell nothing there.
        assert_eq!(
            [suit(&silent, "ab", "old", 20), suit(&silent, "ab", "12", 20), suit(&silent, "34", "12", 20), suit(&plain, "ab", "12", 20)],
            [true, false, true, true]
        );
        // As many keys as there is time for, and no character without a key.
        assert_eq!(
            [suit(&plain, "abab", "", 4), suit(&plain, "ababa", "", 4), suit(&plain, "Abab", "", 4), suit(&plain, "a\u{e9}", "", 4)],
            [true, false, false, false]
        );
        let mut gone = keyboard(&LETTERS);
        gone.keyboard = KeyboardInfo::Absent;
        assert!(!suit(&gone, "ab", "", 20));
    }

    #[test]
    fn a_keyboard_that_is_not_up_or_a_key_that_is_off_has_no_tap() {
        let mut gone = keyboard(&LETTERS);
        gone.keyboard = KeyboardInfo::Absent;
        assert_eq!(press(&gone, 'a'), Press::Missing);
        let mut off = keyboard(&LETTERS);
        off.nodes[6].enabled = false;
        assert_eq!(press(&off, '\n'), Press::Missing);
    }
}
