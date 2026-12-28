use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(target_os = "macos")]
mod apple;

pub struct Login {
    pub at: SystemTime,
    pub source: String,
}

pub fn lookup() -> mpsc::Receiver<Login> {
    let (tx, rx) = mpsc::channel();
    // Slow or unavailable system logs must never hold up an interactive prompt.
    let _ = std::thread::Builder::new().spawn(move || {
        let Ok(user) = std::env::var("USER") else {
            return;
        };
        let tty = std::env::var("SSH_TTY").unwrap_or_default();
        if let Some(login) = previous(&user, tty.trim_start_matches("/dev/")) {
            let _ = tx.send(login);
        }
    });
    rx
}

fn entry(secs: u64, source: &str) -> Option<Login> {
    let source: String = source
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || ".:-_".contains(*c))
        .collect();
    if source.is_empty() {
        return None;
    }
    Some(Login {
        at: UNIX_EPOCH.checked_add(Duration::from_secs(secs))?,
        source,
    })
}

#[cfg(target_os = "macos")]
use apple::previous;

#[cfg(all(target_os = "linux", not(target_env = "gnu")))]
fn previous(_: &str, _: &str) -> Option<Login> {
    None
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn previous(user: &str, tty: &str) -> Option<Login> {
    use std::os::unix::fs::FileExt;
    const SIZE: usize = size_of::<libc::utmpx>();
    let file = std::fs::File::open("/var/log/wtmp").ok()?;
    let len = file.metadata().ok()?.len() as usize;
    let mut end = len / SIZE * SIZE;
    let mut block = [0u8; SIZE * 64];
    let mut skip = !tty.is_empty();
    for _ in 0..16 {
        if end == 0 {
            break;
        }
        let len = end.min(block.len());
        end -= len;
        file.read_exact_at(&mut block[..len], end as u64).ok()?;
        for bytes in block[..len].rchunks_exact(SIZE) {
            // glibc wtmp is an array of native utmpx records with fixed-width byte fields.
            let row = unsafe { bytes.as_ptr().cast::<libc::utmpx>().read_unaligned() };
            if row.ut_type != libc::USER_PROCESS || row.ut_addr_v6 == [0; 4] {
                continue;
            }
            let text = |v: &[libc::c_char]| {
                v.iter()
                    .take_while(|&&c| c != 0)
                    .map(|&c| c as u8 as char)
                    .collect::<String>()
            };
            if text(&row.ut_user) != user {
                continue;
            }
            if skip && text(&row.ut_line) == tty {
                skip = false;
                continue;
            }
            if let Some(login) = entry(row.ut_tv.tv_sec.try_into().ok()?, &text(&row.ut_host)) {
                return Some(login);
            }
        }
    }
    None
}
