use openremote_media as media;

use crate::wire;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConvertError {
    #[error("unknown or unspecified enum value {0}")]
    UnknownEnum(i32),
    #[error("missing field {0}")]
    Missing(&'static str),
    #[error("{0} is out of range")]
    OutOfRange(&'static str),
}

pub trait WireEnum: Sized + Copy {
    fn from_wire(raw: i32) -> Result<Self, ConvertError>;
    fn to_wire(self) -> i32;
}

macro_rules! wire_enum {
    ($media:ident <=> $wire:ident { $($m:ident <=> $w:ident),+ $(,)? }) => {
        impl WireEnum for media::$media {
            fn from_wire(raw: i32) -> Result<Self, ConvertError> {
                match wire::$wire::try_from(raw) {
                    $(Ok(wire::$wire::$w) => Ok(Self::$m),)+
                    _ => Err(ConvertError::UnknownEnum(raw)),
                }
            }

            fn to_wire(self) -> i32 {
                match self {
                    $(Self::$m => wire::$wire::$w as i32,)+
                }
            }
        }
    };
}

wire_enum!(Codec <=> Codec { H264 <=> H264, Hevc <=> Hevc });
wire_enum!(Chroma <=> Chroma { Yuv420 <=> Chroma420, Yuv422 <=> Chroma422, Yuv444 <=> Chroma444 });
wire_enum!(ColorSpace <=> ColorSpace { Srgb <=> Srgb, DisplayP3 <=> DisplayP3 });
wire_enum!(Role <=> Role { View <=> View, Control <=> Control });
wire_enum!(PermissionKind <=> PermissionKind { Screen <=> Screen, Input <=> Input });
wire_enum!(HostCondition <=> HostCondition {
    ScreenPermissionMissing <=> ScreenPermissionMissing,
    InputPermissionMissing <=> InputPermissionMissing,
    LockedUnviewable <=> LockedUnviewable,
    ConsentRequired <=> ConsentRequired,
    UnattendedOff <=> UnattendedOff,
});
wire_enum!(ClipboardFormat <=> ClipboardFormat { Text <=> Text, Html <=> Html, Png <=> Png, Files <=> Files });
wire_enum!(MouseButton <=> ButtonKind { Left <=> Left, Right <=> Right, Middle <=> Middle, Back <=> Back, Forward <=> Forward });
wire_enum!(ScrollUnit <=> ScrollUnit { Line <=> Line, Pixel <=> Pixel });
wire_enum!(ScrollPhase <=> ScrollPhase {
    None <=> Unspecified,
    Began <=> Began,
    Changed <=> Changed,
    Ended <=> Ended,
    MomentumBegan <=> MomentumBegan,
    MomentumChanged <=> MomentumChanged,
    MomentumEnded <=> MomentumEnded,
});

pub fn known<T: WireEnum>(raw: &[i32]) -> Vec<T> {
    raw.iter().filter_map(|&value| T::from_wire(value).ok()).collect()
}

pub fn to_wire<T: WireEnum>(values: &[T]) -> Vec<i32> {
    values.iter().map(|value| value.to_wire()).collect()
}

impl From<media::Size> for wire::Size {
    fn from(size: media::Size) -> Self {
        Self {
            width: size.w,
            height: size.h,
        }
    }
}

impl From<wire::Size> for media::Size {
    fn from(size: wire::Size) -> Self {
        Self::new(size.width, size.height)
    }
}

impl From<media::Rect> for wire::Rect {
    fn from(rect: media::Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.w,
            height: rect.h,
        }
    }
}

impl From<wire::Rect> for media::Rect {
    fn from(rect: wire::Rect) -> Self {
        Self::new(rect.x, rect.y, rect.width, rect.height)
    }
}

impl wire::CodecCaps {
    pub fn from_encoders(caps: &media::CodecCaps) -> Self {
        let caps_list = caps
            .encode
            .iter()
            .map(|cap| wire::CodecCap {
                codec: cap.codec.to_wire(),
                chroma: cap.chroma.to_wire(),
                bit_depth: u32::from(cap.bit_depth),
                max_size: Some(cap.max.into()),
                max_fps: cap.max_fps,
                ltr: cap.ltr,
            })
            .collect();
        Self {
            caps: caps_list,
            probed_with: caps.probed_with.clone(),
        }
    }

    pub fn from_decoders(caps: &media::CodecCaps) -> Self {
        let caps_list = caps
            .decode
            .iter()
            .map(|cap| wire::CodecCap {
                codec: cap.codec.to_wire(),
                chroma: cap.chroma.to_wire(),
                bit_depth: u32::from(cap.bit_depth),
                max_size: Some(cap.max.into()),
                max_fps: 0,
                ltr: false,
            })
            .collect();
        Self {
            caps: caps_list,
            probed_with: caps.probed_with.clone(),
        }
    }

    pub fn encoders(&self) -> media::CodecCaps {
        let encode = self
            .caps
            .iter()
            .filter_map(|cap| {
                let (codec, chroma, bit_depth, max) = cap.format()?;
                Some(media::EncodeCap {
                    codec,
                    chroma,
                    bit_depth,
                    max,
                    max_fps: cap.max_fps,
                    ltr: cap.ltr,
                })
            })
            .collect();
        media::CodecCaps {
            encode,
            decode: Vec::new(),
            probed_with: self.probed_with.clone(),
        }
    }

    pub fn decoders(&self) -> media::CodecCaps {
        let decode = self
            .caps
            .iter()
            .filter_map(|cap| {
                let (codec, chroma, bit_depth, max) = cap.format()?;
                Some(media::DecodeCap {
                    codec,
                    chroma,
                    bit_depth,
                    max,
                })
            })
            .collect();
        media::CodecCaps {
            encode: Vec::new(),
            decode,
            probed_with: self.probed_with.clone(),
        }
    }
}

impl wire::CodecCap {
    fn format(&self) -> Option<(media::Codec, media::Chroma, u8, media::Size)> {
        Some((
            media::Codec::from_wire(self.codec).ok()?,
            media::Chroma::from_wire(self.chroma).ok()?,
            u8::try_from(self.bit_depth).ok()?,
            self.max_size?.into(),
        ))
    }
}

impl wire::Display {
    pub fn from_info(info: &media::DisplayInfo, kind: wire::DisplayKind) -> Self {
        Self {
            id: info.id,
            name: info.name.clone(),
            pixel_size: Some(info.pixel_size.into()),
            logical_size: Some(info.logical_size.into()),
            scale_milli: info.scale_milli,
            refresh_millihz: info.refresh_millihz,
            origin_x: info.origin.x,
            origin_y: info.origin.y,
            primary: info.is_primary,
            kind: kind as i32,
        }
    }
}

impl From<&media::CursorShape> for wire::CursorShape {
    fn from(shape: &media::CursorShape) -> Self {
        Self {
            id: shape.id,
            png: shape.png.clone(),
            hotspot_x: u32::try_from(shape.hotspot.x).unwrap_or(0),
            hotspot_y: u32::try_from(shape.hotspot.y).unwrap_or(0),
            scale_milli: shape.scale_milli,
        }
    }
}

impl From<wire::CursorShape> for media::CursorShape {
    fn from(shape: wire::CursorShape) -> Self {
        Self {
            id: shape.id,
            png: shape.png,
            hotspot: media::Point {
                x: i32::try_from(shape.hotspot_x).unwrap_or(i32::MAX),
                y: i32::try_from(shape.hotspot_y).unwrap_or(i32::MAX),
            },
            scale_milli: shape.scale_milli,
        }
    }
}

impl From<media::RefineTile> for wire::RefineTile {
    fn from(tile: media::RefineTile) -> Self {
        Self {
            rect: Some(tile.rect.into()),
            qoi: tile.qoi,
        }
    }
}

impl TryFrom<wire::RefineTile> for media::RefineTile {
    type Error = ConvertError;

    fn try_from(tile: wire::RefineTile) -> Result<Self, ConvertError> {
        Ok(Self {
            rect: tile.rect.ok_or(ConvertError::Missing("rect"))?.into(),
            qoi: tile.qoi,
        })
    }
}

impl TryFrom<&wire::PointerPosition> for media::PointerAt {
    type Error = ConvertError;

    fn try_from(position: &wire::PointerPosition) -> Result<Self, ConvertError> {
        Ok(Self {
            display: position.display,
            x: u16::try_from(position.x).map_err(|_| ConvertError::OutOfRange("x"))?,
            y: u16::try_from(position.y).map_err(|_| ConvertError::OutOfRange("y"))?,
        })
    }
}

impl From<media::PointerAt> for wire::PointerPosition {
    fn from(at: media::PointerAt) -> Self {
        Self {
            display: at.display,
            x: u32::from(at.x),
            y: u32::from(at.y),
        }
    }
}

impl From<&wire::Key> for media::HostInput {
    fn from(key: &wire::Key) -> Self {
        Self::Key {
            usage: key.usage,
            down: key.down,
        }
    }
}

impl TryFrom<&wire::Button> for media::HostInput {
    type Error = ConvertError;

    fn try_from(button: &wire::Button) -> Result<Self, ConvertError> {
        Ok(Self::Button {
            button: media::MouseButton::from_wire(button.button)?,
            down: button.down,
            at: button
                .at
                .as_ref()
                .ok_or(ConvertError::Missing("at"))?
                .try_into()?,
        })
    }
}

impl TryFrom<&wire::Scroll> for media::HostInput {
    type Error = ConvertError;

    fn try_from(scroll: &wire::Scroll) -> Result<Self, ConvertError> {
        Ok(Self::Scroll {
            dx: scroll.dx,
            dy: scroll.dy,
            unit: media::ScrollUnit::from_wire(scroll.unit)?,
            phase: media::ScrollPhase::from_wire(scroll.phase)?,
            at: scroll
                .at
                .as_ref()
                .ok_or(ConvertError::Missing("at"))?
                .try_into()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_round_trip_and_reject_unspecified() {
        for codec in [media::Codec::H264, media::Codec::Hevc] {
            assert_eq!(media::Codec::from_wire(codec.to_wire()), Ok(codec));
        }
        assert_eq!(media::Codec::from_wire(0), Err(ConvertError::UnknownEnum(0)));
        assert_eq!(media::Chroma::from_wire(99), Err(ConvertError::UnknownEnum(99)));
    }

    #[test]
    fn scroll_phase_zero_means_no_phase() {
        assert_eq!(media::ScrollPhase::from_wire(0), Ok(media::ScrollPhase::None));
        assert_eq!(media::ScrollPhase::None.to_wire(), 0);
    }

    #[test]
    fn known_drops_values_from_newer_peers() {
        let conditions: Vec<media::HostCondition> = known(&[1, 42, 3, 0]);
        assert_eq!(
            conditions,
            [
                media::HostCondition::ScreenPermissionMissing,
                media::HostCondition::LockedUnviewable
            ]
        );
    }

    #[test]
    fn caps_survive_the_wire_and_skip_unknown_entries() {
        let caps = media::CodecCaps {
            encode: vec![media::EncodeCap {
                codec: media::Codec::Hevc,
                chroma: media::Chroma::Yuv444,
                bit_depth: 8,
                max: media::Size::new(5120, 2880),
                max_fps: 60,
                ltr: true,
            }],
            decode: Vec::new(),
            probed_with: "M5 Pro".into(),
        };
        let mut on_wire = wire::CodecCaps::from_encoders(&caps);
        on_wire.caps.push(wire::CodecCap {
            codec: 7,
            ..wire::CodecCap::default()
        });
        assert_eq!(on_wire.encoders(), caps);
    }

    #[test]
    fn pointer_coordinates_must_fit_sixteen_bits() {
        let position = wire::PointerPosition {
            display: 1,
            x: 65_536,
            y: 0,
        };
        assert_eq!(
            media::PointerAt::try_from(&position),
            Err(ConvertError::OutOfRange("x"))
        );
    }

    #[test]
    fn button_needs_a_position() {
        let button = wire::Button {
            button: wire::ButtonKind::Left as i32,
            down: true,
            at: None,
        };
        assert_eq!(
            media::HostInput::try_from(&button),
            Err(ConvertError::Missing("at"))
        );
    }
}
