//! Date ranges and trend buckets on the reporting clock, with Carbon's calendar arithmetic:
//! ends at `.999999`, ISO weeks, month arithmetic clamped to the month's end.

use laravel::time::civil::{self, Date, DateTime, ISOWeekDate, Weekday};
use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp, ToSpan, ZonedDateTime};

use crate::config::MetricsConfig;
use crate::error::MetricsError;
use crate::{Period, Unit};

/// The application's clock (a test can move it), or the system's outside an application, where
/// `laravel::now()` would panic.
pub(crate) fn clock_now() -> Timestamp {
    match laravel::context::Context::current() {
        Some(_) => laravel::now().timestamp(),
        None => Timestamp::now(),
    }
}

/// The storage clock: Laravel Rust stores every timestamp in UTC.
pub(crate) const STORAGE_TIMEZONE: &str = "UTC";

/// A [`Period`] resolved on a reporting clock: the current window and the one it's compared
/// against.
///
/// ```ignore
/// let (start, end) = DateRange::new(Period::LastMonth).timezone("Europe/Bratislava").current()?;
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateRange {
    period: Period,
    start: Option<String>,
    end: Option<String>,
    timezone: Option<String>,
    /// The instant "now" means, when a calculation pinned one.
    now: Option<Timestamp>,
}

impl DateRange {
    /// `period`, on the configured reporting clock.
    pub const fn new(period: Period) -> Self {
        Self {
            period,
            start: None,
            end: None,
            timezone: None,
            now: None,
        }
    }

    /// An explicit window. The bounds are wall-clock times on the reporting clock: `2026-01-31`,
    /// `2026-01-31 18:00[:00[.f]]`, with `T` or a space, optionally with `Z` or an offset. An end
    /// without a time means the whole of that day. A missing bound means now.
    pub fn custom(start: Option<&str>, end: Option<&str>) -> Self {
        Self {
            period: Period::Custom,
            start: start.map(str::to_owned),
            end: end.map(str::to_owned),
            timezone: None,
            now: None,
        }
    }

    /// Resolves the range in `timezone` instead of the configured one; blank means UTC.
    #[must_use]
    pub fn timezone(mut self, timezone: Option<&str>) -> Self {
        self.timezone = timezone.map(str::to_owned);
        self
    }

    /// Resolves the range against `now` instead of reading the clock on every resolution: one
    /// calculation pins it, so its filter, buckets and axis agree on the window.
    #[must_use]
    pub(crate) const fn at(mut self, now: Option<Timestamp>) -> Self {
        self.now = now;
        self
    }

    /// The period.
    pub const fn period(&self) -> Period {
        self.period
    }

    /// The reporting timezone's name.
    pub fn timezone_name(&self) -> String {
        reporting_timezone(self.timezone.as_deref())
    }

    /// The current window, both ends inclusive.
    ///
    /// # Errors
    ///
    /// [`MetricsError::InvalidRange`] for [`Period::All`] or an unreadable custom bound, and
    /// [`MetricsError::InvalidTimezone`] for an unknown timezone.
    pub fn current(&self) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        self.resolve(false)
    }

    /// The window the current one is compared against.
    ///
    /// # Errors
    ///
    /// As [`current`](Self::current).
    pub fn previous(&self) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        self.resolve(true)
    }

    /// A window's bounds as the timestamps a query compares stored rows with: from the start of
    /// its first second to the last microsecond of its last one. PHP binds whole seconds against
    /// whole-second columns; Laravel Rust stores microseconds, so a row at `23:59:59.5` must still
    /// fall in the window that ends at `23:59:59`.
    pub(crate) fn storage_bounds(&self, previous: bool) -> Result<(Timestamp, Timestamp), MetricsError> {
        let (start, end) = self.resolve(previous)?;
        Ok((whole_second(start.timestamp()), end_of_second(end.timestamp())))
    }

    fn resolve(&self, previous: bool) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        let tz = zone(&self.timezone_name())?;
        let now = self.now.unwrap_or_else(clock_now).to_zoned_datetime(tz.clone());
        let clock = Clock { tz };

        let base = |days: i64| clock.sub_days(&now, days);

        match self.period {
            Period::Days7 | Period::Days14 | Period::Days30 | Period::Days60 | Period::Days90 | Period::Days365 => {
                let days: i64 = self.period.as_str().parse().unwrap_or(0);
                if previous {
                    Ok((base(days * 2)?, Clock::sub_second(&base(days)?)?))
                } else {
                    Ok((base(days)?, now.clone()))
                }
            }
            Period::Yesterday => clock.whole_day(&base(if previous { 2 } else { 1 })?),
            Period::Today => clock.whole_day(&if previous { base(1)? } else { now.clone() }),
            Period::WeekToDate => {
                let moment = if previous { base(7)? } else { now.clone() };
                Ok((clock.start_of_week(&moment)?, moment))
            }
            Period::MonthToDate => {
                let moment = if previous {
                    clock.sub_months(&now, 1)?
                } else {
                    now.clone()
                };
                Ok((clock.start_of_month(&moment)?, moment))
            }
            Period::QuarterToDate => {
                let quarter = clock.start_of_quarter(&now)?;
                if previous {
                    Ok((clock.sub_months(&quarter, 3)?, clock.sub_months(&now, 3)?))
                } else {
                    Ok((quarter, now.clone()))
                }
            }
            Period::YearToDate => {
                let moment = if previous {
                    clock.sub_months(&now, 12)?
                } else {
                    now.clone()
                };
                Ok((clock.start_of_year(&moment)?, moment))
            }
            Period::ThisWeek => clock.whole_week(&if previous { base(7)? } else { now.clone() }),
            Period::LastWeek => clock.whole_week(&base(if previous { 14 } else { 7 })?),
            Period::ThisMonth => clock.whole_month(&clock.sub_months(&now, i64::from(previous))?),
            Period::LastMonth => clock.whole_month(&clock.sub_months(&now, if previous { 2 } else { 1 })?),
            Period::ThisQuarter => {
                let quarter = clock.start_of_quarter(&now)?;
                clock.whole_quarter(&clock.sub_months(&quarter, if previous { 3 } else { 0 })?)
            }
            Period::LastQuarter => {
                let quarter = clock.start_of_quarter(&now)?;
                clock.whole_quarter(&clock.sub_months(&quarter, if previous { 6 } else { 3 })?)
            }
            Period::ThisYear => clock.whole_year(&clock.sub_months(&now, if previous { 12 } else { 0 })?),
            Period::LastYear => clock.whole_year(&clock.sub_months(&now, if previous { 24 } else { 12 })?),
            Period::Custom => self.custom_window(&clock, &now, previous),
            Period::All => Err(MetricsError::InvalidRange(Period::All.as_str().to_owned())),
        }
    }

    /// The custom window. Its previous window has the same wall-clock length and ends one
    /// second before it starts, measured on the wall clock so a daylight-saving change inside
    /// either window doesn't move it by an hour.
    fn custom_window(
        &self,
        clock: &Clock,
        now: &ZonedDateTime,
        previous: bool,
    ) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        let start = clock.parse_bound(self.start.as_deref(), now)?;
        let end = clock.parse_bound(self.end.as_deref(), now)?;
        let end = if self.end.as_deref().is_some_and(is_date_only) {
            clock.end_of_day(&end)?
        } else {
            end
        };

        if !previous {
            return Ok((start, end));
        }

        let start_wall = wall_clock(&start);
        let length = wall_clock(&end).duration_since(start_wall).as_secs();
        let before = |seconds: i64| {
            start_wall
                .checked_sub(SignedDuration::from_secs(seconds))
                .map_err(|_| invalid_range(self.start.as_deref()))
                .and_then(|wall| clock.at(wall))
        };
        Ok((before(length + 1)?, before(1)?))
    }
}

/// The reporting timezone's name: the override (blank means UTC), else `metrics.timezone`, else
/// UTC.
pub(crate) fn reporting_timezone(timezone: Option<&str>) -> String {
    match timezone {
        Some(zone) if !zone.trim().is_empty() => zone.to_owned(),
        Some(_) => STORAGE_TIMEZONE.to_owned(),
        None => MetricsConfig::current()
            .timezone()
            .unwrap_or(STORAGE_TIMEZONE)
            .to_owned(),
    }
}

/// The timezone named `name`.
pub(crate) fn zone(name: &str) -> Result<TimeZone, MetricsError> {
    TimeZone::get(name).map_err(|_| MetricsError::InvalidTimezone(name.to_owned()))
}

/// `timestamp` without its fraction of a second.
fn whole_second(timestamp: Timestamp) -> Timestamp {
    Timestamp::from_second(timestamp.as_second()).unwrap_or(timestamp)
}

/// The last microsecond of `timestamp`'s second.
fn end_of_second(timestamp: Timestamp) -> Timestamp {
    let second = whole_second(timestamp);
    second
        .checked_add(laravel::time::SignedDuration::from_micros(999_999))
        .unwrap_or(second)
}

/// The wall-clock time, without its fraction of a second (PHP formats `Y-m-d H:i:s`).
fn wall_clock(moment: &ZonedDateTime) -> DateTime {
    moment
        .datetime()
        .with()
        .subsec_nanosecond(0)
        .build()
        .unwrap_or_else(|_| moment.datetime())
}

fn invalid_range(bound: Option<&str>) -> MetricsError {
    MetricsError::InvalidRange(bound.unwrap_or_default().to_owned())
}

/// Whether a bound names a calendar date and no time of day.
fn is_date_only(bound: &str) -> bool {
    let bound = bound.trim();
    bound.len() == 10 && parse_date(bound).is_some()
}

/// `YYYY-MM-DD`.
fn parse_date(text: &str) -> Option<Date> {
    let mut parts = text.splitn(3, '-');
    let year = number::<i16>(parts.next()?, 4)?;
    let month = number::<i8>(parts.next()?, 2)?;
    let day = number::<i8>(parts.next()?, 2)?;
    Date::new(year, month, day).ok()
}

/// A run of exactly `digits` ASCII digits.
fn number<T: std::str::FromStr>(text: &str, digits: usize) -> Option<T> {
    (text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// A bound: a wall-clock time and the UTC offset it carries, if any.
fn parse_datetime(text: &str) -> Option<(DateTime, Option<i32>)> {
    let text = text.trim();
    let date = parse_date(text.get(..10)?)?;
    let rest = &text[10..];
    if rest.is_empty() {
        return Some((date.at(0, 0, 0, 0), None));
    }
    let rest = rest.strip_prefix(['T', 't', ' '])?;

    let (time, offset) = split_offset(rest)?;
    let mut fields = time.splitn(3, ':');
    let hour = number::<i8>(fields.next()?, 2)?;
    let minute = number::<i8>(fields.next()?, 2)?;
    let (second, nanos) = match fields.next() {
        None => (0, 0),
        Some(seconds) => {
            let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
            let second = number::<i8>(whole, 2)?;
            if !fraction.bytes().all(|byte| byte.is_ascii_digit()) || fraction.len() > 9 {
                return None;
            }
            let nanos = if fraction.is_empty() {
                0
            } else {
                format!("{fraction:0<9}").parse::<i32>().ok()?
            };
            (second, nanos)
        }
    };
    let datetime = DateTime::from_parts(date, civil::Time::new(hour, minute, second, nanos).ok()?);
    Some((datetime, offset))
}

/// Splits `HH:MM[:SS[.f]]` from a trailing `Z` or `±HH:MM` / `±HHMM` offset, in seconds.
fn split_offset(text: &str) -> Option<(&str, Option<i32>)> {
    if let Some(time) = text.strip_suffix(['Z', 'z']) {
        return Some((time, Some(0)));
    }
    let Some(index) = text.rfind(['+', '-']) else {
        return Some((text, None));
    };
    let (time, offset) = text.split_at(index);
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let digits: String = offset[1..].chars().filter(|character| *character != ':').collect();
    // ASCII digits only, so the byte slices below stay on character boundaries.
    if digits.len() != 4 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let hours = number::<i32>(&digits[..2], 2)?;
    let minutes = number::<i32>(&digits[2..], 2)?;
    Some((time, Some(sign * (hours * 3600 + minutes * 60))))
}

/// Carbon's wall-clock calendar arithmetic in one timezone.
pub(crate) struct Clock {
    pub(crate) tz: TimeZone,
}

impl Clock {
    /// The moment `wall` names on this clock: a time skipped by a daylight-saving change moves
    /// forward, and a repeated one takes its first occurrence, as PHP does.
    pub(crate) fn at(&self, wall: DateTime) -> Result<ZonedDateTime, MetricsError> {
        wall.to_zoned_datetime(self.tz.clone())
            .map_err(|_| MetricsError::InvalidRange(wall.to_string()))
    }

    fn parse_bound(&self, bound: Option<&str>, now: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        let Some(bound) = bound else {
            return Ok(now.clone());
        };
        let (wall, offset) = parse_datetime(bound).ok_or_else(|| invalid_range(Some(bound)))?;
        match offset {
            None => self.at(wall),
            Some(seconds) => {
                let offset =
                    laravel::time::tz::Offset::from_seconds(seconds).map_err(|_| invalid_range(Some(bound)))?;
                let timestamp = offset.to_timestamp(wall).map_err(|_| invalid_range(Some(bound)))?;
                Ok(timestamp.to_zoned_datetime(self.tz.clone()))
            }
        }
    }

    fn sub_days(&self, moment: &ZonedDateTime, days: i64) -> Result<ZonedDateTime, MetricsError> {
        self.shift(moment, days.days().negate())
    }

    /// Calendar months back, the day clamped to the month's end (`WithoutOverflow`).
    fn sub_months(&self, moment: &ZonedDateTime, months: i64) -> Result<ZonedDateTime, MetricsError> {
        if months == 0 {
            return Ok(moment.clone());
        }
        self.shift(moment, months.months().negate())
    }

    fn shift(&self, moment: &ZonedDateTime, span: laravel::time::Span) -> Result<ZonedDateTime, MetricsError> {
        let wall = moment
            .datetime()
            .checked_add(span)
            .map_err(|_| MetricsError::InvalidRange(moment.to_string()))?;
        self.at(wall)
    }

    fn sub_second(moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        moment
            .checked_sub(SignedDuration::from_secs(1))
            .map_err(|_| MetricsError::InvalidRange(moment.to_string()))
    }

    pub(crate) fn start_of_day(&self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        self.at(moment.date().at(0, 0, 0, 0))
    }

    pub(crate) fn end_of_day(&self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        self.at(moment.date().at(23, 59, 59, 999_999_000))
    }

    fn whole_day(&self, moment: &ZonedDateTime) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        Ok((self.start_of_day(moment)?, self.end_of_day(moment)?))
    }

    pub(crate) fn start_of_week(&self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        let offset = i64::from(moment.date().weekday().to_monday_zero_offset());
        self.at(shift_date(moment.date(), -offset)?.at(0, 0, 0, 0))
    }

    fn whole_week(&self, moment: &ZonedDateTime) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        let offset = i64::from(moment.date().weekday().to_monday_zero_offset());
        let sunday = shift_date(moment.date(), 6 - offset)?;
        Ok((
            self.start_of_week(moment)?,
            self.at(sunday.at(23, 59, 59, 999_999_000))?,
        ))
    }

    pub(crate) fn start_of_month(&self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        self.at(moment.date().first_of_month().at(0, 0, 0, 0))
    }

    fn whole_month(&self, moment: &ZonedDateTime) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        Ok((
            self.start_of_month(moment)?,
            self.at(moment.date().last_of_month().at(23, 59, 59, 999_999_000))?,
        ))
    }

    fn start_of_quarter(&self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        let date = moment.date();
        let month = (date.month() - 1) / 3 * 3 + 1;
        let first = Date::new(date.year(), month, 1).map_err(|_| MetricsError::InvalidRange(date.to_string()))?;
        self.at(first.at(0, 0, 0, 0))
    }

    fn whole_quarter(&self, moment: &ZonedDateTime) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        let start = self.start_of_quarter(moment)?;
        let last_month = start
            .date()
            .checked_add(2.months())
            .map_err(|_| MetricsError::InvalidRange(start.to_string()))?;
        Ok((start, self.at(last_month.last_of_month().at(23, 59, 59, 999_999_000))?))
    }

    pub(crate) fn start_of_year(&self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        self.at(moment.date().first_of_year().at(0, 0, 0, 0))
    }

    fn whole_year(&self, moment: &ZonedDateTime) -> Result<(ZonedDateTime, ZonedDateTime), MetricsError> {
        Ok((
            self.start_of_year(moment)?,
            self.at(moment.date().last_of_year().at(23, 59, 59, 999_999_000))?,
        ))
    }
}

fn shift_date(date: Date, days: i64) -> Result<Date, MetricsError> {
    date.checked_add(days.days())
        .map_err(|_| MetricsError::InvalidRange(date.to_string()))
}

impl Unit {
    /// The bucket key of `moment`, on its own clock. It agrees character for character with the
    /// SQL each driver's [`QueryExpression`](crate::QueryExpression) emits.
    pub fn format(self, moment: &ZonedDateTime) -> String {
        match self {
            Self::Minute => moment.strftime("%Y-%m-%d %H:%M:00").to_string(),
            Self::Hour => moment.strftime("%Y-%m-%d %H:00").to_string(),
            Self::Day => moment.strftime("%Y-%m-%d").to_string(),
            Self::Week => {
                let week = moment.date().iso_week_date();
                format!("{:04}-{:02}", week.year(), week.week())
            }
            Self::Month => moment.strftime("%Y-%m").to_string(),
            Self::Year => moment.strftime("%Y").to_string(),
        }
    }

    /// The first instant of the bucket holding `moment`, on its own clock. Weeks start on
    /// Monday.
    ///
    /// # Errors
    ///
    /// [`MetricsError::InvalidRange`] when the moment is out of range.
    pub fn start_of_bucket(self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        let clock = Clock {
            tz: moment.time_zone().clone(),
        };
        let datetime = moment.datetime();
        // Minutes and hours are cut on the instant, so a repeated hour keeps its own offset.
        let cut = |seconds: i64| {
            moment
                .checked_sub(SignedDuration::new(seconds, datetime.subsec_nanosecond()))
                .map_err(|_| MetricsError::InvalidRange(moment.to_string()))
        };
        match self {
            Self::Minute => cut(i64::from(datetime.second())),
            Self::Hour => cut(i64::from(datetime.minute()) * 60 + i64::from(datetime.second())),
            Self::Day => clock.start_of_day(moment),
            Self::Week => clock.start_of_week(moment),
            Self::Month => clock.start_of_month(moment),
            Self::Year => clock.start_of_year(moment),
        }
    }

    /// The next bucket's start: minutes and hours on the instant, the rest on the calendar.
    pub(crate) fn step(self, moment: &ZonedDateTime) -> Result<ZonedDateTime, MetricsError> {
        let clock = Clock {
            tz: moment.time_zone().clone(),
        };
        match self {
            Self::Minute => moment
                .checked_add(SignedDuration::from_mins(1))
                .map_err(|_| out_of_range(moment)),
            Self::Hour => moment
                .checked_add(SignedDuration::from_hours(1))
                .map_err(|_| out_of_range(moment)),
            Self::Day => clock.shift(moment, 1.day()),
            Self::Week => clock.shift(moment, 1.week()),
            Self::Month => clock.shift(moment, 1.month()),
            Self::Year => clock.shift(moment, 1.year()),
        }
    }

    /// A bucket key read back as a wall-clock time: the bucket's start, or its last instant
    /// when `end` is set.
    ///
    /// # Errors
    ///
    /// [`MetricsError::InvalidRange`] for a key this unit doesn't write.
    pub fn parse(self, key: &str, end: bool) -> Result<DateTime, MetricsError> {
        let invalid = || MetricsError::InvalidRange(key.to_owned());
        let start = match self {
            Self::Minute => {
                let (datetime, offset) = parse_datetime(key).ok_or_else(invalid)?;
                (offset.is_none() && key.len() == 19 && key.ends_with(":00")).then_some(datetime)
            }
            Self::Hour => key
                .strip_suffix(":00")
                .filter(|_| key.len() == 16)
                .and_then(|hour| parse_datetime(&format!("{hour}:00:00")))
                .map(|(datetime, _)| datetime),
            Self::Day => (key.len() == 10)
                .then(|| parse_date(key))
                .flatten()
                .map(|date| date.at(0, 0, 0, 0)),
            Self::Week => key
                .split_once('-')
                .and_then(|(year, week)| Some((year.parse::<i16>().ok()?, week.parse::<i16>().ok()?)))
                .and_then(|(year, week)| iso_week_monday(year, week))
                .map(|date| date.at(0, 0, 0, 0)),
            Self::Month => key
                .split_once('-')
                .filter(|_| key.len() == 7)
                .and_then(|(year, month)| Date::new(number(year, 4)?, number(month, 2)?, 1).ok())
                .map(|date| date.at(0, 0, 0, 0)),
            Self::Year => number::<i16>(key, 4)
                .and_then(|year| Date::new(year, 1, 1).ok())
                .map(|date| date.at(0, 0, 0, 0)),
        }
        .ok_or_else(invalid)?;

        if !end {
            return Ok(start);
        }
        let last = |date: Date| date.at(23, 59, 59, 999_999_000);
        Ok(match self {
            Self::Minute => start
                .with()
                .second(59)
                .subsec_nanosecond(999_999_000)
                .build()
                .map_err(|_| invalid())?,
            Self::Hour => start
                .with()
                .minute(59)
                .second(59)
                .subsec_nanosecond(999_999_000)
                .build()
                .map_err(|_| invalid())?,
            Self::Day => last(start.date()),
            Self::Week => last(start.date().checked_add(6.days()).map_err(|_| invalid())?),
            Self::Month => last(start.date().last_of_month()),
            Self::Year => last(start.date().last_of_year()),
        })
    }
}

/// The Monday of ISO week `week` of `year`; a week past the year's last runs on into the next
/// year, as PHP's `setISODate()` does.
fn iso_week_monday(year: i16, week: i16) -> Option<Date> {
    let first = ISOWeekDate::new(year, 1, Weekday::Monday).ok()?.date();
    first.checked_add((i64::from(week) - 1).weeks()).ok()
}

fn out_of_range(moment: &ZonedDateTime) -> MetricsError {
    MetricsError::InvalidRange(moment.to_string())
}
