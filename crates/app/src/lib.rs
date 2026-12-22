//! Youmeng Reader app 库：暴露 UI 外壳、PDF 渲染后端与图像解码工具，供二进制与 examples 复用。

#![allow(dead_code)]

pub mod diag;
pub mod icon;
pub mod image_util;
pub mod memory;
pub mod performance;
pub mod power;
pub mod shell;
pub mod ui;
pub mod window;

#[cfg(feature = "pdf")]
pub mod pdf;

pub use ui::YoumengApp;
