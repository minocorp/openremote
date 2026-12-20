use ::pipewire as pw;
use openremote_media::Size;
use pw::spa::{
    param::{
        ParamType,
        format::{FormatProperties, MediaSubtype, MediaType},
        video::{VideoFlags, VideoFormat, VideoInfoRaw},
    },
    pod::{ChoiceValue, Object, Property, PropertyFlags, Value},
    sys,
    utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes},
};

use crate::frame::{ABGR8888, ARGB8888, INVALID_MODIFIER, LINEAR_MODIFIER, XBGR8888, XRGB8888};

const FORMATS: [(VideoFormat, u32); 4] = [
    (VideoFormat::BGRx, XRGB8888),
    (VideoFormat::BGRA, ARGB8888),
    (VideoFormat::RGBx, XBGR8888),
    (VideoFormat::RGBA, ABGR8888),
];

const OFFERED_MODIFIERS: [u64; 2] = [LINEAR_MODIFIER, INVALID_MODIFIER];

const DAMAGE_REGIONS: (i32, i32, i32) = (16, 1, 64);
const CURSOR_EDGE: (u32, u32, u32) = (64, 1, 256);
const BUFFER_COUNT: (i32, i32, i32) = (4, 2, 8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Negotiated {
    pub(super) size: Size,
    pub(super) fourcc: u32,
    pub(super) modifier: Option<u64>,
}

pub(super) fn fourcc_of(format: VideoFormat) -> Option<u32> {
    FORMATS
        .iter()
        .find_map(|&(known, fourcc)| (known == format).then_some(fourcc))
}

pub(super) fn negotiated(info: VideoInfoRaw) -> Option<Negotiated> {
    let size = info.size();
    (size.width > 0 && size.height > 0).then_some(())?;
    Some(Negotiated {
        size: Size::new(size.width, size.height),
        fourcc: fourcc_of(info.format())?,
        modifier: info
            .flags()
            .contains(VideoFlags::MODIFIER)
            .then(|| info.modifier()),
    })
}

pub(super) fn enum_formats() -> Vec<Object> {
    let with_modifiers = FORMATS.iter().map(|&(format, _)| format_object(format, true));
    let without_modifiers = FORMATS.iter().map(|&(format, _)| format_object(format, false));
    with_modifiers.chain(without_modifiers).collect()
}

pub(super) fn buffers_param(negotiated: &Negotiated) -> Object {
    let data_types = if negotiated.modifier.is_some() {
        1 << sys::SPA_DATA_DmaBuf
    } else {
        (1 << sys::SPA_DATA_MemFd) | (1 << sys::SPA_DATA_MemPtr)
    };
    let (count, min, max) = BUFFER_COUNT;
    Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            Property::new(sys::SPA_PARAM_BUFFERS_buffers, int_range(count, min, max)),
            Property::new(sys::SPA_PARAM_BUFFERS_dataType, Value::Int(data_types)),
        ],
    }
}

pub(super) fn meta_params() -> Vec<Object> {
    let (regions, min_regions, max_regions) = DAMAGE_REGIONS;
    let region = size_int::<sys::spa_meta_region>();
    let (edge, min_edge, max_edge) = CURSOR_EDGE;
    vec![
        meta(
            sys::SPA_META_Header,
            Value::Int(size_int::<sys::spa_meta_header>()),
        ),
        meta(
            sys::SPA_META_VideoDamage,
            int_range(regions * region, min_regions * region, max_regions * region),
        ),
        meta(
            sys::SPA_META_Cursor,
            int_range(
                cursor_meta_size(edge, edge),
                cursor_meta_size(min_edge, min_edge),
                cursor_meta_size(max_edge, max_edge),
            ),
        ),
    ]
}

pub(super) fn cursor_meta_size(width: u32, height: u32) -> i32 {
    let header = size_int::<sys::spa_meta_cursor>() + size_int::<sys::spa_meta_bitmap>();
    let pixels = i32::try_from(u64::from(width) * u64::from(height) * 4).unwrap_or(i32::MAX);
    header.saturating_add(pixels)
}

fn meta(kind: u32, size: Value) -> Object {
    Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            Property::new(sys::SPA_PARAM_META_type, Value::Id(Id(kind))),
            Property::new(sys::SPA_PARAM_META_size, size),
        ],
    }
}

fn size_int<T>() -> i32 {
    i32::try_from(size_of::<T>()).unwrap_or(i32::MAX)
}

fn int_range(default: i32, min: i32, max: i32) -> Value {
    Value::Choice(ChoiceValue::Int(Choice(
        ChoiceFlags::empty(),
        ChoiceEnum::Range { default, min, max },
    )))
}

fn format_object(format: VideoFormat, with_modifiers: bool) -> Object {
    let mut properties = vec![
        Property::new(
            FormatProperties::MediaType.as_raw(),
            Value::Id(Id(MediaType::Video.as_raw())),
        ),
        Property::new(
            FormatProperties::MediaSubtype.as_raw(),
            Value::Id(Id(MediaSubtype::Raw.as_raw())),
        ),
        Property::new(
            FormatProperties::VideoFormat.as_raw(),
            Value::Id(Id(format.as_raw())),
        ),
    ];
    if with_modifiers {
        properties.push(modifier_property());
    }
    properties.push(Property::new(
        FormatProperties::VideoSize.as_raw(),
        Value::Choice(ChoiceValue::Rectangle(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: Rectangle {
                    width: 1920,
                    height: 1080,
                },
                min: Rectangle { width: 1, height: 1 },
                max: Rectangle {
                    width: 16384,
                    height: 16384,
                },
            },
        ))),
    ));
    properties.push(Property::new(
        FormatProperties::VideoFramerate.as_raw(),
        Value::Choice(ChoiceValue::Fraction(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: Fraction { num: 60, denom: 1 },
                min: Fraction { num: 0, denom: 1 },
                max: Fraction { num: 360, denom: 1 },
            },
        ))),
    ));
    Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties,
    }
}

fn modifier_property() -> Property {
    let modifiers: Vec<i64> = OFFERED_MODIFIERS
        .iter()
        .map(|modifier| i64::from_ne_bytes(modifier.to_ne_bytes()))
        .collect();
    Property {
        key: FormatProperties::VideoModifier.as_raw(),
        flags: PropertyFlags::MANDATORY,
        value: Value::Choice(ChoiceValue::Long(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Enum {
                default: modifiers[0],
                alternatives: modifiers,
            },
        ))),
    }
}

#[cfg(test)]
mod tests {
    use pw::spa::pod::{Pod, PodPropFlags};

    use super::*;
    use crate::pipewire::pod;

    fn has_modifier(object: &Object) -> bool {
        object
            .properties
            .iter()
            .any(|property| property.key == FormatProperties::VideoModifier.as_raw())
    }

    fn info(format: VideoFormat, modifier: Option<u64>) -> VideoInfoRaw {
        let mut info = VideoInfoRaw::new();
        info.set_format(format);
        info.set_size(Rectangle {
            width: 1920,
            height: 1080,
        });
        if let Some(modifier) = modifier {
            info.set_flags(VideoFlags::MODIFIER);
            info.set_modifier(modifier);
        }
        info
    }

    #[test]
    fn dmabuf_formats_are_offered_before_the_shared_memory_fallback() {
        let offered = enum_formats();
        assert_eq!(offered.len(), 8);
        assert!(offered[..4].iter().all(has_modifier));
        assert!(offered[4..].iter().all(|object| !has_modifier(object)));
    }

    #[test]
    fn the_four_packed_rgb_formats_map_to_drm_fourccs() {
        assert_eq!(fourcc_of(VideoFormat::BGRx), Some(XRGB8888));
        assert_eq!(fourcc_of(VideoFormat::BGRA), Some(ARGB8888));
        assert_eq!(fourcc_of(VideoFormat::RGBx), Some(XBGR8888));
        assert_eq!(fourcc_of(VideoFormat::RGBA), Some(ABGR8888));
        assert_eq!(fourcc_of(VideoFormat::NV12), None);
    }

    #[test]
    fn every_offer_serializes_into_a_valid_pod_with_a_mandatory_modifier_list() {
        for object in enum_formats() {
            let dmabuf = has_modifier(&object);
            let bytes = pod::serialize(object).unwrap();
            let parsed = Pod::from_bytes(&bytes).unwrap().as_object().unwrap();
            let modifier = parsed.find_prop(Id(FormatProperties::VideoModifier.as_raw()));
            assert_eq!(modifier.is_some(), dmabuf);
            if let Some(modifier) = modifier {
                assert!(modifier.flags().contains(PodPropFlags::MANDATORY));
            }
        }
    }

    #[test]
    fn a_fixated_modifier_means_dmabuf_buffers() {
        let negotiated = negotiated(info(VideoFormat::BGRx, Some(LINEAR_MODIFIER))).unwrap();
        assert_eq!(negotiated.modifier, Some(LINEAR_MODIFIER));
        assert_eq!(negotiated.fourcc, XRGB8888);
        assert_eq!(negotiated.size, Size::new(1920, 1080));
    }

    #[test]
    fn a_format_without_a_modifier_means_memory_buffers() {
        let negotiated = negotiated(info(VideoFormat::RGBA, None)).unwrap();
        assert_eq!(negotiated.modifier, None);
        assert_eq!(negotiated.fourcc, ABGR8888);
    }

    #[test]
    fn unknown_formats_and_empty_sizes_are_not_negotiated() {
        assert_eq!(negotiated(info(VideoFormat::NV12, None)), None);
        let mut empty = info(VideoFormat::BGRx, None);
        empty.set_size(Rectangle { width: 0, height: 0 });
        assert_eq!(negotiated(empty), None);
    }

    fn data_types(negotiated: &Negotiated) -> i32 {
        let object = buffers_param(negotiated);
        let property = object
            .properties
            .iter()
            .find(|property| property.key == sys::SPA_PARAM_BUFFERS_dataType)
            .unwrap();
        match property.value {
            Value::Int(types) => types,
            _ => panic!("data types are an int"),
        }
    }

    #[test]
    fn dmabuf_negotiation_allows_only_dmabuf_buffers() {
        let negotiated = Negotiated {
            size: Size::new(1, 1),
            fourcc: XRGB8888,
            modifier: Some(INVALID_MODIFIER),
        };
        assert_eq!(data_types(&negotiated), 1 << sys::SPA_DATA_DmaBuf);
    }

    #[test]
    fn memory_negotiation_allows_memfd_and_memptr_buffers() {
        let negotiated = Negotiated {
            size: Size::new(1, 1),
            fourcc: XRGB8888,
            modifier: None,
        };
        assert_eq!(
            data_types(&negotiated),
            (1 << sys::SPA_DATA_MemFd) | (1 << sys::SPA_DATA_MemPtr)
        );
    }

    #[test]
    fn header_damage_and_cursor_metadata_are_requested() {
        let kinds: Vec<Value> = meta_params()
            .into_iter()
            .map(|object| object.properties[0].value.clone())
            .collect();
        assert_eq!(
            kinds,
            [
                Value::Id(Id(sys::SPA_META_Header)),
                Value::Id(Id(sys::SPA_META_VideoDamage)),
                Value::Id(Id(sys::SPA_META_Cursor)),
            ]
        );
        for object in meta_params() {
            pod::serialize(object).unwrap();
        }
    }

    #[test]
    fn the_cursor_metadata_grows_with_its_bitmap() {
        let empty = cursor_meta_size(0, 0);
        assert_eq!(cursor_meta_size(256, 256) - empty, 256 * 256 * 4);
        assert!(empty > 0);
    }
}
