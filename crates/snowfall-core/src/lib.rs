//! # Snowfall core
//!
//! Platform-independent heart of Snowfall: the snow simulation (particles,
//! height-field accumulation, rigid bodies, snowmen, vehicles, weather),
//! the scene renderer written against the [`canvas::Canvas`] trait, the
//! immediate-mode settings UI, the dock model and procedural audio.
//!
//! Platform crates (Windows, macOS) provide windows, GPU drawing, window
//! tracking and OS integration, and drive [`engine::Engine`].

pub mod aircraft;
pub mod audio;
pub mod bodies;
pub mod canvas;
pub mod cli;
pub mod config;
pub mod dog;
pub mod dog_menu;
pub mod engine;
pub mod heightfield;
pub mod interaction;
pub mod math;
pub mod particles;
pub mod render;
pub mod salt;
pub mod snowman;
pub mod sounds;
pub mod surfaces;
pub mod thermal;
pub mod toolbar;
pub mod tools;
pub mod ui;
pub mod vehicles;
pub mod wallpapers;
pub mod weather;
pub mod world;

pub use math::{v2, Color, Rect, Vec2};
