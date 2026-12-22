//! Bundled fonts, registered with GPUI's text system at startup: Cinema's lettering, and the
//! bold headline face (few Linux systems have Inter, and a variable font only draws its regular weight).

pub(super) static POPPINS_XB: &[u8] = include_bytes!("../../assets/fonts/Poppins-ExtraBold.ttf");
pub(super) static SERIF_ITALIC: &[u8] = include_bytes!("../../assets/fonts/DMSerifDisplay-Italic.ttf");
/// Cinema's lettering: bold for the words, serif italics for the one set apart.
pub(super) const CINE_FONT: &str = "Poppins";
pub(super) const CINE_SERIF: &str = "DM Serif Display";

/// Static Inter weights (subset, OFL), renamed "Pear Inter" / "Pear Inter Display". The system
/// Inter on Linux is usually a variable font, which only draws its default instance, so bold
/// labels came out regular. Static faces make each weight draw for real.
#[cfg(target_os = "linux")]
static INTER_FACES: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/PearInter-Regular.ttf"),
    include_bytes!("../../assets/fonts/PearInter-Medium.ttf"),
    include_bytes!("../../assets/fonts/PearInter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/PearInter-Bold.ttf"),
    include_bytes!("../../assets/fonts/PearInterDisplay-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/PearInterDisplay-Bold.ttf"),
];

/// Registers the bundled Inter faces (Linux only; Windows and macOS keep their system UI fonts).
#[cfg(target_os = "linux")]
pub(super) fn register_inter(cx: &gpui::App) {
    let faces = INTER_FACES.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect();
    let _ = cx.text_system().add_fonts(faces);
}
