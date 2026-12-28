use crate::smc::Sensors;
use crate::{Cpu, Frame, Usage};
use std::ffi::CStr;
use std::io;
use std::ptr;
use std::time::UNIX_EPOCH;

type Ticks = Vec<[u32; 4]>;

fn model() -> io::Result<String> {
    let mut bytes = [0u8; 64];
    let mut len = bytes.len();
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.model".as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf8_lossy(&bytes[..len.saturating_sub(1)]).into_owned())
}

// Only request fixed-size Darwin integer and counter structures with no invalid bit patterns.
fn sysctl<T: Copy>(name: &CStr) -> Option<T> {
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    let mut len = size_of::<T>();
    unsafe {
        let rc = libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        );
        (rc == 0 && len == size_of::<T>()).then(|| value.assume_init())
    }
}

fn ticks(host: u32) -> Option<Ticks> {
    let mut data = ptr::null_mut();
    let mut cores = 0;
    let mut count = 0;
    unsafe {
        let rc = libc::host_processor_info(
            host,
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut cores,
            &mut data,
            &mut count,
        );
        if rc != 0 || data.is_null() {
            return None;
        }
        let bytes = count as usize * size_of::<libc::integer_t>();
        let ticks = (cores > 0 && bytes == cores as usize * size_of::<[u32; 4]>())
            .then(|| std::slice::from_raw_parts(data.cast::<[u32; 4]>(), cores as usize).to_vec());
        #[allow(deprecated)]
        libc::vm_deallocate(libc::mach_task_self(), data as usize, bytes);
        ticks
    }
}

fn load(before: Ticks, after: Ticks, super_cores: usize) -> Option<Cpu> {
    if before.len() != after.len() {
        return None;
    }
    let mut ticks = 0;
    let mut busy = 0;
    let mut cores: Vec<_> = before
        .into_iter()
        .zip(after)
        .map(|(a, b)| {
            let delta: [u64; 4] = std::array::from_fn(|i| b[i].wrapping_sub(a[i]).into());
            let total = delta.iter().sum::<u64>();
            let used = total - delta[libc::CPU_STATE_IDLE as usize];
            ticks += total;
            busy += used;
            (total > 0).then_some(used as f64 / total as f64)
        })
        .collect();
    // On M5 Pro the performance cores come first in Mach and last in AppleSMC.
    if super_cores <= cores.len() {
        cores.rotate_right(super_cores);
    }
    (ticks > 0).then_some(Cpu {
        busy: busy as f64 / ticks as f64,
        cores,
    })
}

fn ram(host: u32, capacity: u64, page: u64) -> Option<Usage> {
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let rc = unsafe {
        libc::host_statistics64(host, libc::HOST_VM_INFO64, (&raw mut vm).cast(), &mut count)
    };
    if rc != 0
        || count as usize * 4 < std::mem::offset_of!(libc::vm_statistics64, internal_page_count) + 4
    {
        return None;
    }
    // App memory excludes reclaimable file cache and purgeable pages.
    let pages = vm.internal_page_count.saturating_sub(vm.purgeable_count)
        + vm.wire_count
        + vm.compressor_page_count;
    Some(Usage {
        used: u64::from(pages) * page,
        capacity,
    })
}

fn volume(mount: &CStr) -> Option<Usage> {
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(mount.as_ptr(), &mut fs) } != 0
        || unsafe { CStr::from_ptr(fs.f_mntonname.as_ptr()) } != mount
        || fs.f_blocks == 0
    {
        return None;
    }
    let b = u64::from(fs.f_bsize);
    Some(Usage {
        used: fs.f_blocks.checked_sub(fs.f_bavail)? * b,
        capacity: fs.f_blocks * b,
    })
}

pub fn snapshot() -> Frame {
    #[allow(deprecated)]
    let host = unsafe { libc::mach_host_self() };
    let (first, finish) = crate::interval(|| ticks(host));
    let count = first.as_ref().map_or(0, Vec::len);
    let model = model().unwrap_or_default();
    let (name, split, super_cores) = match (model.as_str(), count) {
        ("Mac17,16", 18) => ("Mac Mini", 6, 6),
        ("Mac16,8", 14) => ("MacBook Pro", 4, 0),
        (id, _) if id.starts_with("Macmini") => ("Mac Mini", 0, 0),
        (id, _) if id.starts_with("MacBook") => ("MacBook", 0, 0),
        _ => ("macOS", 0, 0),
    };
    let (temps, package_temp) = Sensors::open(&model, count)
        .map(|s| s.read())
        .unwrap_or_default();
    let uptime = sysctl::<libc::timeval>(c"kern.boottime").and_then(|boot| {
        UNIX_EPOCH
            .elapsed()
            .ok()?
            .as_secs()
            .checked_sub(boot.tv_sec as u64)
    });
    Frame {
        name,
        logo: '\u{f179}',
        split,
        ip: crate::network::lan_ip(),
        temps,
        package_temp,
        uptime,
        ram: sysctl::<u64>(c"hw.memsize")
            .zip(sysctl::<u64>(c"hw.pagesize"))
            .and_then(|(capacity, page)| ram(host, capacity, page)),
        ssd: volume(c"/"),
        disk: volume(c"/Volumes/RamDisk"),
        cpu: first.and_then(|before| load(before, finish()?, super_cores)),
    }
}

#[test]
fn cpu_preserves_group_order_and_counts_all_busy_ticks_across_rollover() {
    let mut before = vec![[0; 4]; 18];
    let mut after = vec![[0, 0, 100, 0]; 18];
    before[12] = [u32::MAX - 2, 100, 300, 0];
    after[12] = [2, 103, 391, 1];
    after[0] = [80, 10, 10, 0];
    let cpu = load(before, after.clone(), 6).unwrap();
    assert!((cpu.busy * 18.0 - 0.99).abs() < 0.001);
    assert_eq!(cpu.cores[0], Some(0.09));
    assert_eq!(cpu.cores[6], Some(0.90));
    assert!(load(after.clone(), after, 6).is_none());
}
