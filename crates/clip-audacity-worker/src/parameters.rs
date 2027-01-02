// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, ops::RangeInclusive, str::FromStr};

pub(crate) type Parameters = BTreeMap<String, String>;

pub(crate) fn text<'a>(params: &'a Parameters, key: &str) -> Option<&'a str> {
    params
        .get(key)
        // Audacity normalizes spaces to underscores when saving parameter names.
        .or_else(|| {
            if key.contains('_') {
                params.get(&key.replace('_', " "))
            } else {
                None
            }
        })
        .map(|value| value.trim())
}

pub(crate) fn number<T: FromStr + PartialOrd>(
    params: &Parameters,
    key: &str,
    default: T,
    range: RangeInclusive<T>,
) -> Result<T, String> {
    let Some(raw) = text(params, key) else {
        return Ok(default);
    };
    if raw.len() > 64 {
        return Err(format!("Oversized Audacity parameter {key}"));
    }
    raw.parse::<T>()
        // A localized Audacity save can use a decimal comma.
        .or_else(|_| raw.replace(',', ".").parse())
        .ok()
        .filter(|value| range.contains(value))
        .ok_or_else(|| format!("Invalid Audacity parameter {key}"))
}

pub(crate) fn boolean(params: &Parameters, key: &str, default: bool) -> Result<bool, String> {
    match text(params, key) {
        None => Ok(default),
        Some("0") => Ok(false),
        Some("1") => Ok(true),
        Some(value) if value.eq_ignore_ascii_case("false") => Ok(false),
        Some(value) if value.eq_ignore_ascii_case("true") => Ok(true),
        Some(_) => Err(format!("Invalid Audacity parameter {key}")),
    }
}
