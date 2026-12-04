# Changelog

All notable changes to `metrics-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Value, trend, progress and partition metrics over any model or table query, with count, sum,
  average, max and min aggregates.
- The PHP twin's 22 date ranges, a reporting timezone with daylight-saving-aware buckets, minute
  to year trend units with gap filling, series and comparisons against the previous period.
- PHP's rounding in all eight modes, and its float format in the JSON envelope.
- The metric registry, dashboards, the result cache with per-key invalidation, the
  `MetricCalculated` event, the `metrics:list` and `metrics:show` commands and `MetricsFake`.
