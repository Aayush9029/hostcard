use super::*;
use crate::Cpu;
use std::time::{Duration, SystemTime};

fn sample(n: usize) -> Frame {
    Frame {
        name: "Mac Mini",
        logo: '\u{f179}',
        ip: Some([198, 51, 100, 24].into()),
        uptime: Some(128 * 86400),
        split: if n == 18 { 6 } else { 0 },
        cpu: Some(Cpu {
            busy: 0.67,
            cores: vec![Some(0.5); n],
        }),
        temps: vec![Some(47.); n],
        package_temp: Some(92.),
        ram: Some(Usage {
            used: 84,
            capacity: 100,
        }),
        ssd: None,
        disk: Some(Usage {
            used: 4,
            capacity: 1000,
        }),
    }
}

#[test]
fn narrow_and_wide_terminals_fit_small_and_large_cpu_counts() {
    let login = Login {
        at: SystemTime::now() - Duration::from_secs(180 * 86400),
        source: "2001:db8:aaaa:bbbb:cccc:dddd:eeee:ffff".into(),
    };
    for n in [1, 8, 18, 24, 128] {
        let frame = sample(n);
        for cols in [16, 27, 28, 32, 40, 120] {
            for detail in [false, true] {
                let text = banner(&frame, cols, detail, true, Some(&login));
                assert!(
                    text.lines().all(|line| width(line) < cols.min(40)),
                    "{text}"
                );
                if cols >= 40 {
                    assert!(text.contains("180 days ago") && text.contains("…:eeee:ffff"));
                }
            }
        }
    }
}

#[test]
fn peak_temperature_missing_probes_and_percentages_keep_their_positions() {
    let mut frame = sample(18);
    frame.temps[2] = None;
    let text = banner(&frame, 40, false, true, None);
    assert!(text.contains("92°C") && text.contains("0.4%") && !text.contains("SSD"));
    assert!(text.contains("\x1b[38;2;255;115;127m92°C"));
    let plain = banner(&frame, 40, false, false, None);
    assert!(!plain.contains(['\x1b', frame.logo]));
    let temp = plain.lines().find(|s| s.contains("TEMP")).unwrap();
    assert!(temp.contains("▄▄·▄▄▄ ▄▄▄▄▄▄▄▄▄▄▄▄"));
}
