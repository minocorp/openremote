use x11rb::protocol::xproto::Atom;

use super::targets::Target;

x11rb::atom_manager! {
    pub(super) Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        INCR,
        UTF8_STRING,
        STRING,
        TEXT_PLAIN_UTF8: b"text/plain;charset=utf-8",
        TEXT_HTML: b"text/html",
        IMAGE_PNG: b"image/png",
        TEXT_URI_LIST: b"text/uri-list",
        OPENREMOTE_CLIPBOARD,
    }
}

impl Atoms {
    pub(super) fn atom(&self, target: Target) -> Atom {
        match target {
            Target::Utf8String => self.UTF8_STRING,
            Target::PlainUtf8 => self.TEXT_PLAIN_UTF8,
            Target::Latin1String => self.STRING,
            Target::Html => self.TEXT_HTML,
            Target::Png => self.IMAGE_PNG,
            Target::UriList => self.TEXT_URI_LIST,
        }
    }

    pub(super) fn target(&self, atom: Atom) -> Option<Target> {
        [
            Target::Utf8String,
            Target::PlainUtf8,
            Target::Latin1String,
            Target::Html,
            Target::Png,
            Target::UriList,
        ]
        .into_iter()
        .find(|&target| self.atom(target) == atom)
    }
}

#[cfg(test)]
pub(super) fn numbered() -> Atoms {
    Atoms {
        CLIPBOARD: 100,
        TARGETS: 101,
        INCR: 102,
        UTF8_STRING: 103,
        STRING: 104,
        TEXT_PLAIN_UTF8: 105,
        TEXT_HTML: 106,
        IMAGE_PNG: 107,
        TEXT_URI_LIST: 108,
        OPENREMOTE_CLIPBOARD: 109,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atoms_and_targets_map_both_ways() {
        let atoms = numbered();
        assert_eq!(atoms.target(atoms.atom(Target::Png)), Some(Target::Png));
        assert_eq!(
            atoms.target(atoms.atom(Target::Latin1String)),
            Some(Target::Latin1String)
        );
        assert_eq!(atoms.target(atoms.TARGETS), None);
        assert_eq!(atoms.target(0), None);
    }
}
