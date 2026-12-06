//! Fleet sweep pins: no panic outside an application; the enum helpers come with the crate.

use metrics_for_rust_laravel::{Helpers as _, Period, metrics};
use package_toolkit_for_rust_laravel::app::NoApplication;

#[tokio::test]
async fn the_helper_is_an_error_outside_an_application() {
    let error = metrics().await.err().unwrap_or_else(|| panic!("resolved"));
    assert_eq!(error.status(), 500);
    assert!(error.downcast_ref::<NoApplication>().is_some());
}

#[test]
fn the_enum_helpers_are_re_exported() {
    assert!(!Period::to_options().is_empty());
}
