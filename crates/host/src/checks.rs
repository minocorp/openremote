use openremote_auth::{Peer, can_take_over, verify_biometric};
use openremote_media::{CodecCaps, HostCondition, Link, Negotiated, PermissionKind, Target, negotiate};
use openremote_proto::wire::StartRefusedReason;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    BiometricRequired,
    BiometricNotApproved,
    BiometricInvalid,
    Busy { can_take_over: bool },
    PermissionMissing(PermissionKind),
    LockedUnviewable,
    ConsentRequired,
    NoUsableCodec,
    CaptureFailed,
}

impl Refusal {
    pub(crate) const fn reason(self) -> StartRefusedReason {
        match self {
            Self::BiometricRequired => StartRefusedReason::BiometricRequired,
            Self::BiometricNotApproved => StartRefusedReason::BiometricNotApproved,
            Self::BiometricInvalid => StartRefusedReason::BiometricInvalid,
            Self::Busy { .. } => StartRefusedReason::Busy,
            Self::PermissionMissing(_) => StartRefusedReason::PermissionMissing,
            Self::LockedUnviewable => StartRefusedReason::LockedUnviewable,
            Self::ConsentRequired => StartRefusedReason::ConsentRequired,
            Self::NoUsableCodec => StartRefusedReason::NoUsableCodec,
            Self::CaptureFailed => StartRefusedReason::CaptureFailed,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Biometric<'a> {
    pub(crate) required: bool,
    pub(crate) public_key: &'a [u8],
    pub(crate) signature: &'a [u8],
    pub(crate) exporter: &'a [u8; 32],
    pub(crate) approved: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StartRequest<'a> {
    pub(crate) biometric: Biometric<'a>,
    pub(crate) current: Option<&'a Peer>,
    pub(crate) requester: &'a Peer,
    pub(crate) take_over: bool,
    pub(crate) conditions: &'a [HostCondition],
    pub(crate) host_caps: &'a CodecCaps,
    pub(crate) viewer_caps: &'a CodecCaps,
    pub(crate) target: Target,
    pub(crate) link: Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Admitted {
    pub(crate) taking_over: bool,
    pub(crate) negotiated: Negotiated,
}

pub(crate) fn check_start(request: &StartRequest<'_>) -> Result<Admitted, Refusal> {
    check_biometric(&request.biometric)?;
    let taking_over = check_occupancy(request.current, request.requester, request.take_over)?;
    check_conditions(request.conditions)?;
    let negotiated = negotiate(
        request.host_caps,
        request.viewer_caps,
        request.target,
        request.link,
    )
    .ok_or(Refusal::NoUsableCodec)?;
    Ok(Admitted {
        taking_over,
        negotiated,
    })
}

fn check_biometric(biometric: &Biometric<'_>) -> Result<(), Refusal> {
    if !biometric.required {
        return Ok(());
    }
    if biometric.public_key.is_empty() {
        return Err(Refusal::BiometricRequired);
    }
    if !biometric.approved {
        return Err(Refusal::BiometricNotApproved);
    }
    if biometric.signature.is_empty() {
        return Err(Refusal::BiometricRequired);
    }
    verify_biometric(biometric.public_key, biometric.exporter, biometric.signature)
        .map_err(|_| Refusal::BiometricInvalid)
}

fn check_occupancy(current: Option<&Peer>, requester: &Peer, take_over: bool) -> Result<bool, Refusal> {
    let Some(current) = current else {
        return Ok(false);
    };
    let allowed = can_take_over(current, requester);
    if take_over && allowed {
        Ok(true)
    } else {
        Err(Refusal::Busy {
            can_take_over: allowed,
        })
    }
}

fn check_conditions(conditions: &[HostCondition]) -> Result<(), Refusal> {
    let blocking = [
        (
            HostCondition::ScreenPermissionMissing,
            Refusal::PermissionMissing(PermissionKind::Screen),
        ),
        (HostCondition::LockedUnviewable, Refusal::LockedUnviewable),
        (HostCondition::ConsentRequired, Refusal::ConsentRequired),
    ];
    blocking
        .into_iter()
        .find(|(condition, _)| conditions.contains(condition))
        .map_or(Ok(()), |(_, refusal)| Err(refusal))
}

#[cfg(test)]
mod tests {
    use openremote_auth::UserId;
    use openremote_media::{Chroma, Codec, Size};

    use super::*;
    use crate::testing::{SoftwareKey, caps};

    const EXPORTER: [u8; 32] = [3; 32];

    fn alice() -> Peer {
        Peer {
            user: UserId(1),
            login_name: "alice@example.com".to_owned(),
            ..Peer::default()
        }
    }

    fn bob() -> Peer {
        Peer {
            user: UserId(2),
            login_name: "bob@example.com".to_owned(),
            ..Peer::default()
        }
    }

    struct Case {
        biometric_required: bool,
        key: Vec<u8>,
        signature: Vec<u8>,
        approved: bool,
        current: Option<Peer>,
        take_over: bool,
        conditions: Vec<HostCondition>,
        viewer_caps: CodecCaps,
    }

    impl Case {
        fn open() -> Self {
            Self {
                biometric_required: false,
                key: Vec::new(),
                signature: Vec::new(),
                approved: false,
                current: None,
                take_over: false,
                conditions: Vec::new(),
                viewer_caps: caps(),
            }
        }

        fn check(&self) -> Result<Admitted, Refusal> {
            let host_caps = caps();
            check_start(&StartRequest {
                biometric: Biometric {
                    required: self.biometric_required,
                    public_key: &self.key,
                    signature: &self.signature,
                    exporter: &EXPORTER,
                    approved: self.approved,
                },
                current: self.current.as_ref(),
                requester: &alice(),
                take_over: self.take_over,
                conditions: &self.conditions,
                host_caps: &host_caps,
                viewer_caps: &self.viewer_caps,
                target: Target {
                    pixel_size: Size::new(2_560, 1_600),
                    fps: 60,
                },
                link: Link::default(),
            })
        }
    }

    fn signed(approved: bool) -> Case {
        let key = SoftwareKey::generate();
        Case {
            biometric_required: true,
            signature: key.sign(&EXPORTER),
            key: key.public_key,
            approved,
            ..Case::open()
        }
    }

    #[test]
    fn an_open_host_admits_a_fresh_session_with_the_negotiated_codec() {
        let admitted = Case::open().check().unwrap();
        assert!(!admitted.taking_over);
        assert_eq!(
            (admitted.negotiated.codec, admitted.negotiated.chroma),
            (Codec::Hevc, Chroma::Yuv444)
        );
    }

    #[test]
    fn biometric_checks_follow_the_spec_order() {
        let no_key = Case {
            biometric_required: true,
            ..Case::open()
        };
        let unapproved_unsigned = Case {
            signature: Vec::new(),
            ..signed(false)
        };
        let approved_unsigned = Case {
            signature: Vec::new(),
            ..signed(true)
        };
        let wrong_signature = Case {
            signature: SoftwareKey::generate().sign(&EXPORTER),
            ..signed(true)
        };
        let cases = [
            (no_key.check(), Err(Refusal::BiometricRequired)),
            (unapproved_unsigned.check(), Err(Refusal::BiometricNotApproved)),
            (approved_unsigned.check(), Err(Refusal::BiometricRequired)),
            (wrong_signature.check(), Err(Refusal::BiometricInvalid)),
        ];
        for (index, (got, expected)) in cases.into_iter().enumerate() {
            assert_eq!(got.map(|_| ()), expected, "case {index}");
        }
        assert!(signed(true).check().is_ok());
    }

    #[test]
    fn a_device_without_a_key_is_never_asked_for_one_when_biometrics_are_off() {
        assert!(Case::open().check().is_ok());
    }

    #[test]
    fn another_session_refuses_unless_the_same_user_asks_to_take_over() {
        let cases = [
            (Some(alice()), false, Err(Refusal::Busy { can_take_over: true })),
            (Some(alice()), true, Ok(true)),
            (Some(bob()), true, Err(Refusal::Busy { can_take_over: false })),
            (None, true, Ok(false)),
        ];
        for (current, take_over, expected) in cases {
            let case = Case {
                current: current.clone(),
                take_over,
                ..Case::open()
            };
            assert_eq!(case.check().map(|admitted| admitted.taking_over), expected);
        }
    }

    #[test]
    fn a_tagged_viewer_can_never_take_over() {
        let tagged = Peer {
            tags: vec!["tag:kiosk".to_owned()],
            ..alice()
        };
        assert_eq!(
            check_occupancy(Some(&alice()), &tagged, true),
            Err(Refusal::Busy { can_take_over: false })
        );
    }

    #[test]
    fn host_conditions_refuse_in_spec_order_and_missing_input_does_not() {
        let cases = [
            (
                vec![
                    HostCondition::ConsentRequired,
                    HostCondition::ScreenPermissionMissing,
                ],
                Err(Refusal::PermissionMissing(PermissionKind::Screen)),
            ),
            (
                vec![HostCondition::ConsentRequired, HostCondition::LockedUnviewable],
                Err(Refusal::LockedUnviewable),
            ),
            (
                vec![HostCondition::ConsentRequired],
                Err(Refusal::ConsentRequired),
            ),
            (
                vec![
                    HostCondition::InputPermissionMissing,
                    HostCondition::UnattendedOff,
                ],
                Ok(()),
            ),
        ];
        for (conditions, expected) in cases {
            let case = Case {
                conditions,
                ..Case::open()
            };
            assert_eq!(case.check().map(|_| ()), expected);
        }
    }

    #[test]
    fn a_viewer_that_decodes_nothing_the_host_encodes_gets_no_usable_codec() {
        let case = Case {
            viewer_caps: CodecCaps::default(),
            ..Case::open()
        };
        assert_eq!(case.check(), Err(Refusal::NoUsableCodec));
    }

    #[test]
    fn earlier_checks_win_over_later_ones() {
        let everything_wrong = Case {
            biometric_required: true,
            current: Some(bob()),
            conditions: vec![HostCondition::ScreenPermissionMissing],
            viewer_caps: CodecCaps::default(),
            ..Case::open()
        };
        assert_eq!(everything_wrong.check(), Err(Refusal::BiometricRequired));
        let busy_and_locked = Case {
            current: Some(bob()),
            conditions: vec![HostCondition::LockedUnviewable],
            viewer_caps: CodecCaps::default(),
            ..Case::open()
        };
        assert_eq!(
            busy_and_locked.check(),
            Err(Refusal::Busy { can_take_over: false })
        );
        let locked_without_codec = Case {
            conditions: vec![HostCondition::LockedUnviewable],
            viewer_caps: CodecCaps::default(),
            ..Case::open()
        };
        assert_eq!(locked_without_codec.check(), Err(Refusal::LockedUnviewable));
    }

    #[test]
    fn every_refusal_has_its_wire_reason() {
        let cases = [
            (Refusal::BiometricRequired, StartRefusedReason::BiometricRequired),
            (
                Refusal::BiometricNotApproved,
                StartRefusedReason::BiometricNotApproved,
            ),
            (Refusal::BiometricInvalid, StartRefusedReason::BiometricInvalid),
            (Refusal::Busy { can_take_over: true }, StartRefusedReason::Busy),
            (
                Refusal::PermissionMissing(PermissionKind::Screen),
                StartRefusedReason::PermissionMissing,
            ),
            (Refusal::LockedUnviewable, StartRefusedReason::LockedUnviewable),
            (Refusal::ConsentRequired, StartRefusedReason::ConsentRequired),
            (Refusal::NoUsableCodec, StartRefusedReason::NoUsableCodec),
            (Refusal::CaptureFailed, StartRefusedReason::CaptureFailed),
        ];
        for (refusal, reason) in cases {
            assert_eq!(refusal.reason(), reason);
        }
    }
}
