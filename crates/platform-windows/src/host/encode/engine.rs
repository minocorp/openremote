use crate::gpu::vendor::Vendor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Engine {
    D3d12,
    Amf,
}

impl Engine {
    pub(crate) const fn for_vendor(vendor: Vendor) -> Self {
        match vendor {
            Vendor::Amd => Self::Amf,
            _ => Self::D3d12,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_encodes_with_amf_and_everyone_else_with_d3d12_video() {
        let cases = [
            (Vendor::Amd, Engine::Amf),
            (Vendor::Nvidia, Engine::D3d12),
            (Vendor::Intel, Engine::D3d12),
            (Vendor::Qualcomm, Engine::D3d12),
            (Vendor::Other(0x1234), Engine::D3d12),
        ];
        for (vendor, engine) in cases {
            assert_eq!(Engine::for_vendor(vendor), engine, "{vendor:?}");
        }
    }
}
