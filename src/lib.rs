//! VortexSync — reproductor de video y música 100% Rust.
//!
//! Este crate expone el núcleo (configuración, biblioteca, letras, descargas, motores
//! externos y UI egui) para que el binario y las pruebas de integración lo compartan.

pub mod app;
pub mod config;
pub mod downloads;
pub mod events;
pub mod library;
pub mod lyrics;
pub mod media;
pub mod model;
pub mod ui;
pub mod util;
pub mod youtube;
