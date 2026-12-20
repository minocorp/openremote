use std::path::Path;

pub trait Paths: Send + Sync {
    fn app_data(&self) -> &Path;
    fn cache(&self) -> &Path;
    fn host_data(&self) -> &Path;

    fn free_bytes(&self, _folder: &Path) -> Option<u64> {
        None
    }
}
