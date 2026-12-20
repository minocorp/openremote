use windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_ADAPTER_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO,
        DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QUERY_DISPLAY_CONFIG_FLAGS,
        QueryDisplayConfig, SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig,
    },
    Foundation::{ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, LUID},
};

use crate::{
    error::{OsContext, WindowsError},
    win::wide::from_wide,
};

const QUERY_ATTEMPTS: usize = 4;

#[derive(Clone, Default)]
pub(crate) struct Config {
    pub(crate) paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    pub(crate) modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

pub(crate) fn query(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<Config, WindowsError> {
    for _ in 0..QUERY_ATTEMPTS {
        let (path_count, mode_count) = buffer_sizes(flags)?;
        if let Some(config) = query_sized(flags, path_count, mode_count)? {
            return Ok(config);
        }
    }
    Err(WindowsError::Unavailable("a stable display configuration"))
}

pub(crate) fn apply(config: &Config, flags: SET_DISPLAY_CONFIG_FLAGS) -> Result<(), WindowsError> {
    let status = unsafe { SetDisplayConfig(Some(&config.paths), Some(&config.modes), flags) };
    match status {
        0 => Ok(()),
        status if status.cast_unsigned() == ERROR_ACCESS_DENIED.0 => {
            Err(WindowsError::AccessDenied("the display configuration"))
        }
        status => Err(WindowsError::Os {
            call: "SetDisplayConfig",
            code: status,
        }),
    }
}

pub(crate) fn source_gdi_name(adapter: LUID, source: u32) -> Result<String, WindowsError> {
    let mut packet = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            adapter,
            source,
        ),
        ..Default::default()
    };
    device_info(&mut packet)?;
    Ok(from_wide(&packet.viewGdiDeviceName))
}

pub(crate) fn target_friendly_name(adapter: LUID, target: u32) -> Result<String, WindowsError> {
    let mut packet = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            adapter,
            target,
        ),
        ..Default::default()
    };
    device_info(&mut packet)?;
    Ok(from_wide(&packet.monitorFriendlyDeviceName))
}

pub(crate) fn adapter_device_path(adapter: LUID) -> Result<String, WindowsError> {
    let mut packet = DISPLAYCONFIG_ADAPTER_NAME {
        header: header::<DISPLAYCONFIG_ADAPTER_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME, adapter, 0),
        ..Default::default()
    };
    device_info(&mut packet)?;
    Ok(from_wide(&packet.adapterDevicePath))
}

fn buffer_sizes(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<(u32, u32), WindowsError> {
    let mut path_count = 0;
    let mut mode_count = 0;
    unsafe { GetDisplayConfigBufferSizes(flags, &raw mut path_count, &raw mut mode_count) }
        .ok()
        .os("GetDisplayConfigBufferSizes")?;
    Ok((path_count, mode_count))
}

fn query_sized(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
    mut path_count: u32,
    mut mode_count: u32,
) -> Result<Option<Config>, WindowsError> {
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    let status = unsafe {
        QueryDisplayConfig(
            flags,
            &raw mut path_count,
            paths.as_mut_ptr(),
            &raw mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if status == ERROR_INSUFFICIENT_BUFFER {
        return Ok(None);
    }
    status.ok().os("QueryDisplayConfig")?;
    paths.truncate(path_count as usize);
    modes.truncate(mode_count as usize);
    Ok(Some(Config { paths, modes }))
}

fn header<T>(
    kind: DISPLAYCONFIG_DEVICE_INFO_TYPE,
    adapter: LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: u32::try_from(size_of::<T>()).unwrap_or(u32::MAX),
        adapterId: adapter,
        id,
    }
}

fn device_info<T>(packet: &mut T) -> Result<(), WindowsError> {
    let status = unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(packet).cast()) };
    match status {
        0 => Ok(()),
        status => Err(WindowsError::Os {
            call: "DisplayConfigGetDeviceInfo",
            code: status,
        }),
    }
}
