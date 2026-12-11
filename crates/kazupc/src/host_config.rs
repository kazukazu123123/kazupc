//! Host machine configuration in `kazupc-machine.toml` next to the
//! working directory. A small TOML subset: sections, `key = value`
//! with integer or quoted-string values, and `#` comments. Command
//! line options override file values. The file is created with
//! defaults on first run.

use std::path::Path;

pub const CONFIG_FILE: &str = "kazupc-machine.toml";

#[derive(Debug, Clone)]
pub struct HostConfig {
    pub cores: u32,
    /// Boot-core step limit per second; 0 is unlimited.
    pub speed: u64,
    pub ram_mb: u64,
    pub display_count: usize,
    pub display_width: u32,
    pub display_height: u32,
    pub refresh_rate: u32,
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
";

pub fn load() -> Result<HostConfig, String> {
    let path = Path::new(CONFIG_FILE);
    if !path.exists() {
        std::fs::write(path, DEFAULT_FILE).map_err(|e| format!("{CONFIG_FILE}: {e}"))?;
        return Ok(HostConfig::default());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{CONFIG_FILE}: {e}"))?;
    parse(&text)
}

fn parse(text: &str) -> Result<HostConfig, String> {
    let mut config = HostConfig::default();
    let mut section = String::new();
    for (number, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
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
            _ => return Err(err(&format!("unknown key {section}.{key}"))),
        }
    }
    Ok(config)
}
