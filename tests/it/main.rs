//! Every integration test, as one binary.
//!
//! Each file under `tests/` used to be its own test crate, and every one of
//! them linked the whole server and all of its dependencies separately:
//! thirty-nine links after any change to the library, most of the time a
//! rebuild took. As modules of one crate they link once. Tests still run in
//! parallel, and `cargo test <name>` still picks out the ones wanted.

mod harness;
mod security_log;
mod superuser_ips;

mod acl;
mod additions;
mod aggregate;
mod ai_agent;
mod ai_drafts;
mod app_migrations;
mod auth_rules;
mod backup_chain;
mod backups;
mod batch;
mod billing_reminders;
mod bundles;
mod cluster;
mod collection_edits;
mod compiled_binary;
mod conversations;
mod crons;
mod dev_signin;
mod dotfiles;
mod e2e;
mod es;
mod text_paths;
mod events;
mod expand;
mod filters;
mod marketplace;
mod merged_lists;
mod openapi;
mod views;
mod field_visibility;
mod files_and_realtime;
mod git_publishing;
mod history;
mod hooks;
mod identity;
mod invitations;
mod js_functions;
mod ldap;
mod live_views;
mod llms_txt;
mod logs;
mod mail;
mod media;
mod migrations;
mod mounts;
mod multi_app;
mod notices;
mod oauth;
mod offsite;
mod page_mail;
mod password_reset;
mod rate_limits;
mod realtime_scale;
mod request_cost;
mod rule_context;
mod school_model;
mod security_headers;
mod server_bodies;
mod seeds;
mod semantic;
mod server_rendered_pages;
mod signin_link;
mod social;
mod sql_console;
mod stats;
mod storage_quota;
mod streams;
mod tailwind_serving;
mod tailwind_v4;
mod tasks;
mod transactions;
mod translations;
mod two_factor;
mod websocket;
mod workflows;
