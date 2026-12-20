use openremote_media::CallError;
use windows::Win32::Devices::Display::{
    QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS, SDC_ALLOW_CHANGES, SDC_APPLY, SDC_SAVE_TO_DATABASE,
    SDC_USE_SUPPLIED_DISPLAY_CONFIG,
};

use super::{
    arrangement::{self, Adapter, ArrangementError, NamedAdapter},
    config, records,
};
use crate::error::WindowsError;

pub(crate) fn capture() -> Result<Vec<u8>, WindowsError> {
    let config = config::query(QDC_ONLY_ACTIVE_PATHS)?;
    let mut layout =
        records::layout(&config).ok_or(WindowsError::Unavailable("a savable display arrangement"))?;
    layout.adapters = named(layout.adapters_in_use())?;
    arrangement::encode(&layout).ok_or(WindowsError::Unavailable("a savable display arrangement"))
}

pub(crate) fn restore(bytes: &[u8]) -> Result<(), CallError> {
    let saved = arrangement::decode(bytes).map_err(refused)?;
    let current = named(records::adapters(&config::query(QDC_ALL_PATHS)?))?;
    let layout = saved.relocated(&current).map_err(refused)?;
    let flags = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE;
    config::apply(&records::config(&layout), flags)?;
    Ok(())
}

fn refused(error: ArrangementError) -> CallError {
    CallError::Failed(error.to_string())
}

fn named(adapters: Vec<Adapter>) -> Result<Vec<NamedAdapter>, WindowsError> {
    adapters
        .into_iter()
        .map(|adapter| {
            Ok(NamedAdapter {
                adapter,
                device_path: config::adapter_device_path(records::luid(adapter))?,
            })
        })
        .collect()
}
