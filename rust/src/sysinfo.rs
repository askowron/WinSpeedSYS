//! One-shot collection of the data shown in the "System info" panel.

use crate::drive;
use crate::util::{MB, from_wide, wide};
use std::arch::x86_64::{__cpuid, __cpuid_count, _rdtsc};
use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW};
use windows_sys::Win32::Storage::FileSystem::{self as fs, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, GetUserNameW};

#[derive(Clone, Debug)]
pub struct Disk {
    pub model: String,
    pub bus: &'static str,
    pub size_gb: f64,
    pub index: u32, // \\.\PhysicalDriveN
}

#[derive(Clone, Default, Debug)]
pub struct SysInfo {
    pub cpu: String,
    pub cpuid: String,
    pub threads: usize,
    pub cores: usize,
    pub l2_kb: u32,
    pub l3_kb: u32,
    pub mhz: f64,
    pub ram_total_mb: f64,
    pub ram_free_mb: f64,
    pub page_file_mb: f64,
    pub ram_bandwidth: f64, // MB/s, quick probe
    pub gpu: String,
    pub gpu_memory_mb: f64,
    pub display_mode: String,
    pub disks: Vec<Disk>,
    pub volumes: Vec<Volume>,
    pub cdrom: Vec<(char, String)>, // letter, label (empty without a disc)
    pub bios: String,
    pub system: String,
    pub os: String,
    pub machine: String,       // computer \ user
    pub raw_disk_access: bool, // at least one drive opened for reading
}

#[derive(Clone, Copy, Default, Debug)]
pub struct MemoryStatus {
    pub total: u64,
    pub available: u64,
    pub committed: u64,
    pub commit_limit: u64, // physical memory + page files
}

/// A fixed drive letter; sizes in bytes.
#[derive(Clone, Debug)]
pub struct Volume {
    pub name: String,
    pub total: u64,
    pub free: u64,
}

pub fn memory_status() -> MemoryStatus {
    // SAFETY: plain C struct with its size field set as required.
    let m = unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut m);
        m
    };
    MemoryStatus {
        total: m.ullTotalPhys,
        available: m.ullAvailPhys,
        committed: m.ullTotalPageFile - m.ullAvailPageFile,
        commit_limit: m.ullTotalPageFile,
    }
}

/// Reads a string or DWORD value below HKEY_LOCAL_MACHINE; empty if missing.
fn registry(key: &str, value: &str) -> String {
    let mut buf = [0u16; 512];
    let (mut kind, mut size) = (0, size_of_val(&buf) as u32);
    // SAFETY: `size` is the size of `buf`; RegGetValueW terminates strings.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            RRF_RT_REG_SZ | RRF_RT_REG_DWORD,
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match (status, kind) {
        (0, REG_DWORD) => (buf[0] as u32 | (buf[1] as u32) << 16).to_string(),
        (0, _) => from_wide(&buf),
        _ => String::new(),
    }
}

fn cpu(info: &mut SysInfo) {
    let text = |regs: &[u32]| {
        let bytes: Vec<u8> = regs.iter().flat_map(|r| r.to_le_bytes()).take_while(|&b| b != 0).collect();
        String::from_utf8_lossy(&bytes).trim().to_string()
    };
    let id = __cpuid(0);
    let vendor = text(&[id.ebx, id.edx, id.ecx]);

    let eax = __cpuid(1).eax;
    let (stepping, model, family) = (eax & 0xF, eax >> 4 & 0xF, eax >> 8 & 0xF);
    let full_family = if family == 0xF { family + (eax >> 20 & 0xFF) } else { family };
    let full_model = if family == 6 || family == 0xF { (eax >> 16 & 0xF) << 4 | model } else { model };
    info.cpuid = format!("{:04X}  (Family {full_family}, Model {full_model}, Stepping {stepping})", eax & 0x0FFF_0FFF);

    let highest = __cpuid(0x8000_0000).eax;
    if highest >= 0x8000_0004 {
        let regs: Vec<u32> = (0x8000_0002..=0x8000_0004)
            .flat_map(|leaf| {
                let r = __cpuid(leaf);
                [r.eax, r.ebx, r.ecx, r.edx]
            })
            .collect();
        info.cpu = text(&regs);
    }

    // Intel describes each cache in leaf 4, AMD uses the older extended leaf.
    if vendor == "GenuineIntel" {
        for sub in 0..16 {
            let r = __cpuid_count(4, sub);
            if r.eax & 0x1F == 0 {
                break;
            }
            let (ways, partitions, line) = ((r.ebx >> 22) + 1, (r.ebx >> 12 & 0x3FF) + 1, (r.ebx & 0xFFF) + 1);
            let kb = (ways as u64 * partitions as u64 * line as u64 * (r.ecx as u64 + 1) / 1024) as u32;
            match r.eax >> 5 & 7 {
                2 => info.l2_kb = kb,
                3 => info.l3_kb = kb,
                _ => {}
            }
        }
    } else if highest >= 0x8000_0006 {
        let r = __cpuid(0x8000_0006);
        info.l2_kb = r.ecx >> 16;
        info.l3_kb = (r.edx >> 18) * 512;
    }

    info.threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    info.cores = physical_cores().unwrap_or(info.threads);

    // Clock estimate: time stamp counter over a known interval.
    // SAFETY: RDTSC exists on every x86-64 CPU.
    let (start, c0) = (Instant::now(), unsafe { _rdtsc() });
    std::thread::sleep(Duration::from_millis(40));
    let c1 = unsafe { _rdtsc() };
    info.mhz = (c1 - c0) as f64 / start.elapsed().as_secs_f64() / 1e6;
}

fn physical_cores() -> Option<usize> {
    // SAFETY: the first call reports the size; the u64 buffer is large enough
    // and sufficiently aligned. Entries are walked by their own Size field.
    unsafe {
        let mut len = 0u32;
        GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let base = buf.as_mut_ptr().cast::<u8>();
        if len == 0 || GetLogicalProcessorInformationEx(RelationProcessorCore, base.cast(), &mut len) == 0 {
            return None;
        }
        let (mut offset, mut count) = (0, 0);
        while offset < len as usize {
            let size = (&raw const (*base.add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()).Size).read();
            if size == 0 {
                break;
            }
            count += 1;
            offset += size as usize;
        }
        (count > 0).then_some(count)
    }
}

fn memory(info: &mut SysInfo) {
    let m = memory_status();
    info.ram_total_mb = m.total as f64 / MB;
    info.ram_free_mb = m.available as f64 / MB;
    info.page_file_mb = m.commit_limit as f64 / MB;

    const SIZE: usize = 32 * 1024 * 1024;
    const REPS: usize = 4;
    let src = vec![0x5Au8; SIZE];
    let mut dst = vec![1u8; SIZE]; // non-zero, so the pages are really there
    let start = Instant::now();
    for _ in 0..REPS {
        std::hint::black_box(&mut dst[..]).copy_from_slice(std::hint::black_box(&src));
    }
    info.ram_bandwidth = (SIZE * REPS) as f64 / MB / start.elapsed().as_secs_f64();
}

/// The few DXGI calls needed to name the GPU. windows-sys has no COM
/// interfaces, so the methods are called by their fixed vtable slots.
mod dxgi {
    use super::*;

    #[repr(C)]
    struct AdapterDesc1 {
        description: [u16; 128],
        ids: [u32; 4],
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        luid: [u32; 2],
        flags: u32,
    }

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    const IID_FACTORY1: Guid = Guid(0x770aae78, 0xf26f, 0x4dba, [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87]);

    #[link(name = "dxgi")]
    unsafe extern "system" {
        fn CreateDXGIFactory1(iid: *const Guid, out: *mut *mut c_void) -> i32;
    }

    const RELEASE: usize = 2;
    const GET_DESC1: usize = 10; // IDXGIAdapter1
    const ENUM_ADAPTERS1: usize = 12; // IDXGIFactory1
    const FLAG_SOFTWARE: u32 = 2;

    struct Com(*mut c_void);

    impl Com {
        /// SAFETY: self must be a live COM object with a method at `slot`.
        unsafe fn method(&self, slot: usize) -> *const c_void {
            unsafe { *(*self.0.cast::<*const *const c_void>()).add(slot) }
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: slot 2 of every COM object is IUnknown::Release.
            unsafe {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.method(RELEASE));
                release(self.0);
            }
        }
    }

    /// Name and dedicated memory (MB) of the first hardware adapter.
    pub fn first_adapter() -> Option<(String, f64)> {
        // SAFETY: slots and signatures follow dxgi.h; objects are released by Com.
        unsafe {
            let mut raw = null_mut();
            if CreateDXGIFactory1(&IID_FACTORY1, &mut raw) < 0 || raw.is_null() {
                return None;
            }
            let factory = Com(raw);
            let enum_adapters: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
                std::mem::transmute(factory.method(ENUM_ADAPTERS1));
            for i in 0.. {
                let mut raw = null_mut();
                if enum_adapters(factory.0, i, &mut raw) < 0 || raw.is_null() {
                    return None;
                }
                let adapter = Com(raw);
                let get_desc: unsafe extern "system" fn(*mut c_void, *mut AdapterDesc1) -> i32 =
                    std::mem::transmute(adapter.method(GET_DESC1));
                let mut desc: AdapterDesc1 = std::mem::zeroed();
                if get_desc(adapter.0, &mut desc) >= 0 && desc.flags & FLAG_SOFTWARE == 0 {
                    return Some((from_wide(&desc.description), desc.dedicated_video_memory as f64 / MB));
                }
            }
            None
        }
    }
}

fn gpu(info: &mut SysInfo) {
    if let Some((name, mb)) = dxgi::first_adapter() {
        (info.gpu, info.gpu_memory_mb) = (name, mb);
    }
    // SAFETY: C structs with their size fields set as required.
    unsafe {
        if info.gpu.is_empty() {
            let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
            dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            let ok = EnumDisplayDevicesW(null(), 0, &mut dd, 0) != 0;
            info.gpu = if ok { from_wide(&dd.DeviceString) } else { String::new() };
        }
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(null(), ENUM_CURRENT_SETTINGS, &mut dm) != 0 {
            info.display_mode = format!("{} x {} @ {} Hz", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency);
        }
    }
}

fn bus_name(bus: fs::STORAGE_BUS_TYPE) -> &'static str {
    #[allow(non_upper_case_globals)] // names from the Windows headers
    match bus {
        fs::BusTypeScsi => "SCSI",
        fs::BusTypeAtapi => "ATAPI",
        fs::BusTypeAta => "ATA",
        fs::BusTypeFibre => "Fibre Channel",
        fs::BusTypeUsb => "USB",
        fs::BusTypeRAID => "RAID",
        fs::BusTypeiScsi => "iSCSI",
        fs::BusTypeSas => "SAS",
        fs::BusTypeSata => "SATA",
        fs::BusTypeSd => "SD",
        fs::BusTypeMmc => "MMC",
        fs::BusTypeVirtual => "Virtual",
        fs::BusTypeFileBackedVirtual => "Virtual (file)",
        fs::BusTypeSpaces => "Storage Spaces",
        fs::BusTypeNvme => "NVMe",
        _ => "",
    }
}

/// Model and bus type as reported by the storage driver.
fn identify(file: &std::fs::File) -> Option<(String, &'static str)> {
    #[repr(C, align(8))]
    struct Buffer([u8; 1024]);
    let mut buf = Buffer([0; 1024]);
    // SAFETY: a zeroed query means "standard query of the device property";
    // the output buffer is aligned for the descriptor and its size is passed.
    let (vendor, product, bus) = unsafe {
        let query: STORAGE_PROPERTY_QUERY = std::mem::zeroed();
        let mut got = 0;
        let ok = DeviceIoControl(
            file.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            buf.0.as_mut_ptr().cast(),
            buf.0.len() as u32,
            &mut got,
            null_mut(),
        );
        if ok == 0 {
            return None;
        }
        let d = &*buf.0.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>();
        (d.VendorIdOffset as usize, d.ProductIdOffset as usize, d.BusType)
    };
    let text = |offset: usize| match buf.0.get(offset..) {
        Some(bytes) if offset > 0 => {
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).trim().to_string()
        }
        _ => String::new(),
    };
    let model = format!("{} {}", text(vendor), text(product)).trim().to_string();
    (!model.is_empty()).then(|| (model, bus_name(bus)))
}

fn disks(info: &mut SysInfo) {
    // Drive numbers can have gaps (e.g. after unplugging a USB disk), so probe
    // the whole range instead of stopping at the first missing one.
    for index in 0..32 {
        let file = match drive::open(index, 0) {
            Ok(f) => {
                info.raw_disk_access = true;
                f
            }
            // Without admin rights a query-only handle still identifies the drive.
            Err(_) => match drive::open_query(index) {
                Ok(f) => f,
                Err(_) => continue,
            },
        };
        let (model, bus) = identify(&file).unwrap_or_default();
        let size_gb = drive::geometry(&file).map_or(0.0, |g| g.bytes as f64 / MB / 1024.0);
        info.disks.push(Disk { model, bus, size_gb, index });
    }
}

/// Letter, root path and label of every drive of the given type.
fn drives(kind: u32) -> Vec<(char, Vec<u16>, String)> {
    // SAFETY: `root` is NUL-terminated and `label` is passed with its size.
    unsafe {
        let mask = GetLogicalDrives();
        (0..26u8)
            .filter(|i| mask & 1 << i != 0)
            .filter_map(|i| {
                let letter = (b'A' + i) as char;
                let root = wide(&format!("{letter}:\\"));
                if GetDriveTypeW(root.as_ptr()) != kind {
                    return None;
                }
                let mut label = [0u16; 261];
                GetVolumeInformationW(root.as_ptr(), label.as_mut_ptr(), 261, null_mut(), null_mut(), null_mut(), null_mut(), 0);
                Some((letter, root, from_wide(&label)))
            })
            .collect()
    }
}

fn volumes() -> Vec<Volume> {
    let size = |(letter, root, label): (char, Vec<u16>, String)| {
        let (mut total, mut free) = (0, 0);
        // SAFETY: `root` is NUL-terminated; the out-pointers are valid locals.
        let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), null_mut(), &mut total, &mut free) } != 0;
        (ok && total > 0).then(|| Volume { name: format!("{letter}: {label}"), total, free })
    };
    drives(DRIVE_FIXED).into_iter().filter_map(size).collect()
}

/// The registry still says "Windows 10" on Windows 11; only the build differs.
fn os_name(product: &str, version: &str, build: &str, revision: &str) -> String {
    let mut name = if product.is_empty() { "Windows".to_string() } else { product.to_string() };
    if build.parse().is_ok_and(|b: u32| b >= 22000) && name.starts_with("Windows 10") {
        name.replace_range(..10, "Windows 11");
    }
    if !version.is_empty() {
        name += &format!(" ({version})");
    }
    if !build.is_empty() {
        name += &format!(", Build {build}.{}", if revision.is_empty() { "0" } else { revision });
    }
    name
}

fn machine() -> String {
    let mut user = [0u16; 257];
    let mut len = user.len() as u32;
    // SAFETY: the buffer is passed with its size in characters.
    unsafe { GetUserNameW(user.as_mut_ptr(), &mut len) };
    let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    format!("{computer} \\ {}", from_wide(&user))
}

pub fn collect() -> SysInfo {
    let mut info = SysInfo::default();
    cpu(&mut info);
    memory(&mut info);
    gpu(&mut info);
    disks(&mut info);
    info.volumes = volumes();
    info.cdrom = drives(DRIVE_CDROM).into_iter().map(|(letter, _, label)| (letter, label)).collect();

    let bios = |v| registry(r"HARDWARE\DESCRIPTION\System\BIOS", v);
    info.bios = format!("{} {}, {}", bios("BIOSVendor"), bios("BIOSVersion"), bios("BIOSReleaseDate"));
    info.system = format!("{} {}", bios("SystemManufacturer"), bios("SystemProductName"));
    let nt = |v| registry(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", v);
    info.os = os_name(&nt("ProductName"), &nt("DisplayVersion"), &nt("CurrentBuildNumber"), &nt("UBR"));
    info.machine = machine();
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_11_is_recognized_by_build() {
        assert_eq!(os_name("Windows 10 Pro", "26H2", "26300", "10251"), "Windows 11 Pro (26H2), Build 26300.10251");
        assert_eq!(os_name("Windows 10 Pro", "22H2", "19045", ""), "Windows 10 Pro (22H2), Build 19045.0");
    }

    #[test]
    fn collects_plausible_data() {
        let i = collect();
        println!("{i:#?}");
        assert!(i.cores >= 1 && i.threads >= i.cores);
        assert!(i.mhz > 100.0 && i.ram_total_mb > 256.0 && i.ram_bandwidth > 0.0);
        assert!(!i.cpu.is_empty() && !i.gpu.is_empty() && i.os.starts_with("Windows"));
    }
}
