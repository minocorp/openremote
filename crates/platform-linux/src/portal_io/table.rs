use super::regions::{Area, locate};
use super::typing::Typist;
use crate::pointer::Region;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub(super) struct Abilities {
    pub(super) absolute: bool,
    pub(super) button: bool,
    pub(super) scroll: bool,
    pub(super) keyboard: bool,
}

#[derive(Debug)]
struct Entry<H> {
    handle: H,
    abilities: Abilities,
    areas: Vec<Area>,
    typist: Option<Typist>,
    resumed: bool,
}

#[derive(Debug)]
pub(super) struct Table<H> {
    entries: Vec<Entry<H>>,
    last_pointer: Option<H>,
}

impl<H> Default for Table<H> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            last_pointer: None,
        }
    }
}

impl<H: Clone + PartialEq> Table<H> {
    pub(super) fn add(&mut self, handle: H, abilities: Abilities, areas: Vec<Area>, typist: Option<Typist>) {
        self.remove(&handle);
        self.entries.push(Entry {
            handle,
            abilities,
            areas,
            typist,
            resumed: false,
        });
    }

    pub(super) fn remove(&mut self, handle: &H) {
        self.entries.retain(|entry| entry.handle != *handle);
        if self.last_pointer.as_ref() == Some(handle) {
            self.last_pointer = None;
        }
    }

    pub(super) fn set_resumed(&mut self, handle: &H, resumed: bool) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.handle == *handle) {
            entry.resumed = resumed;
        }
    }

    pub(super) fn pointer(&mut self, display: Region, streams: &[Area]) -> Option<(&H, Region)> {
        let candidates = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.resumed && entry.abilities.absolute)
            .map(|(index, entry)| (index, entry.areas.as_slice()));
        let (index, region) = locate(display, streams, &candidates)?;
        let entry = self.entries.get(index)?;
        self.last_pointer = Some(entry.handle.clone());
        Some((&entry.handle, region))
    }

    pub(super) fn button(&self) -> Option<&H> {
        self.pick(|abilities| abilities.button)
    }

    pub(super) fn scroll(&self) -> Option<&H> {
        self.pick(|abilities| abilities.scroll)
    }

    pub(super) fn keyboard(&self) -> Option<&H> {
        self.pick(|abilities| abilities.keyboard)
    }

    pub(super) fn typing(&self) -> Option<(&H, &Typist)> {
        self.entries
            .iter()
            .filter(|entry| entry.resumed && entry.abilities.keyboard)
            .find_map(|entry| Some((&entry.handle, entry.typist.as_ref()?)))
    }

    fn pick(&self, able: impl Fn(&Abilities) -> bool) -> Option<&H> {
        let usable = |entry: &&Entry<H>| entry.resumed && able(&entry.abilities);
        self.last_pointer
            .as_ref()
            .and_then(|last| self.entries.iter().find(|entry| entry.handle == *last))
            .filter(usable)
            .or_else(|| self.entries.iter().find(usable))
            .map(|entry| &entry.handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Region = Region {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };
    const RIGHT: Region = Region {
        x: 1920,
        y: 0,
        w: 2560,
        h: 1440,
    };

    const POINTER: Abilities = Abilities {
        absolute: true,
        button: true,
        scroll: true,
        keyboard: false,
    };
    const KEYBOARD: Abilities = Abilities {
        absolute: false,
        button: false,
        scroll: false,
        keyboard: true,
    };

    fn area(rect: Region) -> Area {
        Area {
            rect,
            mapping_id: None,
        }
    }

    fn resumed_table() -> Table<u32> {
        let mut table = Table::default();
        table.add(1, POINTER, vec![area(LEFT)], None);
        table.add(2, POINTER, vec![area(RIGHT)], None);
        table.add(3, KEYBOARD, Vec::new(), None);
        for handle in [1, 2, 3] {
            table.set_resumed(&handle, true);
        }
        table
    }

    #[test]
    fn a_device_is_unusable_until_it_is_resumed() {
        let mut table = Table::default();
        table.add(1, POINTER, vec![area(LEFT)], None);
        assert_eq!(table.pointer(LEFT, &[]), None);
        assert_eq!(table.button(), None);
        table.set_resumed(&1, true);
        assert_eq!(table.pointer(LEFT, &[]), Some((&1, LEFT)));
        table.set_resumed(&1, false);
        assert_eq!(table.pointer(LEFT, &[]), None);
    }

    #[test]
    fn the_pointer_goes_to_the_device_whose_region_is_the_display() {
        let mut table = resumed_table();
        assert_eq!(table.pointer(RIGHT, &[]), Some((&2, RIGHT)));
        assert_eq!(table.pointer(LEFT, &[]), Some((&1, LEFT)));
    }

    #[test]
    fn buttons_and_scrolls_follow_the_device_that_moved_the_pointer() {
        let mut table = resumed_table();
        assert_eq!(table.button(), Some(&1));
        table.pointer(RIGHT, &[]);
        assert_eq!(table.button(), Some(&2));
        assert_eq!(table.scroll(), Some(&2));
        table.set_resumed(&2, false);
        assert_eq!(table.button(), Some(&1));
    }

    #[test]
    fn the_keyboard_is_found_independently_of_the_pointer() {
        let table = resumed_table();
        assert_eq!(table.keyboard(), Some(&3));
        assert!(table.typing().is_none());
    }

    #[test]
    fn typing_needs_a_keyboard_with_a_keymap() {
        let mut table = Table::default();
        table.add(1, KEYBOARD, Vec::new(), None);
        table.add(2, KEYBOARD, Vec::new(), Some(Typist::default()));
        table.set_resumed(&1, true);
        table.set_resumed(&2, true);
        assert_eq!(table.typing().map(|(handle, _)| *handle), Some(2));
    }

    #[test]
    fn a_removed_device_is_forgotten_and_the_pointer_memory_stays_correct() {
        let mut table = resumed_table();
        table.pointer(RIGHT, &[]);
        table.remove(&1);
        assert_eq!(table.button(), Some(&2));
        table.remove(&2);
        assert_eq!(table.button(), None);
        assert_eq!(table.keyboard(), Some(&3));
    }

    #[test]
    fn adding_a_device_again_replaces_the_old_entry() {
        let moved = Region {
            x: 5000,
            y: 0,
            w: 800,
            h: 600,
        };
        let mut table = resumed_table();
        table.add(1, POINTER, vec![area(moved)], None);
        assert!(table.pointer(LEFT, &[]).is_none());
        table.set_resumed(&1, true);
        assert_eq!(table.pointer(moved, &[]), Some((&1, moved)));
    }
}
