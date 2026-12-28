mod login;
mod network;
mod render;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(target_os = "macos")]
mod smc;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("Hostcard supports Linux and macOS.");

use std::io::{self, IsTerminal};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

struct Cpu {
    busy: f64,
    cores: Vec<Option<f64>>,
}

#[derive(Clone, Copy)]
struct Usage {
    used: u64,
    capacity: u64,
}

struct Frame {
    name: &'static str,
    logo: char,
    ip: Option<Ipv4Addr>,
    uptime: Option<u64>,
    split: usize,
    cpu: Option<Cpu>,
    temps: Vec<Option<f32>>,
    package_temp: Option<f32>,
    ram: Option<Usage>,
    ssd: Option<Usage>,
    disk: Option<Usage>,
}

// CPU counters are cumulative. Gather the rest of the frame between the two reads.
fn interval<T>(read: impl Fn() -> Option<T>) -> (Option<T>, impl FnOnce() -> Option<T>) {
    let first = read();
    let start = Instant::now();
    (first, move || {
        std::thread::sleep(Duration::from_millis(80).saturating_sub(start.elapsed()));
        read()
    })
}

fn main() -> std::process::ExitCode {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next();
    let cores = match (arg.as_ref().and_then(|s| s.to_str()), args.next()) {
        (None, None) if arg.is_none() => false,
        (Some("--cores"), None) => true,
        (Some("-h" | "--help"), None) => {
            println!(
                "Usage: hostcard [--cores]\n\nShow a compact system banner. Use --cores for individual CPU readings."
            );
            return std::process::ExitCode::SUCCESS;
        }
        (Some("-V" | "--version"), None) => {
            println!("hostcard {}", env!("CARGO_PKG_VERSION"));
            return std::process::ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("Usage: hostcard [--cores]");
            return std::process::ExitCode::from(2);
        }
    };
    let color = io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb");
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut size) };
    let history = login::lookup();
    let frame = platform::snapshot();
    let login = history.try_recv().ok();
    let output = render::banner(
        &frame,
        usize::from(size.ws_col),
        cores,
        color,
        login.as_ref(),
    );
    use std::io::Write;
    let _ = io::stdout().write_all(output.as_bytes());
    std::process::ExitCode::SUCCESS
}
