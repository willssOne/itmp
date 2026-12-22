//! Cinema view state shared by the GUI (`gui/cinema.rs`) and the terminal UI.

pub struct CinemaState {
    /// Song info / timing overlay.
    pub show_hud: bool,
}

impl Default for CinemaState {
    fn default() -> Self {
        Self { show_hud: true }
    }
}
