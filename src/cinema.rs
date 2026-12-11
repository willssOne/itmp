//! Cinema view state shared by the GUI (the 2D "Edit" look in `gui/edit.rs`) and the terminal UI.

pub struct CinemaState {
    /// Song info / timing overlay.
    pub show_hud: bool,
}

impl Default for CinemaState {
    fn default() -> Self {
        Self { show_hud: true }
    }
}
