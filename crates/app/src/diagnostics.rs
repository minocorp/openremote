use std::fmt::Write as _;

use openremote_media::CodecCaps;
use openremote_proto::ipc::{Backend, Readiness};
use openremote_proto::{ui, wire};
use openremote_tailnet::Route;
use openremote_viewer::StatsSample;

use crate::{Language, text};

const RECENT_STATS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) app_version: String,
    pub(crate) os: wire::Os,
    pub(crate) decode_caps: CodecCaps,
    pub(crate) tailnet: ui::TailnetStatus,
    pub(crate) problem: Option<String>,
    pub(crate) machines: usize,
    pub(crate) hidden: usize,
    pub(crate) sessions: Vec<(u64, &'static str, Option<Route>)>,
    pub(crate) host: Option<(bool, i32, i32)>,
}

pub(crate) fn render(
    language: Language,
    report: &Report,
    stats: &[(u64, Vec<StatsSample>)],
    events: &[(u64, &'static str)],
) -> String {
    let heading = |key: &'static str| text(language, key).unwrap_or(key);
    let mut out = String::new();
    let _ = writeln!(out, "{}", heading("diagnostics.title"));
    let _ = writeln!(out, "version {}", report.app_version);
    let _ = writeln!(out, "os {}", report.os.as_str_name());
    let _ = writeln!(
        out,
        "decoders {:?} ({})",
        report.decode_caps.decode, report.decode_caps.probed_with
    );
    let _ = writeln!(out, "tailnet {}", report.tailnet.as_str_name());
    if let Some(problem) = &report.problem {
        let _ = writeln!(out, "problem {problem}");
    }
    let _ = writeln!(out, "machines {} hidden {}", report.machines, report.hidden);
    if let Some((enabled, readiness, backend)) = report.host {
        let readiness = Readiness::try_from(readiness).unwrap_or(Readiness::Unspecified);
        let backend = Backend::try_from(backend).unwrap_or(Backend::Unspecified);
        let _ = writeln!(
            out,
            "host enabled {enabled} {} {}",
            readiness.as_str_name(),
            backend.as_str_name()
        );
    }
    let _ = writeln!(out, "\n{}", heading("diagnostics.sessions"));
    for (id, phase, route) in &report.sessions {
        let _ = writeln!(out, "session {id} {phase} {}", route_name(*route));
        let samples = stats
            .iter()
            .find(|(session, _)| session == id)
            .map_or(&[][..], |(_, samples)| samples.as_slice());
        for sample in samples.iter().rev().take(RECENT_STATS).rev() {
            let _ = writeln!(out, "  {}", sample_line(sample));
        }
    }
    let _ = writeln!(out, "\n{}", heading("diagnostics.events"));
    for (at_ms, label) in events {
        let _ = writeln!(out, "{at_ms} {label}");
    }
    out
}

fn route_name(route: Option<Route>) -> &'static str {
    match route {
        Some(Route::Direct) => "direct",
        Some(Route::PeerRelay) => "peer_relay",
        Some(Route::Derp) => "derp",
        None => "unknown",
    }
}

fn sample_line(sample: &StatsSample) -> String {
    let latency = sample.latency.map_or_else(String::new, |latency| {
        format!(
            " host {}us network {}us decode {}us present {}us",
            latency.host_us, latency.network_us, latency.decode_us, latency.present_us
        )
    });
    format!(
        "at {}ms rtt {}us {} bitrate {} fps {} loss {}permille{latency}",
        sample.at_us / 1_000,
        sample.rtt_us,
        route_name(sample.path),
        sample.bitrate_bps,
        sample.fps,
        sample.loss_permille
    )
}

#[cfg(test)]
mod tests {
    use openremote_viewer::LatencySplit;

    use super::*;

    fn report() -> Report {
        Report {
            app_version: "1.0.0".to_owned(),
            os: wire::Os::Macos,
            decode_caps: CodecCaps::default(),
            tailnet: ui::TailnetStatus::Ready,
            problem: Some("problem.unexpected".to_owned()),
            machines: 2,
            hidden: 1,
            sessions: vec![(7, "streaming", Some(Route::Derp))],
            host: Some((true, Readiness::Ready.into(), Backend::Macos.into())),
        }
    }

    #[test]
    fn the_diagnostics_text_is_headed_in_the_chosen_language() {
        let english = render(Language::En, &report(), &[], &[]);
        let korean = render(Language::Ko, &report(), &[], &[]);
        assert!(english.starts_with(text(Language::En, "diagnostics.title").unwrap()));
        assert!(korean.starts_with(text(Language::Ko, "diagnostics.title").unwrap()));
        assert_ne!(english.lines().next(), korean.lines().next());
    }

    #[test]
    fn the_diagnostics_text_carries_versions_paths_recent_stats_and_events() {
        let samples: Vec<StatsSample> = (0..12)
            .map(|second| StatsSample {
                at_us: second * 1_000_000,
                rtt_us: 20_000,
                path: Some(Route::Derp),
                bitrate_bps: 8_000_000,
                fps: 60,
                loss_permille: 3,
                latency: Some(LatencySplit {
                    host_us: 4_000,
                    network_us: 10_000,
                    decode_us: 3_000,
                    present_us: 2_000,
                }),
            })
            .collect();
        let text = render(
            Language::En,
            &report(),
            &[(7, samples)],
            &[(15, "intent.connect"), (40, "session.phase")],
        );
        assert!(text.contains("version 1.0.0"));
        assert!(text.contains("os OS_MACOS"));
        assert!(text.contains("tailnet TAILNET_STATUS_READY"));
        assert!(text.contains("host enabled true READINESS_READY BACKEND_MACOS"));
        assert!(text.contains("session 7 streaming derp"));
        assert_eq!(text.matches("bitrate 8000000").count(), RECENT_STATS);
        assert!(!text.contains("at 1000ms"));
        assert!(text.contains("at 11000ms"));
        assert!(text.contains("15 intent.connect"));
        assert!(text.contains("network 10000us"));
    }
}
