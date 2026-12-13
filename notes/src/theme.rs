//! The sticky notes' colours.

#![forbid(unsafe_code)]

use eframe::egui::Color32;

pub const OVERDUE: Color32 = Color32::from_rgb(240, 100, 100);

/// Sticky note colours: (paper, darker header).
pub const NOTE_COLORS: [(Color32, Color32); 6] = [
    (
        Color32::from_rgb(253, 236, 130),
        Color32::from_rgb(240, 214, 80),
    ),
    (
        Color32::from_rgb(160, 230, 170),
        Color32::from_rgb(120, 205, 135),
    ),
    (
        Color32::from_rgb(160, 205, 250),
        Color32::from_rgb(115, 175, 240),
    ),
    (
        Color32::from_rgb(250, 175, 200),
        Color32::from_rgb(235, 135, 170),
    ),
    (
        Color32::from_rgb(210, 185, 250),
        Color32::from_rgb(180, 145, 240),
    ),
    (
        Color32::from_rgb(250, 200, 150),
        Color32::from_rgb(240, 165, 100),
    ),
];
pub const NOTE_INK: Color32 = Color32::from_rgb(40, 36, 30);
/// Border of a sticky note that is in the group (Ctrl+click).
pub const NOTE_GROUP: Color32 = Color32::from_rgb(70, 130, 255);
