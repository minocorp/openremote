const OFFSET: u32 = 0x811c_9dc5;
const PRIME: u32 = 0x0100_0193;

pub(crate) fn display_id(name: &str) -> u32 {
    let hash = name
        .bytes()
        .fold(OFFSET, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(PRIME));
    hash.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_connector_name_always_gives_the_same_id() {
        assert_eq!(display_id("HDMI-A-1"), display_id("HDMI-A-1"));
        assert_ne!(display_id("HDMI-A-1"), display_id("HDMI-A-2"));
    }

    #[test]
    fn ids_follow_fnv_1a() {
        assert_eq!(display_id("a"), 0xe40c_292c);
        assert_eq!(display_id(""), OFFSET);
    }

    #[test]
    fn ids_are_never_zero() {
        assert_ne!(display_id("eDP-1"), 0);
    }
}
