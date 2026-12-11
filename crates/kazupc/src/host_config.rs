//! Host machine configuration in `kazupc-machine.toml` next to the
//! working directory. A small TOML subset: sections, `key = value`
//! with integer or quoted-string values, and `#` comments. Command
//! line options override file values. The file is created with
//! defaults on first run.

use std::path::Path;

pub const CONFIG_FILE: &str = "kazupc-machine.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    pub cores: u32,
    /// Boot-core step limit per second; 0 is unlimited.
    pub speed: u64,
    pub ram_mb: u64,
    pub display_count: usize,
    pub display_width: u32,
    pub display_height: u32,
    pub refresh_rate: u32,
    /// Disk image paths for slots 0-7; empty means not attached.
    pub disks: [String; 8],
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            cores: 1,
            speed: 0,
            ram_mb: 128,
            display_count: 1,
            display_width: 640,
            display_height: 480,
            refresh_rate: 60,
            disks: [
                "disk0.kvd".into(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ],
        }
    }
}

const DEFAULT_FILE: &str = "\
# KazuPC machine configuration.
# Command line options override these values.

[machine]
cores = 1
# Boot-core step limit per second; 0 is unlimited
speed = 0
ram_mb = 128

[display]
# Number of displays (1-4), one window each
count = 1
# Initial resolution; the guest can change it at runtime through
# the present mode registers
width = 640
height = 480
# Refresh rate in Hz; also the vsync IRQ rate
refresh_rate = 60

[disks]
# Disk image paths for slots 0-7; empty means not attached.
# Relative paths are relative to the working directory. A
# configured path that does not exist leaves the slot empty
# with a warning; create images with the kvd create command.
disk0 = \"disk0.kvd\"
disk1 = \"\"
disk2 = \"\"
disk3 = \"\"
disk4 = \"\"
disk5 = \"\"
disk6 = \"\"
disk7 = \"\"
";

pub fn load() -> Result<HostConfig, String> {
    let path = Path::new(CONFIG_FILE);
    if !path.exists() {
        std::fs::write(path, DEFAULT_FILE).map_err(|e| format!("{CONFIG_FILE}: {e}"))?;
        return Ok(HostConfig::default());
    }
    reload()
}

/// Re-read the config file for a reset. Unlike [`load`], a missing
/// file is an error and nothing is created: the caller keeps the
/// running configuration instead of silently reverting to defaults.
pub fn reload() -> Result<HostConfig, String> {
    let text = std::fs::read_to_string(CONFIG_FILE).map_err(|e| format!("{CONFIG_FILE}: {e}"))?;
    parse(&text)
}

/// Write one `[disks]` slot path back to the config file, editing
/// only that line so other values and comments are preserved. A
/// missing `[disks]` section or `diskN` key is added. An empty path
/// ejects the slot. Used by the Disk menu so menu insert/eject and
/// the config file stay in sync; `--disk` images are never written.
pub fn write_disk(slot: usize, path: &str) -> Result<(), String> {
    if slot >= 8 {
        return Err(format!("disk slot must be 0..7, got {slot}"));
    }
    write_value(
        "disks",
        &format!("disk{slot}"),
        &format!("\"{}\"", escape_string(path)),
    )
}

/// Write the `[machine] speed` value back to the config file,
/// editing only that line so other values and comments are
/// preserved. Used by the CPU Speed menu so a menu change survives
/// the config reload on reset; a `--speed`/`--max` command line
/// override is never written.
pub fn write_speed(speed: u64) -> Result<(), String> {
    if speed > i64::MAX as u64 {
        return Err(format!("speed must be <= {}, got {speed}", i64::MAX));
    }
    write_value("machine", "speed", &speed.to_string())
}

fn write_value(section: &str, key: &str, value: &str) -> Result<(), String> {
    let text = match std::fs::read_to_string(CONFIG_FILE) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DEFAULT_FILE.to_string(),
        Err(e) => return Err(format!("{CONFIG_FILE}: {e}")),
    };
    let updated = set_value_line(&text, section, key, value);
    // Validate before writing so a hand-edited broken file is not
    // silently replaced; the edit itself must also round-trip.
    parse(&updated)?;
    std::fs::write(CONFIG_FILE, updated).map_err(|e| format!("{CONFIG_FILE}: {e}"))
}

fn escape_string(path: &str) -> String {
    path.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Targeted text edit of the `key` line inside `[section]`. When the
/// key appears more than once the last occurrence is edited, since
/// that is the one the parser honors.
fn set_value_line(text: &str, section_name: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut section = String::new();
    let mut header: Option<usize> = None;
    let mut section_end = lines.len();
    let mut target: Option<usize> = None;
    for (i, raw) in lines.iter().enumerate() {
        let line = strip_comment(raw).trim();
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if section == section_name && header.is_some() {
                section_end = i;
            }
            section = name.trim().to_string();
            if section == section_name {
                header = Some(i);
                section_end = lines.len();
            }
            continue;
        }
        if section == section_name {
            if let Some((k, _)) = line.split_once('=') {
                if k.trim() == key {
                    target = Some(i);
                }
            }
        }
    }
    if let Some(i) = target {
        // Replace only the value, keeping any trailing comment.
        let raw = &lines[i];
        let stripped = strip_comment(raw).len();
        let comment = if stripped < raw.len() {
            format!(" {}", raw[stripped..].trim())
        } else {
            String::new()
        };
        lines[i] = format!("{key} = {value}{comment}");
        return finish(lines);
    }
    match header {
        Some(_) => {
            lines.insert(section_end, format!("{key} = {value}"));
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{section_name}]"));
            lines.push(format!("{key} = {value}"));
        }
    }
    finish(lines)
}

fn finish(lines: Vec<String>) -> String {
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn parse(text: &str) -> Result<HostConfig, String> {
    let mut config = HostConfig::default();
    let mut section = String::new();
    for (number, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let err = |msg: &str| format!("{CONFIG_FILE}:{}: {msg}", number + 1);
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name.trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(err("expected key = value"));
        };
        let key = key.trim();
        let value = value.trim();
        let int = |config: &HostConfig| -> Result<i64, String> {
            let _ = config;
            value
                .replace('_', "")
                .parse::<i64>()
                .map_err(|_| err(&format!("invalid integer for {key}")))
        };
        let string = |config: &HostConfig| -> Result<String, String> {
            let _ = config;
            parse_string(value).ok_or_else(|| err(&format!("invalid string for {key}")))
        };
        match (section.as_str(), key) {
            ("machine", "cores") => {
                config.cores = u32::try_from(int(&config)?)
                    .ok()
                    .filter(|n| (1..=64).contains(n))
                    .ok_or_else(|| err("cores must be 1..=64"))?
            }
            ("machine", "speed") => {
                config.speed =
                    u64::try_from(int(&config)?).map_err(|_| err("speed must be >= 0"))?
            }
            ("machine", "ram_mb") => {
                config.ram_mb = u64::try_from(int(&config)?)
                    .ok()
                    .filter(|n| (1..=4096).contains(n))
                    .ok_or_else(|| err("ram_mb must be 1..=4096"))?
            }
            ("display", "count") => {
                config.display_count = usize::try_from(int(&config)?)
                    .ok()
                    .filter(|n| (1..=4).contains(n))
                    .ok_or_else(|| err("display count must be 1..=4"))?
            }
            ("display", "width") => {
                config.display_width = u32::try_from(int(&config)?)
                    .ok()
                    .filter(|n| (64..=3840).contains(n))
                    .ok_or_else(|| err("width must be 64..=3840"))?
            }
            ("display", "height") => {
                config.display_height = u32::try_from(int(&config)?)
                    .ok()
                    .filter(|n| (64..=2160).contains(n))
                    .ok_or_else(|| err("height must be 64..=2160"))?
            }
            ("display", "refresh_rate") => {
                config.refresh_rate = u32::try_from(int(&config)?)
                    .ok()
                    .filter(|n| (1..=1000).contains(n))
                    .ok_or_else(|| err("refresh_rate must be 1..=1000"))?
            }
            ("disks", key) if disk_slot(key).is_some() => {
                config.disks[disk_slot(key).unwrap()] = string(&config)?;
            }
            _ => return Err(err(&format!("unknown key {section}.{key}"))),
        }
    }
    Ok(config)
}

fn disk_slot(key: &str) -> Option<usize> {
    let slot = key.strip_prefix("disk")?.parse::<usize>().ok()?;
    (slot < 8 && key.len() == 5).then_some(slot)
}

/// Remove a `#` comment, ignoring `#` inside quoted strings.
fn strip_comment(raw: &str) -> &str {
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in raw.char_indices() {
        match c {
            '\\' if quoted => escaped = !escaped,
            '"' if !escaped => quoted = !quoted,
            '#' if !quoted => return &raw[..i],
            _ => escaped = false,
        }
    }
    raw
}

/// Parse a quoted string. `\\"` and `\\\\` are unescaped; other
/// backslashes are kept as-is so Windows paths can be written raw.
fn parse_string(value: &str) -> Option<String> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(next @ ('"' | '\\')) => out.push(next),
                Some(next) => {
                    out.push('\\');
                    out.push(next);
                }
                None => return None,
            }
        } else if c == '"' {
            return None;
        } else {
            out.push(c);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disks_default_and_parse() {
        let config = parse("[machine]\nram_mb = 1\n").unwrap();
        assert_eq!(config.disks[0], "disk0.kvd");
        assert!(config.disks[1..].iter().all(String::is_empty));

        let config = parse(
            "[disks]\ndisk0 = \"\"\ndisk2 = \"data#x.kvd\" # comment\ndisk7 = \"C:\\disks\\last.kvd\"\n",
        )
        .unwrap();
        assert_eq!(config.disks[0], "");
        assert_eq!(config.disks[2], "data#x.kvd");
        assert_eq!(config.disks[7], "C:\\disks\\last.kvd");

        assert!(parse("[disks]\ndisk8 = \"x.kvd\"\n").is_err());
        assert!(parse("[disks]\ndisk0 = 3\n").is_err());
    }

    #[test]
    fn write_disk_edits_only_the_target_line() {
        let text = "# keep me\n[machine]\ncores = 2 # two\n\n[disks]\ndisk0 = \"old.kvd\" # boot\ndisk1 = \"\"\n";
        let out = set_value_line(text, "disks", "disk0", "\"C:\\\\disks\\\\new.kvd\"");
        assert!(out.contains("# keep me"));
        assert!(out.contains("cores = 2 # two"));
        assert!(out.contains("disk0 = \"C:\\\\disks\\\\new.kvd\" # boot"));
        assert_eq!(parse(&out).unwrap().disks[0], "C:\\disks\\new.kvd");

        // Eject writes an empty string.
        let out = set_value_line(&out, "disks", "disk0", "\"\"");
        assert_eq!(parse(&out).unwrap().disks[0], "");

        // Missing key is added inside the existing section.
        let out = set_value_line(text, "disks", "disk5", "\"data.kvd\"");
        assert_eq!(parse(&out).unwrap().disks[5], "data.kvd");
        assert!(out.contains("disk1 = \"\""));

        // Missing section is appended.
        let out = set_value_line("[machine]\ncores = 2\n", "disks", "disk3", "\"x.kvd\"");
        assert_eq!(parse(&out).unwrap().disks[3], "x.kvd");
        assert_eq!(parse(&out).unwrap().cores, 2);
    }

    #[test]
    fn write_speed_edits_only_the_target_line() {
        let text = "# keep me\n[machine]\ncores = 2 # two\nspeed = 0 # unlimited\n\n[disks]\ndisk0 = \"old.kvd\"\n";
        let out = set_value_line(text, "machine", "speed", "10000000");
        assert!(out.contains("# keep me"));
        assert!(out.contains("cores = 2 # two"));
        assert!(out.contains("speed = 10000000 # unlimited"));
        assert!(out.contains("disk0 = \"old.kvd\""));
        assert_eq!(parse(&out).unwrap().speed, 10_000_000);

        // Missing key is added inside the existing section.
        let out = set_value_line(
            "[machine]\ncores = 2\n\n[display]\ncount = 1\n",
            "machine",
            "speed",
            "5000000",
        );
        assert_eq!(parse(&out).unwrap().speed, 5_000_000);
        assert_eq!(parse(&out).unwrap().display_count, 1);

        // Missing section is appended.
        let out = set_value_line("[display]\ncount = 1\n", "machine", "speed", "0");
        assert_eq!(parse(&out).unwrap().speed, 0);

        // A duplicated key edits the last occurrence, the one the
        // parser honors.
        let out = set_value_line("[machine]\nspeed = 1\nspeed = 2\n", "machine", "speed", "3");
        assert_eq!(parse(&out).unwrap().speed, 3);
    }
}
