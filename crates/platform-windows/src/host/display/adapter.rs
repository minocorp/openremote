use windows::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                CM_DRP_HARDWAREID, CM_Get_DevNode_Registry_PropertyW, CM_Get_Device_Interface_PropertyW,
                CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CONFIGRET, CR_BUFFER_SMALL, CR_SUCCESS,
            },
            Properties::{DEVPKEY_Device_InstanceId, DEVPROPTYPE},
        },
        Foundation::LUID,
    },
    core::PCWSTR,
};

use super::{config, vdd};
use crate::{error::WindowsError, win::wide::wide};

const DEVICE_ID_UNITS: usize = 201;

#[derive(Debug, Default)]
pub(crate) struct DriverAdapters {
    known: Vec<((u32, i32), bool)>,
}

impl DriverAdapters {
    pub(crate) fn drives(&mut self, adapter: LUID) -> bool {
        let key = (adapter.LowPart, adapter.HighPart);
        if let Some(&(_, driven)) = self.known.iter().find(|(seen, _)| *seen == key) {
            return driven;
        }
        let driven = driver_adapter(adapter).unwrap_or_else(|error| {
            tracing::debug!(%error, "could not identify a display adapter");
            false
        });
        self.known.push((key, driven));
        driven
    }
}

fn driver_adapter(adapter: LUID) -> Result<bool, WindowsError> {
    let interface = wide(&config::adapter_device_path(adapter)?);
    let instance = interface_instance_id(&interface)?;
    let node = locate(&instance)?;
    Ok(vdd::names_the_driver(&hardware_ids(node)?))
}

fn interface_instance_id(interface: &[u16]) -> Result<Vec<u16>, WindowsError> {
    let mut instance = vec![0_u16; DEVICE_ID_UNITS];
    let mut size = u32::try_from(instance.len() * size_of::<u16>()).unwrap_or(u32::MAX);
    let mut kind = DEVPROPTYPE::default();
    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(interface.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &raw mut kind,
            Some(instance.as_mut_ptr().cast()),
            &raw mut size,
            0,
        )
    };
    checked(result, "CM_Get_Device_Interface_PropertyW")?;
    Ok(instance)
}

fn locate(instance: &[u16]) -> Result<u32, WindowsError> {
    let mut node = 0;
    let result =
        unsafe { CM_Locate_DevNodeW(&raw mut node, PCWSTR(instance.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) };
    checked(result, "CM_Locate_DevNodeW")?;
    Ok(node)
}

fn hardware_ids(node: u32) -> Result<Vec<u16>, WindowsError> {
    let mut size = 0;
    let result =
        unsafe { CM_Get_DevNode_Registry_PropertyW(node, CM_DRP_HARDWAREID, None, None, &raw mut size, 0) };
    if result != CR_BUFFER_SMALL {
        checked(result, "CM_Get_DevNode_Registry_PropertyW")?;
        return Ok(Vec::new());
    }
    let mut ids = vec![0_u16; (size as usize).div_ceil(size_of::<u16>())];
    let result = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            CM_DRP_HARDWAREID,
            None,
            Some(ids.as_mut_ptr().cast()),
            &raw mut size,
            0,
        )
    };
    checked(result, "CM_Get_DevNode_Registry_PropertyW")?;
    Ok(ids)
}

fn checked(result: CONFIGRET, call: &'static str) -> Result<(), WindowsError> {
    if result == CR_SUCCESS {
        Ok(())
    } else {
        Err(WindowsError::Os {
            call,
            code: result.0.cast_signed(),
        })
    }
}
