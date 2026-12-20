#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Qualcomm,
    Microsoft,
    Other(u32),
}

impl Vendor {
    pub(crate) const fn from_pci_id(id: u32) -> Self {
        match id {
            0x10de => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 => Self::Intel,
            0x5143 | 0x4d4f_4351 => Self::Qualcomm,
            0x1414 => Self::Microsoft,
            other => Self::Other(other),
        }
    }
}

pub(crate) fn driver_version_text(umd_version: u64) -> String {
    let part = |shift: u32| (umd_version >> shift) & 0xffff;
    format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0))
}

pub(crate) fn adapter_identity(description: &str, umd_version: u64) -> String {
    format!("{} {}", description.trim(), driver_version_text(umd_version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_vendor_ids_name_the_gpu_maker() {
        let cases = [
            (0x10de, Vendor::Nvidia),
            (0x1002, Vendor::Amd),
            (0x1022, Vendor::Amd),
            (0x8086, Vendor::Intel),
            (0x5143, Vendor::Qualcomm),
            (0x4d4f_4351, Vendor::Qualcomm),
            (0x1414, Vendor::Microsoft),
            (0x1af4, Vendor::Other(0x1af4)),
        ];
        for (id, vendor) in cases {
            assert_eq!(Vendor::from_pci_id(id), vendor, "{id:#x}");
        }
    }

    #[test]
    fn the_user_mode_driver_version_reads_as_four_dotted_words() {
        assert_eq!(driver_version_text(0x001f_0000_000f_1476), "31.0.15.5238");
        assert_eq!(driver_version_text(0), "0.0.0.0");
    }

    #[test]
    fn the_adapter_identity_names_the_gpu_and_its_driver() {
        assert_eq!(
            adapter_identity("Fake GPU 9000  ", 0x0020_0001_0002_0003),
            "Fake GPU 9000 32.1.2.3"
        );
    }
}
