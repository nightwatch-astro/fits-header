// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Fitting a value on one 80-byte card: [`card_room`] and
//! [`Header::set_trimming_comment`].

use crate::error::{FitsError, Result};
use crate::header::Header;
use crate::key::Key;
use crate::record::Value;
use crate::value::IntoValue;
use crate::CARD_LEN;

/// A value card's `KEYWORD = ` before its value.
const VALUE_START: usize = 10;
/// A `HIERARCH` card's `HIERARCH ` and ` = ` around its long name.
const HIERARCH_OVERHEAD: usize = "HIERARCH ".len() + " = ".len();
/// The ` / ` between a value and its comment.
const COMMENT_SEPARATOR: usize = 3;
/// The width a short literal is right-aligned in.
const LITERAL_WIDTH: usize = 20;

/// How many characters of an 80-byte card are left after `value` under `key`, or `None` when
/// the value alone does not fit one card.
///
/// The room is what a ` / comment` may use: the 3-byte separator counts against it. Strings
/// are measured as written: quotes doubled, padded to 8 characters, plus the two quotes;
/// literals right-aligned to 20 characters. `key` selects the standard or `HIERARCH` layout;
/// an occurrence index is ignored. Lengths are in bytes, so a non-ASCII string is measured
/// by its UTF-8 size.
///
/// # Examples
///
/// ```
/// use fits_header::{card_room, Value};
///
/// // `OBJECT  = 'M 31    '` takes 20 of the 80 bytes.
/// assert_eq!(card_room("OBJECT", &Value::Str("M 31".into())), Some(60));
/// assert_eq!(card_room("OBJECT", &Value::Str("x".repeat(69))), None);
/// ```
pub fn card_room(key: impl Into<Key>, value: &Value) -> Option<usize> {
    let key = key.into();
    let (start, len) = match (key.is_hierarch(), value) {
        (false, Value::Str(text)) => (VALUE_START, escaped_len(text).max(8) + 2),
        (false, Value::Literal(token)) => (VALUE_START, token.len().max(LITERAL_WIDTH)),
        (true, Value::Str(text)) => (HIERARCH_OVERHEAD + key.name().len(), escaped_len(text) + 2),
        (true, Value::Literal(token)) => (HIERARCH_OVERHEAD + key.name().len(), token.len()),
    };
    CARD_LEN.checked_sub(start + len)
}

fn escaped_len(text: &str) -> usize {
    text.len() + text.matches('\'').count()
}

/// `comment` cut to at most `max` bytes, at the end of a word where one ends in that room.
fn shortened(comment: &str, max: usize) -> &str {
    let end = comment
        .char_indices()
        .map(|(index, character)| index + character.len_utf8())
        .take_while(|end| *end <= max)
        .last()
        .unwrap_or(0);
    let cut = &comment[..end];
    let at_word = match comment[end..].chars().next() {
        Some(next) if !next.is_whitespace() => cut.rfind(' ').map_or(cut, |space| &cut[..space]),
        _ => cut,
    };
    at_word.trim_end()
}

/// The comment as it fits in `room`: unchanged when it fits, else cut at a word, else `None`.
fn fit_comment(comment: &str, room: usize) -> Option<String> {
    if COMMENT_SEPARATOR + comment.len() <= room {
        return Some(comment.to_owned());
    }
    let kept = shortened(comment, room.saturating_sub(COMMENT_SEPARATOR));
    (!kept.is_empty()).then(|| kept.to_owned())
}

impl Header {
    /// Like [`set`](Self::set), but a value that fits one card is never refused for the comment
    /// the card already holds.
    ///
    /// The addressed card keeps its comment when it fits beside the new value. Otherwise the
    /// comment is cut to the room left, at the end of a word where one ends in that room, and
    /// dropped when no room is left. The card stays where it is. An absent key is added as by
    /// `set`. A value that cannot fit one card even without a comment is refused with
    /// [`FitsError::ValueTooLong`] and the header is left unchanged; it is never continued
    /// onto `CONTINUE` cards. Other errors are those of [`set`](Self::set).
    ///
    /// # Examples
    ///
    /// ```
    /// # use fits_header::Header;
    /// let mut h = Header::new();
    /// h.set("OBJECT", "NGC 7000").unwrap();
    /// h.set_comment("OBJECT", "Name of the object of interest").unwrap();
    ///
    /// h.set_trimming_comment("OBJECT", "Heart and Soul Nebulae (IC 1805 / IC 1848)").unwrap();
    /// assert_eq!(h.cards()[0].comment(), Some("Name of the object of"));
    /// ```
    pub fn set_trimming_comment(
        &mut self,
        key: impl Into<Key>,
        value: impl IntoValue,
    ) -> Result<()> {
        let key = key.into();
        let value = value.into_value();
        let room = card_room(key.clone(), &value).ok_or_else(|| FitsError::ValueTooLong {
            keyword: key.name().to_owned(),
        })?;
        let index = self.resolve(&key)?;
        let old = index.and_then(|i| self.records[i].comment().map(str::to_owned));
        let new = old
            .as_deref()
            .and_then(|comment| fit_comment(comment, room));
        let trimmed = old != new;
        // `set` checks a HIERARCH value against the comment the card holds, so it goes first.
        if let (true, Some(i)) = (trimmed, index) {
            self.records[i].set_comment(None);
        }
        if let Err(error) = self.set_inner(key, value, false) {
            // E.g. an existing card whose keyword `set` does not accept.
            if let (true, Some(i)) = (trimmed, index) {
                self.records[i].set_comment(old);
            }
            return Err(error);
        }
        if let (true, Some(i), Some(comment)) = (trimmed, index, new) {
            self.records[i].set_comment(Some(comment));
        }
        Ok(())
    }
}
