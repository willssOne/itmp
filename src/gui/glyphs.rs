//! Bundled fonts, registered with GPUI's text system at startup: Cinema's lettering, and the
//! bold headline face (few Linux systems have Inter, and a variable font only draws its regular weight).

pub(super) static POPPINS_XB: &[u8] = include_bytes!("../../assets/fonts/Poppins-ExtraBold.ttf");
pub(super) static SERIF_ITALIC: &[u8] = include_bytes!("../../assets/fonts/DMSerifDisplay-Italic.ttf");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub(super) static INTER_DISPLAY_BOLD: &[u8] = include_bytes!("../../assets/fonts/InterDisplay-Bold.ttf");

/// Cinema's lettering: bold for the words, serif italics for the one set apart.
pub(super) const CINE_FONT: &str = "Poppins";
pub(super) const CINE_SERIF: &str = "DM Serif Display";
