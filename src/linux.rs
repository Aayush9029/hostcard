use crate::{Cpu, Frame, Usage};
use std::collections::HashMap;
use std::ffi::CStr;
use std::fs::{self, File};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Clone, Copy)]
struct Time {
    busy: u64,
    idle: u64,
    steal: u64,
}

struct Sample {
    total: Time,
    cpus: Vec<(usize, Time)>,
    runtime: Option<(Instant, u64)>,
}

fn topology(sample: &Sample) -> Vec<usize> {
    let mut groups = HashMap::new();
    sample
        .cpus
        .iter()
        .map(|&(id, _)| {
            let path = format!("/sys/devices/system/cpu/cpu{id}/topology/thread_siblings_list");
            let key = fs::read_to_string(path).unwrap_or_else(|_| format!("cpu{id}"));
            let next = groups.len();
            *groups.entry(key).or_insert(next)
        })
        .collect()
}

fn read_at<'a>(file: &File, buf: &'a mut [u8]) -> Option<&'a str> {
    let n = file.read_at(buf, 0).ok()?;
    std::str::from_utf8(&buf[..n]).ok()
}

fn runtime(file: &File, total: Time) -> Option<(Instant, u64)> {
    let mut buf = [0; 512];
    let used = read_at(file, &mut buf)?
        .lines()
        .find_map(|s| s.strip_prefix("usage_usec "))?
        .parse::<u64>()
        .ok()?;
    let at = Instant::now();
    // A container's cpu.stat can describe just its own processes. Check against host CPU time.
    let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    let host = (total.busy - total.steal)
        .checked_mul(1_000_000)?
        .checked_div(hz)?;
    (used.abs_diff(host) < 1_000_000).then_some((at, used))
}

fn ticks(stat: &str, cgroup: Option<&File>) -> Option<Sample> {
    let mut total = None;
    let mut cpus = Vec::new();
    for line in stat.lines().take_while(|line| line.starts_with("cpu")) {
        let mut fields = line.split_ascii_whitespace();
        let id = fields.next()?.strip_prefix("cpu")?;
        let mut next = || fields.next()?.parse::<u64>().ok();
        // Guest time is already part of user and nice. Count I/O wait as idle.
        let active = next()? + next()? + next()?;
        let idle = next()? + next()?;
        let interrupts = next()? + next()?;
        let steal = next()?;
        let time = Time {
            busy: active + interrupts + steal,
            idle,
            steal,
        };
        if id.is_empty() {
            total = Some(time);
        } else {
            cpus.push((id.parse().ok()?, time));
        }
    }
    let total = total?;
    Some(Sample {
        total,
        cpus,
        runtime: cgroup.and_then(|file| runtime(file, total)),
    })
}

fn fraction(before: Time, after: Time) -> Option<f64> {
    let busy = after.busy.checked_sub(before.busy)?;
    let total = busy + after.idle.saturating_sub(before.idle);
    (total > 0).then(|| busy as f64 / total as f64)
}

fn load(before: Sample, after: Sample, topology: &[usize]) -> Option<Cpu> {
    let mut busy = fraction(before.total, after.total)?;
    if before.cpus.len() != after.cpus.len()
        || before.cpus.iter().zip(&after.cpus).any(|(a, b)| a.0 != b.0)
    {
        return Some(Cpu {
            busy,
            cores: Vec::new(),
        });
    }
    let mut groups = vec![(0., 0u32); topology.iter().max().map_or(0, |n| n + 1)];
    // Average thread loads, since siblings can straddle different tick boundaries.
    for ((a, b), &core) in before.cpus.iter().zip(&after.cpus).zip(topology) {
        if let Some(used) = fraction(a.1, b.1) {
            groups[core].0 += used;
            groups[core].1 += 1;
        }
    }
    if let (Some((t0, start)), Some((t1, end))) = (before.runtime, after.runtime)
        && before.total.steal == after.total.steal
        && let Some(delta) = end.checked_sub(start)
        && t1 > t0
        && !topology.is_empty()
    {
        let capacity = (t1 - t0).as_secs_f64() * 1e6 * topology.len() as f64;
        busy = (delta as f64 / capacity).clamp(0., 1.);
    }
    let cores = groups
        .into_iter()
        .map(|(total, n)| (n > 0).then(|| total / f64::from(n)))
        .collect();
    Some(Cpu { busy, cores })
}

fn ram(info: &str) -> Option<Usage> {
    let kib = |key: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_ascii_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    let capacity = kib("MemTotal:")?;
    let used = capacity.checked_sub(kib("MemAvailable:")?)?;
    (capacity > 0).then_some(Usage { used, capacity })
}

fn volume(path: &CStr, ramdisk: bool) -> Option<Usage> {
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(path.as_ptr(), &mut fs) } != 0
        || fs.f_blocks == 0
        || (ramdisk && fs.f_type != libc::TMPFS_MAGIC)
    {
        return None;
    }
    let block = fs.f_bsize as u64;
    let used = fs.f_blocks.checked_sub(fs.f_bfree)? * block;
    let capacity = used + fs.f_bavail * block;
    (capacity > 0).then_some(Usage { used, capacity })
}

fn temperature() -> Option<f32> {
    let read = |path: PathBuf| {
        fs::read_to_string(path)
            .ok()?
            .trim()
            .parse::<f32>()
            .ok()
            .map(|v| v / 1000.)
            .filter(|t| *t > 0. && *t < 130.)
    };
    let mut hottest: Option<f32> = None;
    for dir in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let path = dir.path();
        let Ok(driver) = fs::read_to_string(path.join("name")) else {
            continue;
        };
        let mut fallback = None;
        let mut primary = None;
        match driver.trim() {
            "k10temp" | "coretemp" | "zenpower" => {
                let Ok(files) = fs::read_dir(&path) else {
                    continue;
                };
                for entry in files.flatten() {
                    let name = entry.file_name();
                    let Some(base) = name.to_str().and_then(|s| s.strip_suffix("_label")) else {
                        continue;
                    };
                    let Ok(label) = fs::read_to_string(entry.path()) else {
                        continue;
                    };
                    let temp = || read(path.join(format!("{base}_input")));
                    match label.trim() {
                        "Tdie" => primary = temp(),
                        "Tctl" => fallback = temp(),
                        key if key.starts_with("Package id") => primary = temp(),
                        _ => {}
                    }
                }
            }
            "cpu_thermal" | "cpu-thermal" => primary = read(path.join("temp1_input")),
            _ => continue,
        }
        if let Some(t) = primary.or(fallback) {
            hottest = Some(hottest.map_or(t, |old| old.max(t)));
        }
    }
    hottest
}

fn uptime() -> Option<u64> {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    (unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) } == 0).then_some(t.tv_sec as u64)
}

pub fn snapshot() -> Frame {
    let cgroup = File::open("/sys/fs/cgroup/cpu.stat").ok();
    let (first, finish) =
        crate::interval(|| ticks(&fs::read_to_string("/proc/stat").ok()?, cgroup.as_ref()));
    let mapping = first.as_ref().map(topology).unwrap_or_default();
    let omarchy = std::path::Path::new("/usr/share/omarchy").is_dir()
        || std::env::var_os("OMARCHY_PATH").is_some()
        || std::env::home_dir().is_some_and(|home| home.join(".local/share/omarchy").is_dir());
    let (name, logo) = if omarchy {
        ("Omarchy", '\u{e900}')
    } else {
        ("Linux", '\u{f17c}')
    };
    let mut frame = Frame {
        name,
        logo,
        split: 0,
        ip: crate::network::lan_ip(),
        temps: Vec::new(),
        package_temp: temperature(),
        ram: fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| ram(&s)),
        ssd: volume(c"/", false),
        disk: volume(c"/tmp", true),
        uptime: uptime(),
        cpu: first.and_then(|start| load(start, finish()?, &mapping)),
    };
    if let Some(cpu) = &frame.cpu
        && cpu.cores.len() >= 12
        && cpu.cores.len().is_multiple_of(2)
    {
        frame.split = cpu.cores.len() / 2;
    }
    frame
}

#[test]
fn each_smt_sibling_has_equal_weight_even_with_different_tick_counts() {
    let before = ticks(
        "cpu 0 0 0 0 0 0 0 0\ncpu0 0 0 0 0 0 0 0 0\ncpu1 0 0 0 0 0 0 0 0",
        None,
    )
    .unwrap();
    let after = ticks(
        "cpu 5 0 4 4 4 0 0 0 5\ncpu0 5 0 4 0 0 0 0 0 5\ncpu1 0 0 0 4 4 0 0 0",
        None,
    )
    .unwrap();
    let cpu = load(before, after, &[0, 0]).unwrap();
    assert_eq!(cpu.cores, [Some(0.5)]);
    assert_eq!(cpu.busy, 9. / 17.);
}

#[test]
fn sub_tick_load_uses_host_runtime_unless_steal_time_changes() {
    let at = Instant::now();
    let sample = |idle: u64, steal, usec| {
        let mut s = ticks(
            &format!("cpu 0 0 0 {idle} 0 0 0 {steal}\ncpu0 0 0 0 {idle} 0 0 0 {steal}"),
            None,
        )
        .unwrap();
        s.runtime = Some((at + std::time::Duration::from_millis(idle * 10), usec));
        s
    };
    let busy = |steal| {
        load(sample(0, 0, 0), sample(8, steal, 800), &[0])
            .unwrap()
            .busy
    };
    assert_eq!(busy(0), 0.01);
    assert_eq!(busy(1), 1. / 9.);
}
