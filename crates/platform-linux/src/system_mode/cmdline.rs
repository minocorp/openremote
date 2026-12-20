const EDID_OPTION: &str = "drm.edid_firmware=";
const VIDEO_OPTION: &str = "video=";
const FORCE_FLAGS: [char; 2] = ['e', 'D'];

pub(crate) fn virtual_connectors(cmdline: &str) -> Vec<String> {
    let forced = forced_connectors(cmdline);
    edid_connectors(cmdline)
        .into_iter()
        .filter(|name| forced.contains(name))
        .collect()
}

fn edid_connectors(cmdline: &str) -> Vec<String> {
    cmdline
        .split_whitespace()
        .filter_map(|argument| argument.strip_prefix(EDID_OPTION))
        .flat_map(|value| value.split(','))
        .filter_map(|entry| entry.split_once(':'))
        .map(|(name, _file)| name.to_owned())
        .collect()
}

fn forced_connectors(cmdline: &str) -> Vec<String> {
    cmdline
        .split_whitespace()
        .filter_map(|argument| argument.strip_prefix(VIDEO_OPTION))
        .filter_map(|value| value.split_once(':'))
        .filter(|(_name, options)| forces_connection(options))
        .map(|(name, _options)| name.to_owned())
        .collect()
}

fn forces_connection(options: &str) -> bool {
    let mode = options.split(',').next().unwrap_or_default();
    mode.ends_with(FORCE_FLAGS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connector_with_an_edid_file_and_a_forced_connection_is_virtual() {
        let cmdline = "ro quiet drm.edid_firmware=HDMI-A-1:edid/virtual.bin video=HDMI-A-1:e splash";
        assert_eq!(virtual_connectors(cmdline), vec!["HDMI-A-1".to_owned()]);
    }

    #[test]
    fn a_forced_connector_without_an_edid_file_is_a_real_monitor() {
        assert_eq!(virtual_connectors("video=HDMI-A-1:e"), Vec::<String>::new());
    }

    #[test]
    fn an_edid_file_without_a_forced_connection_is_not_enough() {
        assert_eq!(
            virtual_connectors("drm.edid_firmware=DP-1:edid/virtual.bin"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_mode_before_the_force_flag_is_understood() {
        let cmdline = "drm.edid_firmware=DP-2:edid/a.bin video=DP-2:1920x1080@60e";
        assert_eq!(virtual_connectors(cmdline), vec!["DP-2".to_owned()]);
    }

    #[test]
    fn the_digital_force_flag_counts_and_the_disable_flag_does_not() {
        let cmdline = "drm.edid_firmware=DP-1:a.bin,DP-2:b.bin video=DP-1:D video=DP-2:d";
        assert_eq!(virtual_connectors(cmdline), vec!["DP-1".to_owned()]);
    }

    #[test]
    fn several_edid_entries_and_connectors_are_all_found() {
        let cmdline = "drm.edid_firmware=DP-1:a.bin,HDMI-A-2:b.bin video=HDMI-A-2:e video=DP-1:e";
        assert_eq!(
            virtual_connectors(cmdline),
            vec!["DP-1".to_owned(), "HDMI-A-2".to_owned()]
        );
    }

    #[test]
    fn entries_without_a_connector_and_framebuffer_modes_are_ignored() {
        let cmdline = "drm.edid_firmware=edid/all.bin video=640x480e video=DP-1:1920x1080,rotate=90";
        assert_eq!(virtual_connectors(cmdline), Vec::<String>::new());
    }

    #[test]
    fn an_empty_command_line_has_no_virtual_connector() {
        assert_eq!(virtual_connectors(""), Vec::<String>::new());
    }
}
