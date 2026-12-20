use std::{fmt, path::PathBuf};

use bytes::Bytes;

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Size {
    pub w: u32,
    pub h: u32,
}

impl Size {
    pub const fn new(w: u32, h: u32) -> Self {
        Self { w, h }
    }

    pub const fn fits_within(self, max: Self) -> bool {
        self.w <= max.w && self.h <= max.h
    }

    pub const fn area(self) -> u64 {
        self.w as u64 * self.h as u64
    }
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub const fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> u32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> u32 {
        self.y + self.h
    }

    pub const fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > x && bottom > y).then(|| Self::new(x, y, right - x, bottom - y))
    }
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Codec {
    H264,
    Hevc,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chroma {
    Yuv420,
    Yuv422,
    Yuv444,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorSpace {
    Srgb,
    DisplayP3,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EncodeCap {
    pub codec: Codec,
    pub chroma: Chroma,
    pub bit_depth: u8,
    pub max: Size,
    pub max_fps: u32,
    pub ltr: bool,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecodeCap {
    pub codec: Codec,
    pub chroma: Chroma,
    pub bit_depth: u8,
    pub max: Size,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodecCaps {
    pub encode: Vec<EncodeCap>,
    pub decode: Vec<DecodeCap>,
    pub probed_with: String,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamRequest {
    pub epoch: u16,
    pub display: u32,
    pub codec: Codec,
    pub chroma: Chroma,
    pub bit_depth: u8,
    pub pixel_size: Size,
    pub fps: u32,
    pub bitrate: u32,
    pub ltr: bool,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamParams {
    pub codec: Codec,
    pub chroma: Chroma,
    pub bit_depth: u8,
    pub pixel_size: Size,
    pub fps: u32,
    pub color: ColorSpace,
    pub ltr: bool,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFrame {
    pub epoch: u16,
    pub frame: u32,
    pub keyframe: bool,
    pub ltr: bool,
    pub capture_us: u64,
    pub ready_us: u64,
    pub data: Bytes,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    pub id: u32,
    pub name: String,
    pub pixel_size: Size,
    pub logical_size: Size,
    pub scale_milli: u32,
    pub refresh_millihz: u32,
    pub origin: Point,
    pub is_primary: bool,
    pub is_virtual: bool,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMode {
    pub pixel_size: Size,
    pub scale_milli: u32,
    pub refresh_millihz: u32,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arrangement(pub Bytes);

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorShape {
    pub id: u64,
    pub png: Bytes,
    pub hotspot: Point,
    pub scale_milli: u32,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorPosition {
    pub display: u32,
    pub x: u16,
    pub y: u16,
    pub visible: bool,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CursorUpdate {
    Shape(CursorShape),
    Set { id: u64, visible: bool },
    Position { display: u32, x: u16, y: u16 },
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefineTile {
    pub rect: Rect,
    pub qoi: Bytes,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackendFailure {
    CaptureLost,
    EncoderLost,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HostCondition {
    ScreenPermissionMissing,
    InputPermissionMissing,
    LockedUnviewable,
    ConsentRequired,
    UnattendedOff,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PermissionKind {
    Screen,
    Input,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    View,
    Control,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemState {
    pub conditions: Vec<HostCondition>,
    pub missing_permissions: Vec<PermissionKind>,
    pub secure_desktop: bool,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RepeatPolicy {
    HostGenerates {
        delay_ms: u32,
        interval_ms: u32,
    },
    #[default]
    OsGenerates,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputPolicy {
    pub repeat: RepeatPolicy,
    pub paste_shortcut: Vec<u32>,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndicatorInfo {
    pub device_name: String,
    pub user_name: String,
    pub role: Role,
}

pub struct IndicatorText {
    title: Box<dyn Fn(&IndicatorInfo) -> String + Send + Sync>,
    end: String,
}

impl IndicatorText {
    pub fn new(title: impl Fn(&IndicatorInfo) -> String + Send + Sync + 'static, end: String) -> Self {
        Self {
            title: Box::new(title),
            end,
        }
    }

    pub fn title(&self, info: &IndicatorInfo) -> String {
        (self.title)(info)
    }

    pub fn end(&self) -> &str {
        &self.end
    }
}

impl fmt::Debug for IndicatorText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IndicatorText")
            .field("end", &self.end)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PointerAt {
    pub display: u32,
    pub x: u16,
    pub y: u16,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollUnit {
    Line,
    Pixel,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollPhase {
    None,
    Began,
    Changed,
    Ended,
    MomentumBegan,
    MomentumChanged,
    MomentumEnded,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostInput {
    Key {
        usage: u32,
        down: bool,
    },
    Button {
        button: MouseButton,
        down: bool,
        at: PointerAt,
    },
    Scroll {
        dx: i32,
        dy: i32,
        unit: ScrollUnit,
        phase: ScrollPhase,
        at: PointerAt,
    },
    PointerMove(PointerAt),
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ClipboardFormat {
    Text,
    Html,
    Png,
    Files,
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardData {
    Text(String),
    Html(String),
    Png(Bytes),
    Files(Vec<PathBuf>),
}

impl ClipboardData {
    pub const fn format(&self) -> ClipboardFormat {
        match self {
            Self::Text(_) => ClipboardFormat::Text,
            Self::Html(_) => ClipboardFormat::Html,
            Self::Png(_) => ClipboardFormat::Png,
            Self::Files(_) => ClipboardFormat::Files,
        }
    }
}

#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    #[error("not supported on this host")]
    Unsupported,
    #[error("permission denied")]
    PermissionDenied,
    #[error("not found")]
    NotFound,
    #[error("backend is unreachable")]
    Disconnected,
    #[error("timed out")]
    TimedOut,
    #[error("{0}")]
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice(role: Role) -> IndicatorInfo {
        IndicatorInfo {
            device_name: "iPad".to_owned(),
            user_name: "alice@example.com".to_owned(),
            role,
        }
    }

    fn spelled_out() -> IndicatorText {
        IndicatorText::new(
            |info| format!("{} on {} ({:?})", info.user_name, info.device_name, info.role),
            "End".to_owned(),
        )
    }

    #[test]
    fn the_indicator_text_titles_each_session_with_the_words_it_was_given() {
        let text = spelled_out();
        assert_eq!(text.title(&alice(Role::View)), "alice@example.com on iPad (View)");
        assert_eq!(
            text.title(&alice(Role::Control)),
            "alice@example.com on iPad (Control)"
        );
        assert_eq!(text.end(), "End");
    }

    #[test]
    fn debugging_the_indicator_text_shows_its_end_word() {
        assert_eq!(
            format!("{:?}", spelled_out()),
            r#"IndicatorText { end: "End", .. }"#
        );
    }
}
