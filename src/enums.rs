//! The PHP twin's enums: the [`Period`] a metric covers, the trend bucket [`Unit`] and PHP's
//! [`RoundingMode`].

use std::fmt;
use std::str::FromStr;

use enums_for_rust_laravel::Helpers;
use package_toolkit_for_rust_laravel::translation;
use serde::{Deserialize, Serialize};

use crate::error::MetricsError;

/// The date range a metric covers. Its value (`7`, `WTD`, `THIS_MONTH`, …) is the PHP twin's
/// wire token, and its label goes through the application's JSON language lines, like `__()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[helpers(label_with = period_label)]
pub enum Period {
    /// The last 7 days, up to now.
    #[serde(rename = "7")]
    Days7,
    /// The last 14 days, up to now.
    #[serde(rename = "14")]
    Days14,
    /// The last 30 days, up to now.
    #[serde(rename = "30")]
    Days30,
    /// The last 60 days, up to now.
    #[serde(rename = "60")]
    Days60,
    /// The last 90 days, up to now.
    #[serde(rename = "90")]
    Days90,
    /// The last 365 days, up to now.
    #[serde(rename = "365")]
    Days365,
    /// The whole of yesterday.
    #[serde(rename = "YESTERDAY")]
    Yesterday,
    /// The whole of today.
    #[serde(rename = "TODAY")]
    Today,
    /// From Monday to now.
    #[serde(rename = "WTD")]
    WeekToDate,
    /// From the first of the month to now.
    #[serde(rename = "MTD")]
    MonthToDate,
    /// From the start of the quarter to now.
    #[serde(rename = "QTD")]
    QuarterToDate,
    /// From January 1st to now.
    #[serde(rename = "YTD")]
    YearToDate,
    /// This ISO week, Monday to Sunday.
    #[serde(rename = "THIS_WEEK")]
    ThisWeek,
    /// Last ISO week, Monday to Sunday.
    #[serde(rename = "LAST_WEEK")]
    LastWeek,
    /// This calendar month.
    #[serde(rename = "THIS_MONTH")]
    ThisMonth,
    /// Last calendar month.
    #[serde(rename = "LAST_MONTH")]
    LastMonth,
    /// This quarter.
    #[serde(rename = "THIS_QUARTER")]
    ThisQuarter,
    /// Last quarter.
    #[serde(rename = "LAST_QUARTER")]
    LastQuarter,
    /// This calendar year.
    #[serde(rename = "THIS_YEAR")]
    ThisYear,
    /// Last calendar year.
    #[serde(rename = "LAST_YEAR")]
    LastYear,
    /// An explicit window (see [`DateRange::custom`](crate::DateRange::custom)).
    #[serde(rename = "CUSTOM")]
    Custom,
    /// Every row, unbounded.
    #[serde(rename = "ALL")]
    All,
}

impl Period {
    /// The wire token, such as `7` or `THIS_MONTH`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Days7 => "7",
            Self::Days14 => "14",
            Self::Days30 => "30",
            Self::Days60 => "60",
            Self::Days90 => "90",
            Self::Days365 => "365",
            Self::Yesterday => "YESTERDAY",
            Self::Today => "TODAY",
            Self::WeekToDate => "WTD",
            Self::MonthToDate => "MTD",
            Self::QuarterToDate => "QTD",
            Self::YearToDate => "YTD",
            Self::ThisWeek => "THIS_WEEK",
            Self::LastWeek => "LAST_WEEK",
            Self::ThisMonth => "THIS_MONTH",
            Self::LastMonth => "LAST_MONTH",
            Self::ThisQuarter => "THIS_QUARTER",
            Self::LastQuarter => "LAST_QUARTER",
            Self::ThisYear => "THIS_YEAR",
            Self::LastYear => "LAST_YEAR",
            Self::Custom => "CUSTOM",
            Self::All => "ALL",
        }
    }

    /// The English label, before translation.
    const fn english(self) -> &'static str {
        match self {
            Self::Days7 => "7 Days",
            Self::Days14 => "14 Days",
            Self::Days30 => "30 Days",
            Self::Days60 => "60 Days",
            Self::Days90 => "90 Days",
            Self::Days365 => "365 Days",
            Self::Yesterday => "Yesterday",
            Self::Today => "Today",
            Self::WeekToDate => "Week To Date",
            Self::MonthToDate => "Month To Date",
            Self::QuarterToDate => "Quarter To Date",
            Self::YearToDate => "Year To Date",
            Self::ThisWeek => "This Week",
            Self::LastWeek => "Last Week",
            Self::ThisMonth => "This Month",
            Self::LastMonth => "Last Month",
            Self::ThisQuarter => "This Quarter",
            Self::LastQuarter => "Last Quarter",
            Self::ThisYear => "This Year",
            Self::LastYear => "Last Year",
            Self::Custom => "Custom",
            Self::All => "All",
        }
    }
}

impl fmt::Display for Period {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for Period {
    type Err = MetricsError;

    /// Reads a wire token (`7`, `MTD`, `ALL`, …); anything else is
    /// [`MetricsError::InvalidRange`].
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::CASES
            .iter()
            .copied()
            .find(|period| period.as_str() == value)
            .ok_or_else(|| MetricsError::InvalidRange(value.to_owned()))
    }
}

/// `Period::label()`: the English label through the application's JSON lines.
#[allow(clippy::trivially_copy_pass_by_ref)] // The `label_with` signature.
fn period_label(period: &Period) -> String {
    translation::trans(period.english())
}

/// A trend's bucket size. Weeks are ISO weeks (Monday to Sunday, keyed `2023-09`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "UPPERCASE")]
#[helpers(label_with = unit_label)]
pub enum Unit {
    /// One minute, keyed `2023-03-10 09:58:00`.
    Minute,
    /// One hour, keyed `2023-03-10 09:00`.
    Hour,
    /// One day, keyed `2023-03-10`.
    #[default]
    Day,
    /// One ISO week, keyed by ISO year and week: `2023-10`.
    Week,
    /// One month, keyed `2023-03`.
    Month,
    /// One year, keyed `2023`.
    Year,
}

impl Unit {
    /// The wire token, such as `DAY`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minute => "MINUTE",
            Self::Hour => "HOUR",
            Self::Day => "DAY",
            Self::Week => "WEEK",
            Self::Month => "MONTH",
            Self::Year => "YEAR",
        }
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for Unit {
    type Err = MetricsError;

    /// Reads a wire token (`MINUTE` … `YEAR`); anything else is [`MetricsError::InvalidUnit`].
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::CASES
            .iter()
            .copied()
            .find(|unit| unit.as_str() == value)
            .ok_or_else(|| MetricsError::InvalidUnit(value.to_owned()))
    }
}

/// `Unit::label()`: the variant's name through the application's JSON lines.
#[allow(clippy::trivially_copy_pass_by_ref)] // The `label_with` signature.
fn unit_label(unit: &Unit) -> String {
    translation::trans(unit.name())
}

/// How a number is rounded: PHP 8.4's `RoundingMode`, case for case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoundingMode {
    /// Halves away from zero (`2.5` → `3`, `-2.5` → `-3`), PHP's default.
    #[default]
    HalfAwayFromZero,
    /// Halves towards zero (`2.5` → `2`).
    HalfTowardsZero,
    /// Halves to the even neighbour (`2.5` → `2`, `3.5` → `4`).
    HalfEven,
    /// Halves to the odd neighbour (`2.5` → `3`, `3.5` → `3`).
    HalfOdd,
    /// Always towards zero (truncation).
    TowardsZero,
    /// Always away from zero.
    AwayFromZero,
    /// Always down (floor).
    NegativeInfinity,
    /// Always up (ceiling).
    PositiveInfinity,
}

impl RoundingMode {
    /// Every mode, in PHP's declaration order.
    pub const ALL: [Self; 8] = [
        Self::HalfAwayFromZero,
        Self::HalfTowardsZero,
        Self::HalfEven,
        Self::HalfOdd,
        Self::TowardsZero,
        Self::AwayFromZero,
        Self::NegativeInfinity,
        Self::PositiveInfinity,
    ];

    /// The PHP case name, such as `HalfAwayFromZero`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::HalfAwayFromZero => "HalfAwayFromZero",
            Self::HalfTowardsZero => "HalfTowardsZero",
            Self::HalfEven => "HalfEven",
            Self::HalfOdd => "HalfOdd",
            Self::TowardsZero => "TowardsZero",
            Self::AwayFromZero => "AwayFromZero",
            Self::NegativeInfinity => "NegativeInfinity",
            Self::PositiveInfinity => "PositiveInfinity",
        }
    }
}

impl FromStr for RoundingMode {
    type Err = MetricsError;

    /// Reads a PHP case name, such as `HalfEven`.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name() == value)
            .ok_or_else(|| MetricsError::InvalidConfiguration(format!("Unknown rounding mode [{value}].")))
    }
}
