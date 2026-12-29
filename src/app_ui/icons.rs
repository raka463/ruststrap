use super::AppWindow;

const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// Decodes the bundled PNG once through Slint for the window icon.
pub fn app_icon_image() -> Option<slint::Image> {
    slint::Image::load_from_data(APP_ICON_PNG, Some("png")).ok()
}

/// Returns raw RGBA pixels for the tray icon from the same bundled PNG.
pub fn app_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let image = app_icon_image()?;
    let buffer = image.to_rgba8()?;
    Some((buffer.as_bytes().to_vec(), buffer.width(), buffer.height()))
}

/// Sets the window icon from `assets/icon.png` and returns the decoded image.
pub fn apply_window_icon(ui: &AppWindow) -> Option<slint::Image> {
    let image = app_icon_image()?;
    ui.set_app_icon(image.clone());
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_png_decodes_through_slint_to_rgba() {
        let (rgba, width, height) = app_icon_rgba().expect("bundled PNG should decode");
        assert_eq!((width, height), (512, 512));
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        assert!(rgba.chunks_exact(4).any(|px| px[3] > 0));
    }
}
