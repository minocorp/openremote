use std::{
    fs,
    path::{Path, PathBuf},
};

const SYSFS_DRM: &str = "/sys/class/drm";
const DEV_DRI: &str = "/dev/dri";
const RENDER_PREFIX: &str = "renderD";
const CARD_PREFIX: &str = "card";
const NVIDIA_DRIVER: &str = "nvidia";
const DRIVERS_WITHOUT_VAAPI_ENCODE: [&str; 2] = [NVIDIA_DRIVER, "nouveau"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RenderNode {
    pub(super) path: PathBuf,
    pub(super) card: Option<PathBuf>,
    pub(super) driver: String,
    pub(super) pci_address: String,
    pub(super) pci_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Backend {
    Nvenc(RenderNode),
    Vaapi(RenderNode),
}

impl Backend {
    pub(super) const fn node(&self) -> &RenderNode {
        match self {
            Self::Nvenc(node) | Self::Vaapi(node) => node,
        }
    }
}

pub(super) fn system_nodes() -> Vec<RenderNode> {
    discover(Path::new(SYSFS_DRM), Path::new(DEV_DRI))
}

pub(super) fn discover(sysfs_drm: &Path, dev_dri: &Path) -> Vec<RenderNode> {
    let Ok(entries) = fs::read_dir(sysfs_drm) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with(RENDER_PREFIX))
        .collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| describe(&sysfs_drm.join(&name).join("device"), dev_dri, &name))
        .collect()
}

fn describe(device: &Path, dev_dri: &Path, name: &str) -> Option<RenderNode> {
    let driver = fs::read_link(device.join("driver"))
        .ok()?
        .file_name()?
        .to_str()?
        .to_owned();
    let pci_address = fs::canonicalize(device).ok()?.file_name()?.to_str()?.to_owned();
    let pci_id = format!(
        "{}:{}",
        read_id(&device.join("vendor"))?,
        read_id(&device.join("device"))?
    );
    let card = fs::read_dir(device.join("drm"))
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|entry| entry.starts_with(CARD_PREFIX))
        .map(|entry| dev_dri.join(entry));
    Some(RenderNode {
        path: dev_dri.join(name),
        card,
        driver,
        pci_address,
        pci_id,
    })
}

fn read_id(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.trim().trim_start_matches("0x").to_ascii_lowercase())
}

pub(super) fn backends(nodes: &[RenderNode]) -> Vec<Backend> {
    let nvidia = nodes
        .iter()
        .filter(|node| node.driver == NVIDIA_DRIVER)
        .map(|node| Backend::Nvenc(node.clone()));
    let others = nodes
        .iter()
        .filter(|node| !DRIVERS_WITHOUT_VAAPI_ENCODE.contains(&node.driver.as_str()))
        .map(|node| Backend::Vaapi(node.clone()));
    nvidia.chain(others).collect()
}

pub(super) fn probe_key(identities: &[String]) -> String {
    identities.join("; ")
}

pub(super) fn nvenc_identity(node: &RenderNode, driver_version: &str) -> String {
    format!("nvenc {} {}", driver_version.trim(), node.pci_id)
}

pub(super) fn vaapi_identity(node: &RenderNode, vendor_string: &str) -> String {
    format!("vaapi {} {}", vendor_string.trim(), node.pci_id)
}

pub(super) fn open_first<T, F>(backends: &[Backend], mut open: F) -> Result<T, crate::error::LinuxError>
where
    F: FnMut(&Backend) -> Result<T, crate::error::LinuxError>,
{
    let mut last = crate::error::LinuxError::Unavailable("video encoder");
    for backend in backends {
        match open(backend) {
            Ok(opened) => return Ok(opened),
            Err(error) => {
                tracing::debug!(%error, node = %backend.node().path.display(), "encoder backend skipped");
                last = error;
            }
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::error::LinuxError;

    fn node(driver: &str, name: &str) -> RenderNode {
        RenderNode {
            path: PathBuf::from("/dev/dri").join(name),
            card: None,
            driver: driver.to_owned(),
            pci_address: "0000:01:00.0".to_owned(),
            pci_id: "10de:2684".to_owned(),
        }
    }

    fn fake_gpu(root: &Path, render: &str, card: &str, pci: &str, driver: &str, vendor: &str, device: &str) {
        let pci_dir = root.join("pci").join(pci);
        fs::create_dir_all(pci_dir.join("drm").join(card)).unwrap();
        fs::create_dir_all(pci_dir.join("drm").join(render)).unwrap();
        fs::write(pci_dir.join("vendor"), format!("{vendor}\n")).unwrap();
        fs::write(pci_dir.join("device"), format!("{device}\n")).unwrap();
        let drivers = root.join("drivers").join(driver);
        fs::create_dir_all(&drivers).unwrap();
        symlink(&drivers, pci_dir.join("driver")).unwrap();
        let class = root.join("class").join(render);
        fs::create_dir_all(&class).unwrap();
        symlink(&pci_dir, class.join("device")).unwrap();
    }

    #[test]
    fn render_nodes_are_read_from_sysfs_in_name_order() {
        let dir = tempfile::tempdir().unwrap();
        fake_gpu(
            dir.path(),
            "renderD129",
            "card1",
            "0000:00:02.0",
            "i915",
            "0x8086",
            "0x46A6",
        );
        fake_gpu(
            dir.path(),
            "renderD128",
            "card0",
            "0000:01:00.0",
            "nvidia",
            "0x10de",
            "0x2684",
        );
        let nodes = discover(&dir.path().join("class"), Path::new("/dev/dri"));
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].path, PathBuf::from("/dev/dri/renderD128"));
        assert_eq!(nodes[0].card, Some(PathBuf::from("/dev/dri/card0")));
        assert_eq!(nodes[0].driver, "nvidia");
        assert_eq!(nodes[0].pci_address, "0000:01:00.0");
        assert_eq!(nodes[0].pci_id, "10de:2684");
        assert_eq!(nodes[1].pci_id, "8086:46a6");
        assert_eq!(nodes[1].driver, "i915");
    }

    #[test]
    fn a_machine_without_drm_has_no_nodes() {
        assert_eq!(
            discover(Path::new("/nonexistent/class"), Path::new("/dev/dri")).len(),
            0
        );
    }

    #[test]
    fn nvidia_gets_nvenc_first_and_never_vaapi() {
        let nodes = [node("i915", "renderD129"), node("nvidia", "renderD128")];
        let order = backends(&nodes);
        assert_eq!(order.len(), 2);
        assert!(matches!(&order[0], Backend::Nvenc(found) if found.driver == "nvidia"));
        assert!(matches!(&order[1], Backend::Vaapi(found) if found.driver == "i915"));
    }

    #[test]
    fn nouveau_has_no_encoder_at_all() {
        assert_eq!(backends(&[node("nouveau", "renderD128")]).len(), 0);
    }

    #[test]
    fn amd_and_intel_use_vaapi() {
        let order = backends(&[node("amdgpu", "renderD128"), node("xe", "renderD129")]);
        assert!(order.iter().all(|backend| matches!(backend, Backend::Vaapi(_))));
        assert_eq!(order.len(), 2);
    }

    #[test]
    fn the_cache_key_changes_with_the_driver_and_the_device() {
        let gpu = node("nvidia", "renderD128");
        let old = probe_key(&[nvenc_identity(&gpu, "580.95.05\n")]);
        let new = probe_key(&[nvenc_identity(&gpu, "590.10")]);
        assert_ne!(old, new);
        let intel = probe_key(&[vaapi_identity(&gpu, "Intel iHD driver 24.1.0 ")]);
        assert_eq!(intel, "vaapi Intel iHD driver 24.1.0 10de:2684");
        assert_eq!(
            probe_key(&[old.clone(), intel.clone()]),
            format!("{old}; {intel}")
        );
    }

    #[test]
    fn the_first_backend_that_opens_wins() {
        let order = backends(&[node("nvidia", "renderD128"), node("i915", "renderD129")]);
        let mut tried = 0;
        let opened = open_first(&order, |backend| {
            tried += 1;
            match backend {
                Backend::Nvenc(_) => Err(LinuxError::Unavailable("nvenc")),
                Backend::Vaapi(_) => Ok("vaapi"),
            }
        });
        assert_eq!(opened.unwrap(), "vaapi");
        assert_eq!(tried, 2);
    }

    #[test]
    fn when_every_backend_fails_the_last_error_is_reported() {
        let order = backends(&[node("nvidia", "renderD128"), node("i915", "renderD129")]);
        let failed = open_first::<(), _>(&order, |backend| match backend {
            Backend::Nvenc(_) => Err(LinuxError::Unavailable("nvenc")),
            Backend::Vaapi(_) => Err(LinuxError::failed("vaapi", "no profile")),
        });
        assert!(matches!(failed, Err(LinuxError::Failed("vaapi", _))));
        assert!(matches!(
            open_first::<(), _>(&[], |_| Ok(())),
            Err(LinuxError::Unavailable("video encoder"))
        ));
    }
}
