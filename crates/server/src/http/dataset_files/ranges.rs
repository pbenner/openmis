//! One bounded byte range. Multipart ranges are outside this public contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Selection {
    pub start: u64,
    pub end: u64,
    pub partial: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RangeError {
    Invalid,
    Unsatisfied,
}
pub(super) fn select(
    length: u64,
    range: Option<&str>,
    if_range: Option<&str>,
    etag: &str,
) -> Result<Selection, RangeError> {
    let full = Selection {
        start: 0,
        end: length,
        partial: false,
    };
    let Some(range) = range else { return Ok(full) };
    if range.len() > 128 {
        return Err(RangeError::Invalid);
    }
    let text = range.strip_prefix("bytes=").ok_or(RangeError::Invalid)?;
    if text.contains(',') {
        return Err(RangeError::Unsatisfied);
    }
    let (first, last) = text.split_once('-').ok_or(RangeError::Invalid)?;
    let number = |s: &str| {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            Err(RangeError::Invalid)
        } else {
            s.parse::<u64>().map_err(|_| RangeError::Unsatisfied)
        }
    };
    let first = if first.is_empty() {
        None
    } else {
        Some(number(first)?)
    };
    let last = if last.is_empty() {
        None
    } else {
        Some(number(last)?)
    };
    if first.is_none() && last.is_none() {
        return Err(RangeError::Invalid);
    }
    // Only the exact strong file ETag authorizes reuse of an old partial version.
    if if_range.is_some_and(|known| known != etag) {
        return Ok(full);
    }
    if length == 0 {
        return Err(RangeError::Unsatisfied);
    }
    let (start, end) = match (first, last) {
        (None, Some(0)) => return Err(RangeError::Unsatisfied),
        (None, Some(suffix)) => (length.saturating_sub(suffix), length),
        (Some(start), end) => {
            if start >= length || end.is_some_and(|end| end < start) {
                return Err(RangeError::Unsatisfied);
            }
            (
                start,
                end.map_or(length, |end| end.saturating_add(1).min(length)),
            )
        }
        _ => return Err(RangeError::Invalid),
    };
    Ok(Selection {
        start,
        end,
        partial: true,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_open_suffix_clipped_empty_and_conditional_ranges() {
        assert_eq!(
            select(25, None, None, "etag").unwrap(),
            Selection {
                start: 0,
                end: 25,
                partial: false
            }
        );
        for (text, start, end) in [
            ("bytes=2-5", 2, 6),
            ("bytes=20-", 20, 25),
            ("bytes=-4", 21, 25),
            ("bytes=-99", 0, 25),
            ("bytes=0-99", 0, 25),
        ] {
            assert_eq!(
                select(25, Some(text), None, "etag").unwrap(),
                Selection {
                    start,
                    end,
                    partial: true
                }
            );
        }
        for text in ["bytes=25-", "bytes=-0", "bytes=9-3", "bytes=0-1,4-5"] {
            assert_eq!(
                select(25, Some(text), None, "etag"),
                Err(RangeError::Unsatisfied)
            );
        }
        for text in [
            "items=0-1",
            "bytes=-",
            "bytes= 0-1",
            "bytes=0--1",
            "bytes=x-5",
        ] {
            assert_eq!(
                select(25, Some(text), None, "etag"),
                Err(RangeError::Invalid)
            );
        }
        assert_eq!(
            select(0, Some("bytes=0-"), None, "etag"),
            Err(RangeError::Unsatisfied)
        );
        assert_eq!(select(0, None, None, "etag").unwrap().end, 0);
        assert!(
            !select(25, Some("bytes=2-3"), Some("old"), "etag")
                .unwrap()
                .partial
        );
        assert!(
            select(25, Some("bytes=2-3"), Some("etag"), "etag")
                .unwrap()
                .partial
        );
    }
}
