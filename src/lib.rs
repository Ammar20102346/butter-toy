//! Butter Toy — a soft, squishy desktop companion for Hyprland / Wayland.
//!
//! The crate is split so the simulation, rendering, audio synthesis, config and
//! IPC layers can be tested without a compositor; `app` contains the Wayland
//! layer-shell frontend.

pub mod app;
pub mod audio;
pub mod block;
pub mod config;
pub mod ipc;
pub mod menu;
pub mod physics;
pub mod preview;
pub mod render;
