const GDI_PREFIX: &str = "\\\\.\\DISPLAY";

pub(crate) fn display_id(gdi_device_name: &str) -> Option<u32> {
    let number = gdi_device_name.strip_prefix(GDI_PREFIX)?;
    number.parse().ok().filter(|&id| id > 0)
}

pub(crate) fn gdi_device_name(id: u32) -> String {
    format!("{GDI_PREFIX}{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_ids_are_the_number_in_the_gdi_device_name() {
        let cases = [
            ("\\\\.\\DISPLAY1", Some(1)),
            ("\\\\.\\DISPLAY12", Some(12)),
            ("\\\\.\\DISPLAY0", None),
            ("\\\\.\\DISPLAY", None),
            ("DISPLAY3", None),
            ("\\\\.\\DISPLAYx", None),
        ];
        for (name, id) in cases {
            assert_eq!(display_id(name), id, "{name}");
        }
    }

    #[test]
    fn gdi_device_names_round_trip_through_display_ids() {
        for id in [1, 2, 9, 40] {
            assert_eq!(display_id(&gdi_device_name(id)), Some(id));
        }
    }
}
