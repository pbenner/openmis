//! Exact decimal comparison without expanding exponents or using floating point.
use super::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{cmp::Ordering, fmt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    negative: bool,
    digits: String,
    exponent: i64,
    magnitude: i64,
}
impl Number {
    /// Version-1 unsigned-byte ordering key. No exponent expansion or rounding.
    pub(super) fn index_key(&self) -> Vec<u8> {
        if self.zero() {
            return vec![1];
        }
        let mut key = vec![if self.negative { 0 } else { 2 }];
        key.extend_from_slice(&((self.magnitude as u64) ^ (1 << 63)).to_be_bytes());
        key.extend_from_slice(self.digits.as_bytes());
        key.push(0);
        if self.negative {
            for byte in &mut key[1..] {
                *byte = !*byte;
            }
        }
        key
    }
    pub fn parse(input: &str) -> Result<Self, Error> {
        if input.is_empty() {
            return Err(Error::InvalidValue);
        }
        let (mantissa, exponent) = match input.split_once(['e', 'E']) {
            Some((m, e)) => {
                let unsigned = e.strip_prefix(['+', '-']).unwrap_or(e);
                if unsigned.is_empty() || !unsigned.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Error::InvalidValue);
                }
                (m, e.parse::<i64>().map_err(|_| Error::InvalidValue)?)
            }
            None => (input, 0),
        };
        let negative = mantissa.starts_with('-');
        let unsigned = mantissa.strip_prefix('-').unwrap_or(mantissa);
        let (whole, fraction) = match unsigned.split_once('.') {
            Some((w, f)) if !f.is_empty() => (w, f),
            Some(_) => return Err(Error::InvalidValue),
            None => (unsigned, ""),
        };
        if whole.is_empty()
            || (whole.len() > 1 && whole.starts_with('0'))
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return Err(Error::InvalidValue);
        }
        let raw = format!("{whole}{fraction}");
        let digits = raw.trim_start_matches('0');
        if digits.is_empty() {
            return Ok(Self {
                negative: false,
                digits: "0".into(),
                exponent: 0,
                magnitude: 1,
            });
        }
        let trimmed = digits.trim_end_matches('0');
        let exponent = exponent
            .checked_sub(fraction.len() as i64)
            .and_then(|v| v.checked_add((digits.len() - trimmed.len()) as i64))
            .ok_or(Error::InvalidValue)?;
        let magnitude = exponent
            .checked_add(trimmed.len() as i64)
            .ok_or(Error::InvalidValue)?;
        Ok(Self {
            negative,
            digits: trimmed.into(),
            exponent,
            magnitude,
        })
    }
    pub fn integer(value: &str) -> Result<Self, Error> {
        if value.contains(['.', 'e', 'E']) {
            return Err(Error::InvalidValue);
        }
        Self::parse(value)
    }
    pub fn is_integer(&self) -> bool {
        self.exponent >= 0
    }
    pub fn as_u64(&self) -> Option<u64> {
        if self.negative || self.exponent < 0 || self.exponent > 19 {
            return None;
        }
        self.digits
            .parse::<u64>()
            .ok()?
            .checked_mul(10_u64.checked_pow(self.exponent as u32)?)
    }
    fn zero(&self) -> bool {
        self.digits == "0"
    }
}
impl Ord for Number {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.zero(), other.zero()) {
            (true, true) => return Ordering::Equal,
            (true, false) => {
                return if other.negative {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
            }
            (false, true) => {
                return if self.negative {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            _ => {}
        }
        if self.negative != other.negative {
            return other.negative.cmp(&self.negative);
        }
        let order = self.magnitude.cmp(&other.magnitude).then_with(|| {
            let count = self.digits.len().max(other.digits.len());
            self.digits
                .bytes()
                .chain(std::iter::repeat(b'0'))
                .take(count)
                .cmp(
                    other
                        .digits
                        .bytes()
                        .chain(std::iter::repeat(b'0'))
                        .take(count),
                )
        });
        if self.negative {
            order.reverse()
        } else {
            order
        }
    }
}
impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            f.write_str("-")?;
        }
        f.write_str(&self.digits)?;
        if self.exponent != 0 {
            write!(f, "e{}", self.exponent)?;
        }
        Ok(())
    }
}
impl Serialize for Number {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// Canonical search puts NaN above positive infinity and treats NaN as equal to
/// itself. These are explicit values, never JSON numeric tokens.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Real {
    NegativeInfinity,
    Finite(Number),
    PositiveInfinity,
    NaN,
}
impl Real {
    pub fn parse(value: &str) -> Result<Self, Error> {
        Ok(match value {
            "-Infinity" => Self::NegativeInfinity,
            "Infinity" => Self::PositiveInfinity,
            "NaN" => Self::NaN,
            _ => Self::Finite(Number::parse(value)?),
        })
    }
}
impl fmt::Display for Real {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeInfinity => f.write_str("-Infinity"),
            Self::PositiveInfinity => f.write_str("Infinity"),
            Self::NaN => f.write_str("NaN"),
            Self::Finite(n) => n.fmt(f),
        }
    }
}
impl Serialize for Real {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
impl<'de> Deserialize<'de> for Real {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}
