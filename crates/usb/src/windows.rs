/* =============================================================================================
 * Drives on Windows
 * ---------------------------------------------------------------------------------------------
 * Volumes with a letter, asked for without being an administrator. The device is the name of the
 * volume, which stays with it even if its letter goes to another drive.
 * =========================================================================================== */

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Parent, CM_Request_Device_EjectW, CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeFileBackedVirtual, BusTypeUsb, GetDiskFreeSpaceExW, GetLogicalDrives,
    GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_EJECT_MEDIA,
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY,
    StorageDeviceProperty,
};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

use crate::{Drive, tree::Root};

/* =============================================================================================
 * Finding drives
 * ---------------------------------------------------------------------------------------------
 * Only USB drives and those with removable media, and never the disk Windows runs from. Debug builds
 * also offer virtual disks, which stand for a USB drive in the tests. An empty card reader answers
 * with an error, and must not open a dialog. SAFETY: every pointer comes from a value that outlives
 * the call, with its real size, and every path ends in zero.
 * =========================================================================================== */

const READ_ONLY_VOLUME: u32 = 0x0008_0000;

struct Found {
    drive: Drive,
    letter: char,
    disk: u32,
    usb: bool,
}

pub fn drives() -> Result<Vec<Drive>> {
    Ok(find()?.into_iter().map(|found| found.drive).collect())
}

fn find() -> Result<Vec<Found>> {
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, null_mut()) };
    let mut windows = [0; 260];
    unsafe { GetSystemWindowsDirectoryW(windows.as_mut_ptr(), windows.len() as u32) };
    let system = char::from_u32(windows[0].into())
        .and_then(|letter| disk_number(&volume(letter, 0).ok()?).ok())
        .context("could not tell which disk Windows runs from")?;
    let letters = unsafe { GetLogicalDrives() };
    Ok(('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| letters & (1 << bit) != 0)
        .filter_map(|(_, letter)| describe(letter).ok().flatten())
        .filter(|found| found.disk != system)
        .collect())
}

fn describe(letter: char) -> Result<Option<Found>> {
    let handle = volume(letter, 0)?;
    let disk = disk_number(&handle)?;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut answer = [0u64; 128];
    control(
        &handle,
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(&query),
        &mut answer,
    )?;
    let device = unsafe { &*answer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>() };
    let usb = device.BusType == BusTypeUsb;
    let test = cfg!(debug_assertions) && device.BusType == BusTypeFileBackedVirtual;
    if !usb && !test && !device.RemovableMedia {
        return Ok(None);
    }

    let mount = format!("{letter}:\\");
    let path = wide(&mount);
    let (mut name, mut label, mut fs) = ([0; 64], [0; 64], [0; 64]);
    let (mut flags, mut free, mut size) = (0, 0, 0);
    done(unsafe {
        GetVolumeNameForVolumeMountPointW(path.as_ptr(), name.as_mut_ptr(), name.len() as u32)
    })?;
    done(unsafe {
        GetVolumeInformationW(
            path.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            null_mut(),
            null_mut(),
            &mut flags,
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    })?;
    done(unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut size, null_mut()) })?;
    let drive = Drive {
        device: text(&name),
        label: Some(text(&label)).filter(|label| !label.is_empty()),
        mount: Some(mount.into()),
        fs: text(&fs),
        size,
        free: Some(free),
        read_only: flags & READ_ONLY_VOLUME != 0,
    };
    Ok(Some(Found {
        drive,
        letter,
        disk,
        usb,
    }))
}

fn volume(letter: char, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .open(format!("\\\\.\\{letter}:"))
}

fn disk_number(device: &File) -> io::Result<u32> {
    let mut number: STORAGE_DEVICE_NUMBER = unsafe { std::mem::zeroed() };
    control(
        device,
        IOCTL_STORAGE_GET_DEVICE_NUMBER,
        None::<&()>,
        &mut number,
    )?;
    Ok(number.DeviceNumber)
}

fn control<I, O>(device: &File, code: u32, input: Option<&I>, output: &mut O) -> io::Result<()> {
    let mut returned = 0;
    done(unsafe {
        DeviceIoControl(
            device.as_raw_handle(),
            code,
            input.map_or(null(), |input| std::ptr::from_ref(input).cast()),
            input.map_or(0, |input| size_of_val(input) as u32),
            std::ptr::from_mut(output).cast(),
            size_of::<O>() as u32,
            &mut returned,
            null_mut(),
        )
    })
}

fn done(result: i32) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(wide: &[u16]) -> String {
    String::from_utf16_lossy(wide.split(|unit| *unit == 0).next().unwrap_or_default())
}

/* =============================================================================================
 * Opening the drive
 * ---------------------------------------------------------------------------------------------
 * By the name of its volume: if the drive goes away, that name leads nowhere.
 * =========================================================================================== */

fn current(drive: &Drive) -> Result<Found> {
    find()?
        .into_iter()
        .find(|found| found.drive.is(drive))
        .with_context(|| drive.gone())
}

pub fn open_root(drive: &Drive) -> Result<Root> {
    let now = current(drive)?;
    let mount = now.drive.writable(drive)?;
    Root::open(Path::new(&now.drive.device))
        .with_context(|| format!("no permission to write to {}", mount.display()))
}

/* =============================================================================================
 * Mounting and ejecting
 * ---------------------------------------------------------------------------------------------
 * Windows gives letters by itself. A USB drive is ejected whole, as "Safely Remove Hardware"
 * does: what is ejected is the parent of its disk, and Windows refuses while a file is open.
 * For a card or a virtual disk only the media is ejected: everything is written and it can be
 * removed, but Windows may show it again while it is there. SAFETY: as above; the list of
 * devices is released before leaving, and the detail starts with the size Windows expects.
 * =========================================================================================== */

pub fn mount(drive: &Drive) -> Result<()> {
    bail!("Windows has not given a letter to {}", drive.device)
}

pub fn eject(drive: &Drive) -> Result<()> {
    let now = current(drive)?;
    if !now.usb {
        return eject_media(now.letter);
    }
    let mut parent = 0;
    let found = unsafe { CM_Get_Parent(&mut parent, device_of(now.disk)?, 0) };
    ensure!(found == CR_SUCCESS, "could not find the USB device");
    let (mut veto, mut name) = (0, [0; 260]);
    let result = unsafe {
        CM_Request_Device_EjectW(parent, &mut veto, name.as_mut_ptr(), name.len() as u32, 0)
    };
    ensure!(
        result == CR_SUCCESS && veto == 0,
        "Windows refused to eject the drive ({result}, {veto}): {}",
        text(&name)
    );
    Ok(())
}

fn eject_media(letter: char) -> Result<()> {
    const READ_WRITE: u32 = 0xC000_0000;
    let volume = volume(letter, READ_WRITE)?;
    for code in [
        FSCTL_LOCK_VOLUME,
        FSCTL_DISMOUNT_VOLUME,
        IOCTL_STORAGE_EJECT_MEDIA,
    ] {
        control(&volume, code, None::<&()>, &mut ())
            .with_context(|| format!("could not eject {letter}: (step {code:#x})"))?;
    }
    Ok(())
}

fn device_of(disk: u32) -> Result<u32> {
    let flags = DIGCF_PRESENT | DIGCF_DEVICEINTERFACE;
    let list = unsafe { SetupDiGetClassDevsW(&GUID_DEVINTERFACE_DISK, null(), null_mut(), flags) };
    let mut index = 0;
    let found = loop {
        let mut interface: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
        interface.cbSize = size_of_val(&interface) as u32;
        let more = unsafe {
            SetupDiEnumDeviceInterfaces(
                list,
                null(),
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut interface,
            )
        };
        if more == 0 {
            break None;
        }
        index += 1;
        let mut info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        info.cbSize = size_of_val(&info) as u32;
        let mut detail = [0u32; 512];
        detail[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        let read = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                list,
                &interface,
                detail.as_mut_ptr().cast(),
                size_of_val(&detail) as u32,
                null_mut(),
                &mut info,
            )
        };
        let path: Vec<u16> = detail[1..]
            .iter()
            .flat_map(|two| [*two as u16, (*two >> 16) as u16])
            .take_while(|unit| *unit != 0)
            .collect();
        let device = OpenOptions::new()
            .access_mode(0)
            .open(OsString::from_wide(&path));
        if read != 0 && device.is_ok_and(|device| disk_number(&device).is_ok_and(|n| n == disk)) {
            break Some(info.DevInst);
        }
    };
    unsafe { SetupDiDestroyDeviceInfoList(list) };
    found.context("could not find the disk of the drive")
}
