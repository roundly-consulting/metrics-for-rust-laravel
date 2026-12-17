# Changelog

All notable changes to `metrics-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## 0.2.0 - 2026-12-17

### Changed

- Builds on Laravel Rust 0.4 (`laravel-rust = "0.4"`, `laravel-rust-database = "0.4"`), with
  `package-toolkit-for-rust-laravel` 0.2 and `enums-for-rust-laravel` 0.2. No API or wire change.

## 0.1.0 - 2026-12-16

### Changed

- Builds on Laravel Rust 0.3 (`laravel-rust = "0.3"`, `laravel-rust-database = "0.3"`); test migrations take
  0.3's `Transaction`.

### Added

- `Helpers` (enum `label()` / `to_options()`) re-exported at the crate root.
- Value, trend, progress and partition metrics over any model or table query, with count, sum,
  average, max and min aggregates.
- The PHP twin's 22 date ranges, a reporting timezone with daylight-saving-aware buckets, minute
  to year trend units with gap filling, series and comparisons against the previous period.
- PHP's rounding in all eight modes, and its float format in the JSON envelope.
- The metric registry, dashboards, the result cache with per-key invalidation, the
  `MetricCalculated` event, the `metrics:list` and `metrics:show` commands and `MetricsFake`.

### Fixed

- On MySQL, a partition over a `DATE` column keys its groups `2023-03-01`, as PHP reads them, not
  `2023-03-01 00:00:00` (Laravel Rust 0.3 reads a MySQL `DATE` as a date-time): the key is selected as text.
- `metrics()` returns an error outside an application instead of panicking.
- A model query keeps the connection it was put on, and the cache key includes the connection.
- A template registered on the provider follows the configured `default_range`, `precision` and
  `default_unit`.
- A gap-filled trend of more than 100 000 buckets is refused with `InvalidRange`.
- A custom bound with a multibyte character in its offset is an `InvalidRange`, not a panic.
- Rows stored in the last second of a window (microseconds) count in it.
- `date`, `time` and JSON group keys read as text on PostgreSQL and MySQL; an unknown column
  type is an error instead of the `''` group.
- An `ALL` trend skips rows whose date column is NULL.
- A failed read of the cache's generation tokens is an error, never a stale hit.
- On SQLite the range filter compares `datetime(column)` with whole-second UTC bounds, so DATE
  columns and `YYYY-MM-DD HH:MM:SS` rows (written by the PHP app or a `CURRENT_TIMESTAMP` default)
  fall inside their window in value, trend and partition metrics.
- Partition groups are ranked largest first with NULL aggregates last on every engine (PostgreSQL
  sorted them first), so a limited partition keeps the right top groups.
- The fake's canned stand-in takes on the registered metric's range, custom bounds and timezone,
  so its envelope and `current_range()` match the real metric.
- A calculation reads the clock once: its SQL filter, bucket expression, comparison and gap-filled
  axis agree on the window even when a bucket boundary passes while it runs.
- `DateRange::current()` and `previous()` read the system clock outside an application instead of
  panicking.
