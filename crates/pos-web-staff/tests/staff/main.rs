//! Route tests of `pos-web-staff` (BUILD_SPEC 12.5): the crate's own router on a `TestApp`
//! state, one request at a time (`tower::ServiceExt::oneshot`). Time only moves with
//! `TestApp::advance`; nothing sleeps.
#![cfg(test)]

mod assets;
mod cashier;
mod kitchen;
mod login;
mod roles;
mod sessions;
mod support;
