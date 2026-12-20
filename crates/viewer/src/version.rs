use openremote_proto::wire;
use openremote_transport::MAJOR;

use crate::problem::Side;

pub(crate) fn outdated_side(info: &wire::VersionInfo, viewer_app_version: &str) -> Side {
    if !info.majors.is_empty() && info.majors.iter().all(|&major| major < MAJOR) {
        return Side::Host;
    }
    if !info.majors.is_empty() && info.majors.iter().all(|&major| major > MAJOR) {
        return Side::Viewer;
    }
    match (parse(&info.app_version), parse(viewer_app_version)) {
        (Some(host), Some(viewer)) if host < viewer => Side::Host,
        _ => Side::Viewer,
    }
}

fn parse(version: &str) -> Option<Vec<u64>> {
    version
        .split(['-', '+'])
        .next()?
        .split('.')
        .map(|part| part.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(app_version: &str, majors: &[u32]) -> wire::VersionInfo {
        wire::VersionInfo {
            app_version: app_version.into(),
            majors: majors.to_vec(),
        }
    }

    #[test]
    fn a_host_accepting_only_older_majors_is_the_one_to_update() {
        assert_eq!(outdated_side(&info("9.0.0", &[MAJOR - 1]), "1.0.0"), Side::Host);
    }

    #[test]
    fn a_host_accepting_only_newer_majors_means_this_viewer_is_old() {
        assert_eq!(
            outdated_side(&info("0.1.0", &[MAJOR + 1, MAJOR + 2]), "9.0.0"),
            Side::Viewer
        );
    }

    #[test]
    fn overlapping_majors_fall_back_to_comparing_app_versions() {
        let majors = [MAJOR - 1, MAJOR + 1];
        assert_eq!(outdated_side(&info("1.2.3", &majors), "1.10.0"), Side::Host);
        assert_eq!(outdated_side(&info("1.10.0", &majors), "1.2.3"), Side::Viewer);
        assert_eq!(outdated_side(&info("2.0.0-beta.1", &[]), "1.9.9"), Side::Viewer);
    }

    #[test]
    fn unreadable_versions_ask_the_viewer_to_update() {
        assert_eq!(outdated_side(&info("dev", &[]), "1.0.0"), Side::Viewer);
        assert_eq!(outdated_side(&info("1.0.0", &[]), "1.0.0"), Side::Viewer);
    }
}
