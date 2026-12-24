//! Test and stress infrastructure: a deterministic fixture HTTP server and a handle that launches the app with a
//! temporary profile and talks to it over the test hooks.

pub mod app;
pub mod baseline;
pub mod fixtures;
pub mod paw_providers;
pub mod tls_fixture;
