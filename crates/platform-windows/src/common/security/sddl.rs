pub(crate) const HOST_KEY_FILE_SDDL: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)";
pub(crate) const APP_PIPE_SDDL: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x0012008b;;;AU)";
pub(crate) const AGENT_PIPE_SDDL: &str = "D:P(A;;FA;;;SY)";

#[cfg(test)]
mod tests {
    use super::*;

    const FILE_READ_DATA: u32 = 0x1;
    const FILE_WRITE_DATA: u32 = 0x2;
    const FILE_CREATE_PIPE_INSTANCE: u32 = 0x4;
    const FILE_GENERIC_READ: u32 = 0x0012_0089;

    fn grants(sddl: &str) -> Vec<(&str, &str)> {
        sddl.trim_start_matches("D:P")
            .split(['(', ')'])
            .filter(|ace| !ace.is_empty())
            .map(|ace| {
                let fields: Vec<&str> = ace.split(';').collect();
                assert_eq!(fields[0], "A", "{ace}");
                (fields[5], fields[2])
            })
            .collect()
    }

    fn mask(rights: &str) -> u32 {
        u32::from_str_radix(rights.trim_start_matches("0x"), 16).unwrap()
    }

    #[test]
    fn every_descriptor_is_protected_from_inherited_entries() {
        for sddl in [HOST_KEY_FILE_SDDL, APP_PIPE_SDDL, AGENT_PIPE_SDDL] {
            assert!(sddl.starts_with("D:P("), "{sddl}");
        }
    }

    #[test]
    fn the_host_key_file_admits_only_system_and_administrators() {
        assert_eq!(grants(HOST_KEY_FILE_SDDL), [("SY", "FA"), ("BA", "FA")]);
    }

    #[test]
    fn the_agent_pipe_admits_only_system() {
        assert_eq!(grants(AGENT_PIPE_SDDL), [("SY", "FA")]);
    }

    #[test]
    fn signed_in_users_can_talk_on_the_app_pipe_but_cannot_serve_it() {
        let grants = grants(APP_PIPE_SDDL);
        assert_eq!(grants[..2], [("SY", "FA"), ("BA", "FA")]);
        assert_eq!(grants[2].0, "AU");
        let users = mask(grants[2].1);

        assert_eq!(users, FILE_GENERIC_READ | FILE_WRITE_DATA);
        assert_ne!(users & FILE_READ_DATA, 0);
        assert_ne!(users & FILE_WRITE_DATA, 0);
        assert_eq!(users & FILE_CREATE_PIPE_INSTANCE, 0);
    }
}
