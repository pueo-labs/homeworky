//! Strict reading of figure specs.
//!
//! An unknown field is an error, because a misspelled field that is quietly dropped gives a
//! picture that does not match what was asked.

use super::number::{Num, check_size, parse_written};
use crate::json::JsonValue;

/// Longest label accepted, in characters.
const MAX_LABEL: usize = 120;

/// One JSON object of a spec, with the place it was found for error messages.
#[derive(Clone, Debug)]
pub(super) struct Fields<'a> {
    entries: &'a [(String, JsonValue)],
    at: String,
}

impl<'a> Fields<'a> {
    /// Wraps `value`, which must be an object that only uses `allowed` names, each once.
    pub(super) fn new(value: &'a JsonValue, at: &str, allowed: &[&str]) -> Result<Self, String> {
        let entries = value
            .as_object()
            .ok_or_else(|| format!("{at} must be a JSON object"))?;
        for (i, (key, _)) in entries.iter().enumerate() {
            if !allowed.contains(&key.as_str()) {
                return Err(format!(
                    "{at} has an unknown field \"{}\"; the fields are: {}",
                    clean(key).chars().take(40).collect::<String>(),
                    allowed.join(", ")
                ));
            }
            if entries[..i].iter().any(|(k, _)| k == key) {
                return Err(format!("{at} has \"{key}\" twice"));
            }
        }
        Ok(Self {
            entries,
            at: at.to_owned(),
        })
    }

    /// The raw value, treating `null` as absent.
    pub(super) fn raw(&self, key: &str) -> Option<&'a JsonValue> {
        self.entries
            .iter()
            .find(|(k, v)| k == key && *v != JsonValue::Null)
            .map(|(_, v)| v)
    }

    pub(super) fn has(&self, key: &str) -> bool {
        self.raw(key).is_some()
    }

    fn name(&self, key: &str) -> String {
        format!("\"{key}\" in {}", self.at)
    }

    pub(super) fn num(&self, key: &str) -> Result<Option<Num>, String> {
        self.raw(key)
            .map(|v| number(v, &self.name(key)))
            .transpose()
    }

    pub(super) fn need_num(&self, key: &str) -> Result<Num, String> {
        self.num(key)?
            .ok_or_else(|| format!("{} is missing", self.name(key)))
    }

    /// A positive length.
    pub(super) fn length(&self, key: &str) -> Result<Option<f64>, String> {
        match self.num(key)? {
            Some(n) if n.value <= 0.0 => Err(format!("{} must be more than 0", self.name(key))),
            n => Ok(n.map(|n| n.value)),
        }
    }

    /// A whole number in `low..=high`.
    pub(super) fn count(&self, key: &str, low: u32, high: u32) -> Result<Option<u32>, String> {
        self.raw(key)
            .map(|v| whole(v, &self.name(key), low, high))
            .transpose()
    }

    pub(super) fn need_count(&self, key: &str, low: u32, high: u32) -> Result<u32, String> {
        self.count(key, low, high)?
            .ok_or_else(|| format!("{} is missing", self.name(key)))
    }

    /// Cleaned text, or an empty string when absent.
    pub(super) fn text(&self, key: &str) -> Result<String, String> {
        self.raw(key)
            .map_or(Ok(String::new()), |v| label(v, &self.name(key)))
    }

    pub(super) fn need_text(&self, key: &str) -> Result<String, String> {
        let text = self.text(key)?;
        if text.is_empty() {
            return Err(format!("{} is missing", self.name(key)));
        }
        Ok(text)
    }

    pub(super) fn flag(&self, key: &str) -> Result<Option<bool>, String> {
        self.raw(key)
            .map(|v| {
                v.as_bool()
                    .ok_or_else(|| format!("{} must be true or false", self.name(key)))
            })
            .transpose()
    }

    /// One of a fixed list of words, defaulting to the first.
    pub(super) fn choice(
        &self,
        key: &str,
        options: &[&'static str],
    ) -> Result<&'static str, String> {
        let text = self.text(key)?;
        if text.is_empty() {
            return Ok(options[0]);
        }
        options
            .iter()
            .find(|o| o.eq_ignore_ascii_case(&text))
            .copied()
            .ok_or_else(|| format!("{} must be one of: {}", self.name(key), options.join(", ")))
    }

    /// A list with at most `max` items. Absent reads as empty.
    pub(super) fn list(&self, key: &str, max: usize) -> Result<&'a [JsonValue], String> {
        let Some(value) = self.raw(key) else {
            return Ok(&[]);
        };
        let items = value
            .as_array()
            .ok_or_else(|| format!("{} must be a list", self.name(key)))?;
        if items.len() > max {
            return Err(format!(
                "{} has {} items; the limit is {max}",
                self.name(key),
                items.len()
            ));
        }
        Ok(items)
    }

    pub(super) fn need_list(&self, key: &str, max: usize) -> Result<&'a [JsonValue], String> {
        let items = self.list(key, max)?;
        if items.is_empty() {
            return Err(format!("{} is missing or empty", self.name(key)));
        }
        Ok(items)
    }

    /// A `[x, y]` pair.
    pub(super) fn pair(&self, key: &str) -> Result<Option<(Num, Num)>, String> {
        self.raw(key).map(|v| pair(v, &self.name(key))).transpose()
    }

    pub(super) fn need_pair(&self, key: &str) -> Result<(Num, Num), String> {
        self.pair(key)?
            .ok_or_else(|| format!("{} is missing", self.name(key)))
    }

    /// An axis range `[low, high]` with low below high.
    pub(super) fn range(&self, key: &str) -> Result<Option<(f64, f64)>, String> {
        let Some((low, high)) = self.pair(key)? else {
            return Ok(None);
        };
        if low.value >= high.value {
            return Err(format!("{} must go from low to high", self.name(key)));
        }
        Ok(Some((low.value, high.value)))
    }
}

pub(super) fn number(value: &JsonValue, name: &str) -> Result<Num, String> {
    match value {
        JsonValue::Number(n) => check_size(n.as_f64())
            .map(Num::plain)
            .map_err(|e| format!("{name} {e}")),
        JsonValue::String(s) => parse_written(s).map_err(|e| format!("{name}: {e}")),
        _ => Err(format!("{name} must be a number")),
    }
}

pub(super) fn whole(value: &JsonValue, name: &str, low: u32, high: u32) -> Result<u32, String> {
    let n = number(value, name)?.value;
    if n.fract() != 0.0 || n < f64::from(low) || n > f64::from(high) {
        return Err(format!(
            "{name} must be a whole number from {low} to {high}"
        ));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(n as u32)
}

pub(super) fn pair(value: &JsonValue, name: &str) -> Result<(Num, Num), String> {
    match value.as_array() {
        Some([a, b]) => Ok((number(a, name)?, number(b, name)?)),
        _ => Err(format!("{name} must be two numbers, as in [2, 3]")),
    }
}

/// Reads a label. Plain numbers are accepted, because `"label": 5` is a common way to write one.
pub(super) fn label(value: &JsonValue, name: &str) -> Result<String, String> {
    let text = match value {
        JsonValue::String(s) => clean(s),
        JsonValue::Number(n) => super::number::show(n.as_f64()),
        _ => return Err(format!("{name} must be text")),
    };
    if text.chars().count() > MAX_LABEL {
        return Err(format!(
            "{name} is longer than {MAX_LABEL} characters; shorten it"
        ));
    }
    Ok(text)
}

/// Collapses whitespace and drops characters that are invalid in XML or that can reorder text.
pub(super) fn clean(raw: &str) -> String {
    raw.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| {
                    !c.is_control()
                        && !matches!(
                            u32::from(*c),
                            0x202A..=0x202E | 0x2066..=0x2069 | 0xFFFE | 0xFFFF | 0xFDD0..=0xFDEF
                        )
                })
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
