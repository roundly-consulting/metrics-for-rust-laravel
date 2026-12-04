//! The SQL date grammar trend metrics run on each database driver, and the shift that re-reads
//! a stored UTC column on the reporting clock.

use laravel::db::Driver;
use laravel::time::Timestamp;
use laravel::time::tz::TimeZone;

use crate::Unit;

/// The SQL a trend needs from one database: a column formatted into a bucket key, and a column
/// moved by a number of minutes.
pub trait QueryExpression: Send + Sync {
    /// SQL that formats `column` into `unit`'s bucket key. It must agree, character for
    /// character, with [`Unit::format`].
    fn to_sql(&self, unit: Unit, column: &str) -> String;

    /// SQL that moves the datetime `column` by `minutes` (negative moves it back).
    fn add_minutes(&self, column: &str, minutes: i64) -> String;

    /// SQL that compares the stored `column` with a `YYYY-MM-DD HH:MM:SS` UTC literal.
    fn comparable(&self, column: &str) -> String {
        column.to_owned()
    }

    /// `name` quoted as an identifier; a dotted name is quoted part by part and `*` stays bare.
    fn wrap(&self, name: &str) -> String {
        wrap_with(name, '"')
    }
}

/// SQLite: `strftime`, with the ISO week computed from the week's Thursday.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sqlite;

/// PostgreSQL: `to_char`, with `IYYY-IW` ISO weeks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Postgres;

/// MySQL and MariaDB: `date_format`, with `%x-%v` ISO weeks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mysql;

impl QueryExpression for Sqlite {
    fn to_sql(&self, unit: Unit, column: &str) -> String {
        match unit {
            Unit::Year => format!("strftime('%Y', datetime({column}))"),
            Unit::Month => format!("strftime('%Y-%m', datetime({column}))"),
            // SQLite has no ISO week: the Thursday of a week decides its ISO year, and its
            // day of the year divided into 7-day blocks is the ISO week.
            Unit::Week => {
                let thursday = format!("date({column}, '-3 days', 'weekday 4')");
                format!("strftime('%Y', {thursday}) || '-' || printf('%02d', (strftime('%j', {thursday}) - 1) / 7 + 1)")
            }
            Unit::Day => format!("strftime('%Y-%m-%d', datetime({column}))"),
            Unit::Hour => format!("strftime('%Y-%m-%d %H:00', datetime({column}))"),
            Unit::Minute => format!("strftime('%Y-%m-%d %H:%M:00', datetime({column}))"),
        }
    }

    fn add_minutes(&self, column: &str, minutes: i64) -> String {
        format!("datetime({column}, '{minutes:+} minutes')")
    }

    // Laravel Rust stores `2026-01-01T09:00:00+00:00`: `datetime()` makes it comparable.
    fn comparable(&self, column: &str) -> String {
        format!("datetime({column})")
    }
}

impl QueryExpression for Postgres {
    fn to_sql(&self, unit: Unit, column: &str) -> String {
        let format = match unit {
            Unit::Minute => "YYYY-MM-DD HH24:MI:00",
            Unit::Hour => "YYYY-MM-DD HH24:00",
            Unit::Day => "YYYY-MM-DD",
            Unit::Week => "IYYY-IW",
            Unit::Month => "YYYY-MM",
            Unit::Year => "YYYY",
        };
        format!("to_char({column}, '{format}')")
    }

    fn add_minutes(&self, column: &str, minutes: i64) -> String {
        format!("({column} + interval '{minutes} minutes')")
    }
}

impl QueryExpression for Mysql {
    fn to_sql(&self, unit: Unit, column: &str) -> String {
        let format = match unit {
            Unit::Minute => "%Y-%m-%d %H:%i:00",
            Unit::Hour => "%Y-%m-%d %H:00",
            Unit::Day => "%Y-%m-%d",
            Unit::Week => "%x-%v",
            Unit::Month => "%Y-%m",
            Unit::Year => "%Y",
        };
        format!("date_format({column}, '{format}')")
    }

    fn add_minutes(&self, column: &str, minutes: i64) -> String {
        format!("({column} + interval {minutes} minute)")
    }

    fn wrap(&self, name: &str) -> String {
        wrap_with(name, '`')
    }
}

/// The grammar of `driver`.
pub(crate) fn for_driver(driver: Driver) -> &'static dyn QueryExpression {
    match driver {
        Driver::Sqlite => &Sqlite,
        Driver::Postgres => &Postgres,
        Driver::MySql | Driver::MariaDb => &Mysql,
    }
}

fn wrap_with(name: &str, quote: char) -> String {
    name.split('.')
        .map(|part| {
            let part = part.trim();
            if part == "*" {
                part.to_owned()
            } else {
                let escaped = part.replace(quote, &format!("{quote}{quote}"));
                format!("{quote}{escaped}{quote}")
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// SQL that re-reads the stored UTC `column` on the `reporting` clock over `[from, to]`.
///
/// The distance between the clocks isn't constant when the reporting zone observes daylight
/// saving, so the span is cut at every transition and each piece gets its own minute offset, as
/// a `CASE` on the stored value. Every real-world offset is a whole number of minutes.
pub(crate) fn reporting_column(
    grammar: &dyn QueryExpression,
    column: &str,
    reporting: &TimeZone,
    from: Timestamp,
    to: Timestamp,
) -> String {
    let segments = segments(reporting, from, to);
    let shifted = |minutes: i64| {
        if minutes == 0 {
            column.to_owned()
        } else {
            grammar.add_minutes(column, minutes)
        }
    };

    let [(_, first), rest @ ..] = segments.as_slice() else {
        return column.to_owned();
    };
    if rest.is_empty() {
        return shifted(*first);
    }

    let mut sql = String::from("case");
    let mut previous = *first;
    for (instant, minutes) in rest {
        let boundary = instant.strftime("%Y-%m-%d %H:%M:%S");
        sql.push_str(" when ");
        sql.push_str(&grammar.comparable(column));
        sql.push_str(" < '");
        sql.push_str(&boundary.to_string());
        sql.push_str("' then ");
        sql.push_str(&grammar.add_minutes(column, previous));
        previous = *minutes;
    }
    sql.push_str(" else ");
    sql.push_str(&grammar.add_minutes(column, previous));
    sql.push_str(" end");
    sql
}

/// The span cut into pieces of constant offset: each piece's first instant and the reporting
/// clock's offset from UTC, in minutes.
fn segments(reporting: &TimeZone, from: Timestamp, to: Timestamp) -> Vec<(Timestamp, i64)> {
    let start = Timestamp::from_second(from.as_second()).unwrap_or(from);
    let end = Timestamp::from_second(to.as_second()).unwrap_or(to).max(start);

    let mut instants = vec![start];
    instants.extend(
        reporting
            .following(start)
            .map(|transition| transition.timestamp())
            .take_while(|instant| *instant <= end)
            .filter(|instant| *instant > start),
    );
    instants.sort();
    instants.dedup();

    let mut segments: Vec<(Timestamp, i64)> = Vec::new();
    for instant in instants {
        let minutes = i64::from(reporting.to_offset(instant).seconds()) / 60;
        if segments.last().is_some_and(|(_, last)| *last == minutes) {
            continue;
        }
        segments.push((instant, minutes));
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_quoted_part_by_part() {
        assert_eq!(Sqlite.wrap("users.created_at"), "\"users\".\"created_at\"");
        assert_eq!(Mysql.wrap("users.*"), "`users`.*");
        assert_eq!(Postgres.wrap("odd\"name"), "\"odd\"\"name\"");
    }

    #[test]
    fn a_constant_offset_is_one_shift() {
        let utc = TimeZone::get("UTC").expect("utc");
        let from = Timestamp::from_second(1_700_000_000).expect("from");
        let to = Timestamp::from_second(1_700_100_000).expect("to");
        assert_eq!(reporting_column(&Sqlite, "c", &utc, from, to), "c");

        let kolkata = TimeZone::get("Asia/Kolkata").expect("kolkata");
        assert_eq!(
            reporting_column(&Mysql, "c", &kolkata, from, to),
            "(c + interval 330 minute)"
        );
        assert_eq!(
            reporting_column(&Postgres, "c", &kolkata, from, to),
            "(c + interval '330 minutes')"
        );
    }

    #[test]
    fn a_daylight_saving_change_cuts_the_span() {
        let bratislava = TimeZone::get("Europe/Bratislava").expect("zone");
        // 2026-10-24 00:00 UTC .. 2026-10-26 00:00 UTC: summer time ends 2026-10-25 01:00 UTC.
        let from = Timestamp::from_second(1_792_800_000).expect("from");
        let to = Timestamp::from_second(1_792_972_800).expect("to");
        assert_eq!(
            reporting_column(&Sqlite, "c", &bratislava, from, to),
            "case when datetime(c) < '2026-10-25 01:00:00' then datetime(c, '+120 minutes') \
             else datetime(c, '+60 minutes') end"
        );
    }
}
