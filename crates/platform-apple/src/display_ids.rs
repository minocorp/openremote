use std::sync::{Mutex, MutexGuard, PoisonError};

use objc2_core_graphics::{CGDirectDisplayID, CGGetOnlineDisplayList, CGMainDisplayID};

const MAX_WIRE_ID: u32 = 65_535;
const MAX_DISPLAYS: u32 = 64;

static TABLE: Mutex<IdTable> = Mutex::new(IdTable::new());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Screen {
    pub(crate) native: CGDirectDisplayID,
    pub(crate) wire: u32,
}

impl Screen {
    pub(crate) fn from_wire(wire: u32) -> Option<Self> {
        let native = native_id(wire)?;
        Some(Self {
            native,
            wire: wire_id(native)?,
        })
    }
}

#[derive(Debug)]
pub(crate) struct IdTable {
    assigned: Vec<(u32, CGDirectDisplayID)>,
}

impl IdTable {
    pub(crate) const fn new() -> Self {
        Self { assigned: Vec::new() }
    }

    pub(crate) fn wire(&mut self, native: CGDirectDisplayID) -> Option<u32> {
        if let Some(&(wire, _)) = self.assigned.iter().find(|(_, known)| *known == native) {
            return Some(wire);
        }
        let taken = |id: &u32| self.assigned.iter().any(|(wire, _)| wire == id);
        let wire = if (1..=MAX_WIRE_ID).contains(&native) && !taken(&native) {
            native
        } else {
            (1..=MAX_WIRE_ID).rev().find(|id| !taken(id))?
        };
        self.assigned.push((wire, native));
        Some(wire)
    }

    pub(crate) fn native(&self, wire: u32) -> Option<CGDirectDisplayID> {
        self.assigned
            .iter()
            .find(|(known, _)| *known == wire)
            .map(|&(_, native)| native)
    }
}

pub(crate) fn wire_id(native: CGDirectDisplayID) -> Option<u32> {
    table().wire(native)
}

pub(crate) fn native_id(wire: u32) -> Option<CGDirectDisplayID> {
    if wire == 0 {
        return Some(CGMainDisplayID());
    }
    let mut table = table();
    if table.native(wire).is_none() {
        for native in online_displays() {
            table.wire(native);
        }
    }
    table.native(wire)
}

pub(crate) fn online_displays() -> Vec<CGDirectDisplayID> {
    let mut displays = vec![0; MAX_DISPLAYS as usize];
    let mut count = 0u32;
    let status = unsafe { CGGetOnlineDisplayList(MAX_DISPLAYS, displays.as_mut_ptr(), &raw mut count) };
    if status.0 != 0 {
        return Vec::new();
    }
    displays.truncate(count as usize);
    displays
}

fn table() -> MutexGuard<'static, IdTable> {
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_native_ids_are_used_as_they_are() {
        let mut table = IdTable::new();
        assert_eq!(table.wire(1), Some(1));
        assert_eq!(table.wire(3), Some(3));
        assert_eq!(table.native(3), Some(3));
    }

    #[test]
    fn large_native_ids_are_mapped_from_the_top_of_the_wire_range() {
        let mut table = IdTable::new();
        assert_eq!(table.wire(0x4280_0f3c), Some(65_535));
        assert_eq!(table.wire(0x0000_0000), Some(65_534));
        assert_eq!(table.native(65_535), Some(0x4280_0f3c));
    }

    #[test]
    fn a_display_keeps_its_wire_id_for_the_life_of_the_process() {
        let mut table = IdTable::new();
        let first = table.wire(0x7000_0001);
        table.wire(2);
        assert_eq!(table.wire(0x7000_0001), first);
    }

    #[test]
    fn a_small_native_id_already_taken_gets_another_wire_id() {
        let mut table = IdTable::new();
        table.assigned.push((5, 0x8000_0000));
        assert_eq!(table.wire(5), Some(65_535));
        assert_eq!(table.native(5), Some(0x8000_0000));
    }

    #[test]
    fn unknown_wire_ids_have_no_display() {
        assert_eq!(IdTable::new().native(9), None);
    }

    #[test]
    fn wire_id_zero_means_the_main_display() {
        assert_eq!(native_id(0), Some(CGMainDisplayID()));
    }

    #[test]
    fn every_online_display_resolves_through_its_wire_id() {
        let online = online_displays();
        assert_ne!(online, Vec::<CGDirectDisplayID>::new());
        for native in online {
            let wire = wire_id(native).unwrap();
            assert!((1..=MAX_WIRE_ID).contains(&wire));
            assert_eq!(Screen::from_wire(wire), Some(Screen { native, wire }));
        }
    }
}
