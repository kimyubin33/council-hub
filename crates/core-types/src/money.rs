use core::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// A nonnegative, whole number of Korean won. Debits and credits carry
/// direction separately. The JSON and PostgreSQL representations are integers.
///
/// ```compile_fail
/// use core_types::Money;
/// let price = Money::new(19.99);
/// ```
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "i64", into = "i64")]
pub struct Money(i64);

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum MoneyError {
    Negative,
    Overflow,
    InvalidFormat,
}

impl fmt::Display for MoneyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Negative => "금액은 0원 이상이어야 합니다.",
            Self::Overflow => "금액이 저장 가능한 범위를 넘습니다.",
            Self::InvalidFormat => "금액을 원 단위 정수로 입력하세요.",
        })
    }
}

impl std::error::Error for MoneyError {}

impl Money {
    pub const ZERO: Self = Self(0);

    pub const fn new(won: i64) -> Result<Self, MoneyError> {
        if won < 0 {
            Err(MoneyError::Negative)
        } else {
            Ok(Self(won))
        }
    }

    pub const fn won(self) -> i64 {
        self.0
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, MoneyError> {
        self.0
            .checked_add(rhs.0)
            .map(Self)
            .ok_or(MoneyError::Overflow)
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, MoneyError> {
        let result = self.0.checked_sub(rhs.0).ok_or(MoneyError::Overflow)?;
        Self::new(result)
    }

    pub fn checked_mul(self, quantity: u32) -> Result<Self, MoneyError> {
        self.0
            .checked_mul(i64::from(quantity))
            .map(Self)
            .ok_or(MoneyError::Overflow)
    }
}

impl TryFrom<i64> for Money {
    type Error = MoneyError;

    fn try_from(won: i64) -> Result<Self, MoneyError> {
        Self::new(won)
    }
}

impl From<Money> for i64 {
    fn from(value: Money) -> Self {
        value.won()
    }
}

/// Accept `1250000`, `1,250,000`, or either followed by 원. Never discard
/// arbitrary characters: removing a decimal point or minus sign changes value.
impl FromStr for Money {
    type Err = MoneyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let input = input.trim();
        let digits = input.strip_suffix('원').unwrap_or(input).trim_end();
        if digits.starts_with(['-', '−']) {
            return Err(MoneyError::Negative);
        }
        if digits.contains(',') {
            for (i, group) in digits.split(',').enumerate() {
                if (i == 0 && !(1..=3).contains(&group.len())) || (i > 0 && group.len() != 3) {
                    return Err(MoneyError::InvalidFormat);
                }
            }
        }
        if digits.is_empty() {
            return Err(MoneyError::InvalidFormat);
        }
        let mut won = 0_i64;
        for byte in digits.bytes().filter(|b| *b != b',') {
            if !byte.is_ascii_digit() {
                return Err(MoneyError::InvalidFormat);
            }
            won = won
                .checked_mul(10)
                .and_then(|total| total.checked_add(i64::from(byte - b'0')))
                .ok_or(MoneyError::Overflow)?;
        }
        Ok(Self(won))
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.0.to_string();
        for (i, digit) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                f.write_str(",")?;
            }
            write!(f, "{digit}")?;
        }
        f.write_str("원")
    }
}
