<!-- roundly-hero:start -->
<p align="center">
  <a href="https://roundly-consulting.com/open-source/docs/metrics-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=metrics-for-rust-laravel">
    <img src="https://raw.githubusercontent.com/roundly-consulting/metrics-for-rust-laravel/main/art/hero.png" alt="Metrics for Rust Laravel — Roundly open source" width="100%">
  </a>
</p>
<!-- roundly-hero:end -->

<!-- roundly-badges:start -->
<p align="center">
  <a href="https://crates.io/crates/metrics-for-rust-laravel"><img src="https://img.shields.io/crates/v/metrics-for-rust-laravel?style=flat-square&label=release" alt="Latest release"></a>
  <a href="https://docs.rs/metrics-for-rust-laravel"><img src="https://img.shields.io/docsrs/metrics-for-rust-laravel?style=flat-square&label=docs.rs" alt="docs.rs"></a>
  <a href="https://github.com/roundly-consulting/metrics-for-rust-laravel/actions/workflows/run-tests.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/metrics-for-rust-laravel/run-tests.yml?branch=main&style=flat-square&label=tests" alt="Tests"></a>
  <a href="https://github.com/roundly-consulting/metrics-for-rust-laravel/actions/workflows/lint.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/metrics-for-rust-laravel/lint.yml?branch=main&style=flat-square&label=lint" alt="Lint"></a>
  <a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/donate-support%20our%20open%20source-F24E29?style=flat-square&logo=stripe&logoColor=white" alt="Donate"></a>
  <a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/patreon-become%20a%20patron-F96854?style=flat-square&logo=patreon&logoColor=white" alt="Patreon"></a>
  <a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=metrics-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=flat-square&logo=bitcoin&logoColor=white" alt="Crypto"></a>
</p>
<!-- roundly-badges:end -->

# Metrics for Rust Laravel

Dashboard metrics for Laravel Rust: value, trend, progress and partition metrics from any query,
over date ranges on a reporting clock, with caching and one JSON envelope per metric or dashboard.

## Installation

Requires Rust 1.99 and Laravel Rust 0.3.

```bash
cargo add metrics-for-rust-laravel
```

The crate's `sqlite`, `postgres` and `mysql` features are for its standalone builds, tests and
docs.rs only: your app's own `laravel-rust` driver feature (`database-postgres`, `database-mysql` or
`database-sqlite`) completes the build. The enum `Helpers` trait (`label()`, `to_options()`) is
re-exported at the crate root, so no other crate is needed.

## Usage

Build a metric inline from any query; `to_envelope()` is the JSON-ready envelope:

```rust
use metrics_for_rust_laravel::{MetricsServiceProvider, Period, metrics};

Application::configure().with_providers(|providers| {
    providers.add(MetricsServiceProvider::new());
});

let api = metrics().await?;
let signups = api.value().count(User::query())
    .range(Period::Today)
    .with_change_against_previous_period()
    .to_envelope()
    .await?;

let daily = api.trend().count(User::query()).daily().range(Period::MonthToDate).to_envelope().await?;
let plans = api.partition().count(User::query(), "plan").limit(5).to_envelope().await?;

// Or the typed result:
let balance = api.value().sum(User::query(), "balance").range(Period::ThisMonth).result().await?;
balance.value();   // 15230.0
```

Register metrics under keys and answer a whole dashboard from one endpoint:

```rust
MetricsServiceProvider::new()
    .metric("signups", ValueMetric::new().name("Sign-ups").count(User::query()))
    .metric("balance", ProgressMetric::new().name("Balance").sum(User::query(), "balance").target(10000.0));

let dashboard = metrics().await?.dashboard(&["signups", "balance"]).range(Period::ThisMonth).to_envelope().await?;
```

<!-- roundly-docs:start -->
## Documentation

The full documentation (configuration, every feature and its API, and testing) lives on our
website: **[roundly-consulting.com/open-source/docs/metrics-for-rust-laravel](https://roundly-consulting.com/open-source/docs/metrics-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=metrics-for-rust-laravel)**

Release notes are in [CHANGELOG.md](CHANGELOG.md). To contribute, see the
[contributing guide](https://github.com/roundly-consulting/.github/blob/main/CONTRIBUTING.md).
<!-- roundly-docs:end -->

<!-- roundly-support:start -->
## Support our work

This crate is free and open source, built and maintained by
[Roundly Consulting](https://roundly-consulting.com/open-source?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=metrics-for-rust-laravel).
If it saves you time, please consider supporting our open-source work — a one-time donation, a
monthly pledge on Patreon or a crypto donation helps fund maintenance, new features and new
packages.

<a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/Donate-Support%20Roundly%20open%20source-F24E29?style=for-the-badge&logo=stripe&logoColor=white" alt="Donate to Roundly open source"></a>
<a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/Patreon-Become%20a%20patron-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Become a patron on Patreon"></a>
<a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=metrics-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/Crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=for-the-badge&logo=bitcoin&logoColor=white" alt="Donate crypto: BTC, ETH, BNB or SOL"></a>
<!-- roundly-support:end -->

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
