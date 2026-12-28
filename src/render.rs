use crate::login::Login;
use crate::{Frame, Usage};

type Color = [u8; 3];
const FAINT: Color = [66, 68, 87];
const MUTED: Color = [148; 3];
const LABEL: Color = [167, 169, 187];
const GREEN: Color = [134, 228, 165];
const YELLOW: Color = [247, 215, 117];
const ORANGE: Color = [255, 172, 98];
const RED: Color = [255, 115, 127];
const COLUMNS: usize = 40;

fn width(text: &str) -> usize {
    text.split('\x1b')
        .map(|part| {
            part.split_once('m')
                .filter(|_| part.starts_with('['))
                .map_or(part, |(_, s)| s)
                .chars()
                .count()
        })
        .sum()
}

fn peak(f: &Frame) -> Option<f64> {
    f.temps
        .iter()
        .flatten()
        .copied()
        .chain(f.package_temp)
        .reduce(f32::max)
        .map(f64::from)
}

fn age(secs: u64, short: bool) -> String {
    let (n, unit) = match secs {
        0 => return "just now".into(),
        1..60 => (secs, "sec"),
        60..3600 => (secs / 60, "min"),
        3600..86400 => (secs / 3600, "hr"),
        86400..172800 => (1, "day"),
        _ => (secs / 86400, "days"),
    };
    if short {
        format!("{n}{} ago", &unit[..1])
    } else {
        format!("{n} {unit} ago")
    }
}

fn level(value: f64) -> Color {
    if value >= 90. {
        RED
    } else if value >= 80. {
        ORANGE
    } else if value >= 60. {
        YELLOW
    } else {
        GREEN
    }
}

fn tint(color: Color, brightness: f64) -> Color {
    std::array::from_fn(|i| {
        let base = f64::from(FAINT[i]);
        (base + (f64::from(color[i]) - base) * brightness).round() as u8
    })
}

fn temp_color(c: f64) -> Color {
    tint(level(c), (0.55 + (c - 28.).max(0.) / 35.).min(1.))
}

fn cpu_color(ratio: f64) -> Color {
    if ratio == 0. {
        return FAINT;
    }
    let pct = ratio * 100.;
    tint(level(pct), (0.18 + 0.74 * (pct / 54.).powf(0.62)).min(0.97))
}

fn up(secs: u64) -> String {
    if secs >= 86400 {
        format!("{}d {}h", secs / 86400, secs / 3600 % 24)
    } else if secs >= 3600 {
        format!("{}h {:02}m", secs / 3600, secs / 60 % 60)
    } else {
        format!("{}m", secs / 60)
    }
}

fn percent(pct: f64) -> String {
    if pct < 1. {
        format!("{pct:.1}%")
    } else {
        format!("{pct:.0}%")
    }
}

impl Usage {
    fn percent(self) -> f64 {
        100. * self.used as f64 / self.capacity as f64
    }
}

struct Panel {
    cells: usize,
    split: usize,
    w: usize,
    color: bool,
    out: String,
}

impl Panel {
    fn paint(&self, [r, g, b]: Color, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[38;2;{r};{g};{b}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    fn line(&mut self, left: &str, right: &str) {
        let pad = self.w.saturating_sub(width(left) + width(right));
        self.out.push(' ');
        self.out.push_str(left);
        if !right.is_empty() {
            self.out.push_str(&" ".repeat(pad));
            self.out.push_str(right);
        }
        self.out.push('\n');
    }

    fn bar(&self, percent: f64, color: Color) -> String {
        let cells = self.cells;
        let units = percent.clamp(0., 100.) * cells as f64 / 100.;
        if !self.color {
            let full = units.round() as usize;
            return "▪".repeat(full) + &"·".repeat(cells - full);
        }
        let full = units.floor() as usize;
        let mut bar = self.paint(color, &"▪".repeat(full));
        if full < cells {
            let partial = if units.fract() == 0. {
                FAINT
            } else {
                tint(color, 0.32 + 0.68 * units.fract())
            };
            bar += &self.paint(partial, "▪");
            bar += &self.paint(FAINT, &"▪".repeat(cells - full - 1));
        }
        bar
    }

    fn grid(&self, values: &[Option<f64>], temp: bool) -> String {
        let mut grid = String::new();
        for (i, v) in values.iter().enumerate() {
            if i == self.split {
                grid.push(' ');
            }
            match v {
                None => grid += &self.paint(FAINT, "·"),
                Some(x) if self.color => {
                    let tint = if temp { temp_color(*x) } else { cpu_color(*x) };
                    grid += &self.paint(tint, "▪");
                }
                Some(x) => {
                    let i = if temp { (*x - 20.) / 10. } else { x * 7. };
                    grid.push(
                        ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][i.round().clamp(0., 7.) as usize],
                    );
                }
            }
        }
        grid
    }

    fn login(&mut self, login: &Login) {
        let secs = login.at.elapsed().unwrap_or_default().as_secs();
        let label = "Last login ";
        let room = self.w - label.len();
        let mut time = age(secs, false);
        let mut source = login.source.as_str();
        let suffix;
        if time.len() + 2 + width(source) > room
            && let Ok(ip) = source.parse::<std::net::Ipv6Addr>()
        {
            let groups = ip.segments();
            suffix = format!("…:{:x}:{:x}", groups[6], groups[7]);
            source = &suffix;
        }
        if time.len() + 2 + width(source) > room {
            let compact = age(secs, true);
            if compact.len() + 2 + width(source) <= room {
                time = compact;
            } else {
                source = "";
            }
        }
        self.line(
            &self.paint(MUTED, &format!("{label}{time}")),
            &self.paint(MUTED, source),
        );
    }

    fn row(&mut self, label: &str, cells: &str, reading: &str) {
        let tag = self.paint(LABEL, &format!("{label:<4}"));
        let gap = self.w.saturating_sub(4 + self.cells + 5) / 2;
        if gap == 0 {
            self.line(&tag, reading);
            self.line(&format!("     {cells}"), "");
        } else {
            self.line(&format!("{tag}{}{cells}", " ".repeat(gap)), reading);
        }
    }

    fn processors(&mut self, f: &Frame) {
        if let Some(cpu) = &f.cpu {
            let pct = cpu.busy * 100.;
            let cells = if !cpu.cores.is_empty()
                && cpu.cores.len() + usize::from(self.split > 0) == self.cells
            {
                self.grid(&cpu.cores, false)
            } else {
                self.bar(pct, level(pct))
            };
            self.row("CPU", &cells, &self.paint(level(pct), &percent(pct)));
        } else {
            self.line(&self.paint(LABEL, "CPU "), "—");
        }
        if let Some(max) = peak(f) {
            let cells = if !f.temps.is_empty()
                && f.temps.len() + usize::from(self.split > 0) == self.cells
            {
                let temps: Vec<_> = f.temps.iter().map(|t| t.map(f64::from)).collect();
                self.grid(&temps, true)
            } else {
                self.bar(max, level(max))
            };
            self.row(
                "TEMP",
                &cells,
                &self.paint(level(max), &format!("{max:.0}°C")),
            );
        }
    }

    fn storage(&mut self, label: &str, u: Option<Usage>) {
        let Some(u) = u else { return };
        let pct = u.percent();
        let color = level(pct);
        self.row(
            label,
            &self.bar(pct, color),
            &self.paint(color, &percent(pct)),
        );
    }

    fn details(&mut self, f: &Frame) {
        let Some(cpu) = &f.cpu else { return };
        let digits = cpu.cores.len().to_string().len().max(2);
        let item_width = digits + if f.temps.is_empty() { 8 } else { 16 };
        let columns = ((self.w + 2) / (item_width + 2)).max(1);
        let gap = " ".repeat(self.w.saturating_sub(item_width * columns) / (columns - 1).max(1));
        for (row, chunk) in cpu.cores.chunks(columns).enumerate() {
            let mut line = String::new();
            for (col, value) in chunk.iter().enumerate() {
                let i = row * columns + col;
                if col > 0 {
                    line += &gap;
                }
                let busy = value
                    .map(|x| self.paint(level(x * 100.), &format!("{:5.1}%", 100. * x)))
                    .unwrap_or("     —".into());
                line += &self.paint(LABEL, &format!("C{:<digits$} ", i + 1));
                line += &busy;
                if let Some(temp) = f.temps.get(i) {
                    let value = temp
                        .map(|x| self.paint(level(x as f64), &format!("{x:5.1}°C")))
                        .unwrap_or("      —".into());
                    line += &format!(" {value}");
                }
            }
            self.line(&line, "");
        }
    }
}

fn status(f: &Frame, ip: &str, w: usize, show_logo: bool) -> String {
    let mut fields = vec![f.name.to_owned(), ip.to_owned()];
    if let Some(t) = peak(f) {
        fields.push(format!("{t:.0}°C"));
    }
    if let Some(cpu) = &f.cpu {
        fields.push(format!("CPU {}", percent(cpu.busy * 100.)));
    }
    while !fields.is_empty() {
        for gap in ["  ", " "] {
            let line = fields.join(gap);
            if show_logo && width(&line) + 2 <= w {
                return format!("{} {line}\n", f.logo);
            }
            if (!show_logo || gap == " ") && width(&line) <= w {
                return line + "\n";
            }
        }
        fields.pop();
    }
    "\n".into()
}

pub fn banner(f: &Frame, cols: usize, detail: bool, color: bool, login: Option<&Login>) -> String {
    let ip =
        f.ip.map(|a| a.to_string())
            .unwrap_or_else(|| "offline".into());
    let cols = if cols == 0 {
        COLUMNS
    } else {
        cols.min(COLUMNS)
    };
    if cols < 28 {
        return status(f, &ip, cols - 1, color);
    }
    let w = cols - 2;
    let n = f.cpu.as_ref().map_or(0, |cpu| cpu.cores.len());
    let size = n + usize::from(f.split > 0);
    let cells = if (4..=w - 5).contains(&size) {
        size
    } else {
        17
    };
    let mut p = Panel {
        cells,
        split: f.split,
        w,
        color,
        out: String::with_capacity(2304),
    };
    p.out.push('\n');
    let name = f.name;
    let mut title = if p.color {
        let logo = if name.len() + ip.len() + 4 <= w {
            format!("\x1b[38;5;255m{} ", f.logo)
        } else {
            String::new()
        };
        format!("{logo}\x1b[1;38;5;255m{name}\x1b[0m")
    } else {
        name.to_owned()
    };
    if let Some(t) = f.uptime {
        for sep in ["  ·  up ", " · up ", " up ", " · "] {
            let time = format!("{sep}{}", up(t));
            if width(&title) + width(&time) + width(&ip) + 2 <= w {
                title += &p.paint(MUTED, &time);
                break;
            }
        }
    }
    p.line(&title, &ip);
    if let Some(login) = login {
        p.login(login);
    }
    p.line(&p.paint([68; 3], &"─".repeat(w)), "");
    if detail && n > 0 {
        p.details(f);
    } else {
        p.processors(f);
        p.storage("RAM", f.ram);
        p.storage("SSD", f.ssd);
        p.storage("RDS", f.disk);
    }
    p.out
}

#[cfg(test)]
mod tests;
