use std::{collections::BTreeSet, fs, path::PathBuf};

use anyhow::{Context, Result};
use object::{
    Endianness, elf,
    read::elf::{Dyn, FileHeader},
};

pub(crate) fn needed(binaries: &[PathBuf]) -> Result<BTreeSet<String>> {
    let mut sonames = BTreeSet::new();
    for binary in binaries {
        let data = fs::read(binary).with_context(|| format!("reading {}", binary.display()))?;
        sonames.extend(
            needed_by(&data).with_context(|| format!("reading the ELF header of {}", binary.display()))?,
        );
    }
    Ok(sonames)
}

fn needed_by(data: &[u8]) -> Result<Vec<String>> {
    let header = elf::FileHeader64::<Endianness>::parse(data)?;
    let endian = header.endian()?;
    let sections = header.sections(endian, data)?;
    let Some((entries, strings)) = sections.dynamic(endian, data)? else {
        return Ok(Vec::new());
    };
    let strings = sections.strings(endian, data, strings)?;
    entries
        .iter()
        .filter(|entry| entry.d_tag(endian) == elf::DT_NEEDED)
        .map(|entry| Ok(String::from_utf8(entry.string(endian, strings)?.to_vec())?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_elf_is_refused() {
        assert!(needed_by(b"not an executable").is_err());
    }
}
