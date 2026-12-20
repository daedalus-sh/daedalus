//! daedalus-deploy: the deploy platform's decisions (card 6.8) — the apps
//! registry's one writer, the build queue and its scheduler, the GitHub
//! webhook's plan, dispatch, the deploy trigger and the check-run report.
//!
//! Portable and synchronous (P2): no runtime, no network. Every effect —
//! GitHub, the root helper's verbs, the clock, id minting — arrives through a
//! trait or an argument. The only state is the SQLite ledger, so that a
//! delivery's record and its queue decision commit in one transaction.
//!
//! Live since 6.8.4: the controller is the deploy platform.s only owner, and
//! since 6.8.6 Node keeps none of its code or tables.
#![forbid(unsafe_code)]

pub mod actions;
pub mod app_tab;
pub mod apps;
pub mod builder;
pub mod builds;
pub mod create;
pub mod decode;
pub mod deployments;
pub mod desired;
pub mod detect;
pub mod dispatch;
pub mod exporter;
pub mod github_app;
pub mod icons;
pub mod js;
pub mod ledger;
pub mod mirror;
pub mod offbox;
pub mod ojson;
pub mod operations;
pub mod projection;
pub mod push;
pub mod queue;
pub mod registry;
pub mod report;
pub mod scheduler;
pub mod sweep;
pub mod verbs;
pub mod views;
pub mod webhook;
