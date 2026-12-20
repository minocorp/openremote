use gtk::prelude::*;
use qrcode::{Color, QrCode};

const QUIET_ZONE: u32 = 4;
const SIDE: i32 = 240;

pub(crate) struct Modules {
    width: u32,
    dark: Vec<bool>,
}

pub(crate) fn modules(text: &str) -> Option<Modules> {
    let code = QrCode::new(text.as_bytes()).ok()?;
    let width = u32::try_from(code.width()).ok()?;
    let dark = code
        .to_colors()
        .into_iter()
        .map(|color| color == Color::Dark)
        .collect();
    Some(Modules { width, dark })
}

pub(crate) fn picture(text: &str) -> Option<gtk::DrawingArea> {
    let modules = modules(text)?;
    let area = gtk::DrawingArea::new();
    area.set_content_width(SIDE);
    area.set_content_height(SIDE);
    area.set_draw_func(move |_, cr, width, height| {
        let cells = f64::from(modules.width + 2 * QUIET_ZONE);
        let cell = f64::from(width.min(height)) / cells;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().ok();
        cr.set_source_rgb(0.0, 0.0, 0.0);
        for (index, dark) in (0u32..).zip(&modules.dark) {
            if *dark {
                let x = f64::from(index % modules.width + QUIET_ZONE) * cell;
                let y = f64::from(index / modules.width + QUIET_ZONE) * cell;
                cr.rectangle(x, y, cell, cell);
            }
        }
        cr.fill().ok();
    });
    Some(area)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_link_becomes_a_square_code_with_dark_and_light_modules() {
        let modules = modules("openremote://pair?n=Mac%20mini&a=100.64.0.1").unwrap();
        assert!(modules.width >= 21);
        assert_eq!(
            modules.dark.len(),
            usize::try_from(modules.width * modules.width).unwrap()
        );
        assert!(modules.dark.iter().any(|dark| *dark));
        assert!(modules.dark.iter().any(|dark| !*dark));
    }
}
