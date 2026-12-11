//! Workspace task runner.
//!
//! `cargo xtask gen-hal [--check]` regenerates the Rust device
//! map and the C HAL header from `devices.toml` at the
//! repository root, the single source of truth for device
//! classes, BAR sizes, names, descriptions, UUIDs, register
//! offsets, command values and IRQ bits.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const GENERATED: &str = "Generated from devices.toml by cargo xtask gen-hal; do not edit.";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    U32,
    Addr,
}

enum Value {
    Int(u64),
    Str(String),
}

struct Table {
    name: String,
    entries: Vec<(String, Value)>,
}

impl Table {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            entries: Vec::new(),
        }
    }

    fn int(&self, key: &str) -> Result<u64, String> {
        match self.entries.iter().find(|(k, _)| k == key) {
            Some((_, Value::Int(value))) => Ok(*value),
            Some(_) => Err(format!("{}.{key} is not an integer", self.name)),
            None => Err(format!("missing {}.{key}", self.name)),
        }
    }

    fn opt_int(&self, key: &str) -> Option<u64> {
        self.entries.iter().find_map(|(k, v)| match v {
            Value::Int(value) if k == key => Some(*value),
            _ => None,
        })
    }

    fn string(&self, key: &str) -> Result<&str, String> {
        match self.entries.iter().find(|(k, _)| k == key) {
            Some((_, Value::Str(value))) => Ok(value),
            Some(_) => Err(format!("{}.{key} is not a string", self.name)),
            None => Err(format!("missing {}.{key}", self.name)),
        }
    }
}

struct Spec {
    bus: Table,
    devices: Vec<Table>,
    registers: Vec<Table>,
    values: Table,
    irq: Table,
}

/// Minimal TOML reader for devices.toml: sections, arrays of
/// tables, string and integer values, in file order. Keeping
/// this dependency-free is deliberate; the file format is ours.
fn parse_spec(text: &str) -> Result<Spec, String> {
    #[derive(Clone, Copy)]
    enum Current {
        Bus,
        Device(usize),
        Registers(usize),
        Values,
        Irq,
    }

    let mut spec = Spec {
        bus: Table::new("bus"),
        devices: Vec::new(),
        registers: Vec::new(),
        values: Table::new("values"),
        irq: Table::new("irq"),
    };
    let mut current: Option<Current> = None;
    for (index, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let at = |msg: &str| format!("devices.toml:{}: {msg}", index + 1);
        if let Some(name) = line
            .strip_prefix("[[")
            .and_then(|rest| rest.strip_suffix("]]"))
        {
            if name.trim() != "device" {
                return Err(at("only [[device]] arrays are supported"));
            }
            spec.devices.push(Table::new("device"));
            current = Some(Current::Device(spec.devices.len() - 1));
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            let name = name.trim();
            current = Some(match name {
                "bus" => Current::Bus,
                "values" => Current::Values,
                "irq" => Current::Irq,
                _ => match name.strip_prefix("registers.") {
                    Some(device) => {
                        spec.registers.push(Table::new(device.trim()));
                        Current::Registers(spec.registers.len() - 1)
                    }
                    None => return Err(at("unsupported section")),
                },
            });
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| at("expected key = value"))?;
        let value = parse_value(value.trim()).map_err(|msg| at(&msg))?;
        let table = match current.ok_or_else(|| at("value outside a section"))? {
            Current::Bus => &mut spec.bus,
            Current::Device(i) => &mut spec.devices[i],
            Current::Registers(i) => &mut spec.registers[i],
            Current::Values => &mut spec.values,
            Current::Irq => &mut spec.irq,
        };
        table.entries.push((key.trim().to_owned(), value));
    }
    Ok(spec)
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    for (index, ch) in line.char_indices() {
        match ch {
            '"' => in_string = !in_string,
            '#' if !in_string => return &line[..index],
            _ => {}
        }
    }
    line
}

fn parse_value(text: &str) -> Result<Value, String> {
    if let Some(string) = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return Ok(Value::Str(string.to_owned()));
    }
    let digits = text.replace('_', "");
    let parsed = match digits.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => digits.parse::<u64>(),
    };
    parsed
        .map(Value::Int)
        .map_err(|_| format!("unsupported value {text:?}"))
}

fn const_name(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| part.to_uppercase())
        .collect::<Vec<_>>()
        .join("_")
}

fn collect(spec: &Spec) -> Result<Vec<(String, u64, Kind)>, String> {
    let mut out = Vec::new();
    let bus = &spec.bus;
    out.push(("BUS_BASE".into(), bus.int("base")?, Kind::Addr));
    out.push(("BUS_SIZE".into(), bus.int("size")?, Kind::Addr));
    out.push((
        "MMIO_WINDOW_BASE".into(),
        bus.int("window_base")?,
        Kind::Addr,
    ));
    out.push((
        "MMIO_WINDOW_SIZE".into(),
        bus.int("window_size")?,
        Kind::Addr,
    ));
    out.push((
        "VRAM_WINDOW_BASE".into(),
        bus.int("vram_window_base")?,
        Kind::Addr,
    ));
    out.push((
        "VRAM_WINDOW_SIZE".into(),
        bus.int("vram_window_size")?,
        Kind::Addr,
    ));
    out.push(("BUS_MAGIC".into(), bus.int("magic")?, Kind::U32));
    out.push(("BUS_VERSION".into(), bus.int("version")?, Kind::U32));
    out.push(("BUS_RECORD_SIZE".into(), bus.int("record_size")?, Kind::U32));
    out.push(("BUS_HEADER_SIZE".into(), bus.int("header_size")?, Kind::U32));
    out.push(("BUS_MAX_DEVICES".into(), bus.int("max_devices")?, Kind::U32));
    out.push(("BUS_UUID_OFFSET".into(), bus.int("uuid_offset")?, Kind::U32));
    out.push(("BUS_NAME_OFFSET".into(), bus.int("name_offset")?, Kind::U32));
    out.push(("BUS_NAME_SIZE".into(), bus.int("name_size")?, Kind::U32));
    out.push((
        "BUS_DESCRIPTION_OFFSET".into(),
        bus.int("description_offset")?,
        Kind::U32,
    ));
    out.push((
        "BUS_DESCRIPTION_SIZE".into(),
        bus.int("description_size")?,
        Kind::U32,
    ));
    for dev in &spec.devices {
        let name = dev.string("id")?;
        out.push((const_name(&["class", name]), dev.int("class")?, Kind::U32));
        if dev.opt_int("base").is_some() {
            return Err(format!(
                "device {name} declares a fixed base; BARs are auto-assigned"
            ));
        }
        if let Some(size) = dev.opt_int("size") {
            out.push((const_name(&[name, "size"]), size, Kind::U32));
        }
    }
    for regs in &spec.registers {
        for (reg, value) in &regs.entries {
            if let Value::Int(offset) = value {
                out.push((const_name(&[&regs.name, reg]), *offset, Kind::U32));
            }
        }
    }
    for (name, value) in &spec.values.entries {
        if let Value::Int(value) = value {
            out.push((name.to_uppercase(), *value, Kind::U32));
        }
    }
    for (name, value) in &spec.irq.entries {
        if let Value::Int(bit) = value {
            out.push((const_name(&["irq", name]), *bit, Kind::U32));
        }
    }
    Ok(out)
}

struct DeviceMeta {
    id: String,
    name: String,
    description: String,
    uuid: [u8; 16],
}

fn parse_uuid(text: &str) -> Result<[u8; 16], String> {
    let groups: Vec<&str> = text.split('-').collect();
    if groups.iter().map(|g| g.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
        return Err(format!("invalid UUID {text:?}"));
    }
    let hex: String = groups.concat();
    let mut uuid = [0u8; 16];
    for (i, byte) in uuid.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| format!("invalid UUID {text:?}"))?;
    }
    if uuid == [0; 16] {
        return Err("UUID must not be all zero".into());
    }
    Ok(uuid)
}

fn device_meta(spec: &Spec) -> Result<Vec<DeviceMeta>, String> {
    let bus = &spec.bus;
    let (record, header, max, size) = (
        bus.int("record_size")?,
        bus.int("header_size")?,
        bus.int("max_devices")?,
        bus.int("size")?,
    );
    let (uuid_at, name_at, name_size, desc_at, desc_size) = (
        bus.int("uuid_offset")?,
        bus.int("name_offset")?,
        bus.int("name_size")?,
        bus.int("description_offset")?,
        bus.int("description_size")?,
    );
    if uuid_at != 32
        || name_at != uuid_at + 16
        || desc_at != name_at + name_size
        || record != desc_at + desc_size
        || header + max * record > size
    {
        return Err("bus record layout in devices.toml is inconsistent".into());
    }
    let mut out = Vec::new();
    for dev in &spec.devices {
        let meta = DeviceMeta {
            id: dev.string("id")?.to_owned(),
            name: dev.string("name")?.to_owned(),
            description: dev.string("description")?.to_owned(),
            uuid: parse_uuid(dev.string("uuid")?)?,
        };
        for (field, value, limit) in [
            ("name", &meta.name, name_size),
            ("description", &meta.description, desc_size),
        ] {
            if value.len() as u64 >= limit
                || !value
                    .bytes()
                    .all(|b| (0x20..0x7f).contains(&b) && b != b'"' && b != b'\\')
            {
                return Err(format!(
                    "device {} {field} must be printable ASCII under {limit} bytes",
                    meta.id
                ));
            }
        }
        if out.iter().any(|m: &DeviceMeta| m.uuid == meta.uuid) {
            return Err(format!("duplicate device UUID for {}", meta.id));
        }
        out.push(meta);
    }
    Ok(out)
}

fn gen_rust(spec: &Spec) -> Result<String, String> {
    let mut lines = vec![format!("// {GENERATED}"), String::new()];
    for (name, value, kind) in collect(spec)? {
        let ty = if kind == Kind::Addr { "usize" } else { "u32" };
        lines.push(format!("pub const {name}: {ty} = {value:#x};"));
        lines.push(String::new());
    }
    for meta in device_meta(spec)? {
        let prefix = meta.id.to_uppercase();
        let bytes: Vec<String> = meta.uuid.iter().map(|b| format!("{b:#04x}")).collect();
        lines.push(format!(
            "pub const {prefix}_UUID: [u8; 16] = [\n    {},\n];",
            bytes.join(", ")
        ));
        lines.push(String::new());
        lines.push(format!("pub const {prefix}_NAME: &str = {:?};", meta.name));
        lines.push(String::new());
        lines.push(format!(
            "pub const {prefix}_DESCRIPTION: &str = {:?};",
            meta.description
        ));
        lines.push(String::new());
    }
    Ok(lines.join("\n"))
}

const C_API: &str = r#"
#ifdef __cplusplus
extern "C" {
#endif

/* ---- Bus enumeration ---- */

typedef struct {
    uint32_t id;
    uint32_t class_;
    uint32_t irq;
    uint64_t base;
    uint64_t size;
    uint8_t uuid[16];
    char name[KAZUPC_BUS_NAME_SIZE];
    char description[KAZUPC_BUS_DESCRIPTION_SIZE];
} kazupc_device;

static inline uint32_t kazupc_read32(uint64_t addr) {
    return *(volatile uint32_t *)(uintptr_t)addr;
}

static inline void kazupc_write32(uint64_t addr, uint32_t value) {
    *(volatile uint32_t *)(uintptr_t)addr = value;
}

static inline uint64_t kazupc_read64(uint64_t addr) {
    return *(volatile uint64_t *)(uintptr_t)addr;
}

static inline void kazupc_write64(uint64_t addr, uint64_t value) {
    *(volatile uint64_t *)(uintptr_t)addr = value;
}

static inline uint32_t kazupc_device_count(void) {
    if (kazupc_read32(KAZUPC_BUS_BASE) != KAZUPC_BUS_MAGIC ||
        kazupc_read32(KAZUPC_BUS_BASE + 4) != KAZUPC_BUS_VERSION)
        return 0;
    uint32_t count = kazupc_read32(KAZUPC_BUS_BASE + 8);
    return count < KAZUPC_BUS_MAX_DEVICES ? count
                                           : KAZUPC_BUS_MAX_DEVICES;
}

static inline int kazupc_device_get(uint32_t index, kazupc_device *out) {
    if (index >= kazupc_device_count())
        return 0;
    uint64_t a = KAZUPC_BUS_BASE + KAZUPC_BUS_HEADER_SIZE +
                 (uint64_t)index * KAZUPC_BUS_RECORD_SIZE;
    out->id = kazupc_read32(a);
    out->class_ = kazupc_read32(a + 4);
    out->irq = kazupc_read32(a + 12);
    out->base = kazupc_read32(a + 16) |
                ((uint64_t)kazupc_read32(a + 20) << 32);
    out->size = kazupc_read32(a + 24) |
                ((uint64_t)kazupc_read32(a + 28) << 32);
    for (uint32_t i = 0; i < 16; i += 4) {
        uint32_t word = kazupc_read32(a + KAZUPC_BUS_UUID_OFFSET + i);
        for (uint32_t j = 0; j < 4; j++)
            out->uuid[i + j] = (uint8_t)(word >> (8 * j));
    }
    for (uint32_t i = 0; i < KAZUPC_BUS_NAME_SIZE; i += 4) {
        uint32_t word = kazupc_read32(a + KAZUPC_BUS_NAME_OFFSET + i);
        for (uint32_t j = 0; j < 4; j++)
            out->name[i + j] = (char)(word >> (8 * j));
    }
    out->name[KAZUPC_BUS_NAME_SIZE - 1] = '\0';
    for (uint32_t i = 0; i < KAZUPC_BUS_DESCRIPTION_SIZE; i += 4) {
        uint32_t word =
            kazupc_read32(a + KAZUPC_BUS_DESCRIPTION_OFFSET + i);
        for (uint32_t j = 0; j < 4; j++)
            out->description[i + j] = (char)(word >> (8 * j));
    }
    out->description[KAZUPC_BUS_DESCRIPTION_SIZE - 1] = '\0';
    return 1;
}

static inline const char *kazupc_device_name(
    const kazupc_device *dev) {
    return dev ? dev->name : "";
}

static inline const char *kazupc_device_description(
    const kazupc_device *dev) {
    return dev ? dev->description : "";
}

/* Enumerate every device with this UUID, in bus enumeration
 * order. A UUID identifies a device type across machines,
 * unlike the assigned BAR base or the enumeration ID, so
 * several instances (for example two units of the same model)
 * may share one UUID; that is not an error. Matching BAR
 * bases are stored into out_bases up to max entries (out_bases
 * may be NULL when max is 0, to just count). Returns the total
 * number of matches, which may exceed max. Pick an instance
 * by its index in this enumeration order. */
static inline uint32_t kazupc_find_uuid(const uint8_t uuid[16],
                                        uint64_t *out_bases,
                                        uint32_t max) {
    if (!uuid)
        return 0;
    uint32_t total = 0;
    uint32_t count = kazupc_device_count();
    for (uint32_t i = 0; i < count; i++) {
        kazupc_device dev;
        if (!kazupc_device_get(i, &dev))
            continue;
        int equal = 1;
        for (uint32_t j = 0; j < 16; j++)
            equal &= dev.uuid[j] == uuid[j];
        if (!equal)
            continue;
        if (out_bases && total < max)
            out_bases[total] = dev.base;
        total++;
    }
    return total;
}

/* Base address of the first device with this UUID in
 * enumeration order (instance 0 when duplicates exist), or 0
 * when absent. */
static inline uint64_t kazupc_find_uuid_first(
    const uint8_t uuid[16]) {
    uint64_t base = 0;
    return kazupc_find_uuid(uuid, &base, 1) ? base : 0;
}

/* Base address of the first device of a class, or 0. Results
 * are cached per class; the bus layout does not change at
 * runtime. The cache lives in BSS, which guest startup clears. */
static inline uint64_t kazupc_find(uint32_t class_) {
    static uint64_t cache[16];
    static uint32_t cached;
    if (class_ < 16 && (cached & (1u << class_)) != 0)
        return cache[class_];
    uint64_t base = 0;
    uint32_t count = kazupc_device_count();
    for (uint32_t i = 0; i < count; i++) {
        kazupc_device dev;
        if (kazupc_device_get(i, &dev) && dev.class_ == class_) {
            base = dev.base;
            break;
        }
    }
    if (class_ < 16) {
        cache[class_] = base;
        cached |= 1u << class_;
    }
    return base;
}

/* ---- Timer, interrupts, idle ---- */

static inline uint64_t kazupc_timer(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_TIMER);
    return base ? kazupc_read64(base + KAZUPC_TIMER_NOW) : 0;
}

/* Wall-clock Unix seconds from the RTC (UTC), 0 if absent.
 * Reading this latches the RTC snapshot the date registers
 * report, so read it before the broken-down fields. */
static inline uint64_t kazupc_rtc_unix(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_RTC);
    return base ? kazupc_read64(base + KAZUPC_RTC_UNIX_LO) : 0;
}

static inline void kazupc_deadline(uint64_t value) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_TIMER);
    if (base)
        kazupc_write64(base + KAZUPC_TIMER_COMPARE, value);
}

static inline uint32_t kazupc_pending(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_INTERRUPT);
    return base ? kazupc_read32(base + KAZUPC_INTERRUPT_PENDING) : 0;
}

static inline void kazupc_ack_mask(uint32_t mask) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_INTERRUPT);
    if (base)
        kazupc_write32(base + KAZUPC_INTERRUPT_ACK, mask);
}

static inline void kazupc_ack(void) {
    kazupc_ack_mask(kazupc_pending());
}

static inline void kazupc_idle(void) {
#if defined(__riscv)
    __asm__ volatile("wfi");
#endif
}

/* Enable or disable machine external + timer interrupts (mie). */
static inline void kazupc_interrupts(int on) {
#if defined(__riscv)
    if (on)
        __asm__ volatile("csrs mie, %0" ::"r"(2176ULL));
    else
        __asm__ volatile("csrc mie, %0" ::"r"(2176ULL));
#else
    (void)on;
#endif
}

/* ---- Mouse and keyboard ---- */

static inline uint32_t kazupc_mouse(uint32_t offset) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_MOUSE);
    return base ? kazupc_read32(base + offset) : 0;
}

static inline int32_t kazupc_mouse_x(void) {
    return (int32_t)kazupc_mouse(KAZUPC_MOUSE_X);
}

static inline int32_t kazupc_mouse_y(void) {
    return (int32_t)kazupc_mouse(KAZUPC_MOUSE_Y);
}

static inline uint32_t kazupc_mouse_buttons(void) {
    return kazupc_mouse(KAZUPC_MOUSE_BUTTONS);
}

static inline void kazupc_mouse_mode(int relative) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_MOUSE);
    if (base)
        kazupc_write32(base + KAZUPC_MOUSE_MODE,
                       relative ? KAZUPC_MOUSE_MODE_RELATIVE
                                : KAZUPC_MOUSE_MODE_ABSOLUTE);
}

static inline int kazupc_key(uint32_t hid_code) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_KEYBOARD);
    if (!base)
        return 0;
    return (kazupc_read32(base + 4 * (hid_code / 32)) >>
            (hid_code % 32)) &
           1;
}

/* ---- Display, GPU, present ---- */

typedef struct {
    int32_t width;
    int32_t height;
    uint32_t pitch; /* pixels per row */
    uint64_t base;  /* VRAM base address */
} kazupc_display;

static inline kazupc_display kazupc_display_get(void) {
    uint64_t gpu = kazupc_find(KAZUPC_CLASS_GPU);
    kazupc_display d = {0, 0, 0, 0};
    if (!gpu)
        return d;
    d.width = (int32_t)kazupc_read32(gpu + KAZUPC_GPU_WIDTH);
    d.height = (int32_t)kazupc_read32(gpu + KAZUPC_GPU_HEIGHT);
    d.pitch = kazupc_read32(gpu + KAZUPC_GPU_PITCH) / 4;
    d.base = kazupc_read32(gpu + KAZUPC_GPU_VRAM_LO) |
             ((uint64_t)kazupc_read32(gpu + KAZUPC_GPU_VRAM_HI) << 32);
    return d;
}

static inline void kazupc_pixel(const kazupc_display *d, int32_t x,
                                int32_t y, uint32_t color) {
    if (x >= 0 && y >= 0 && x < d->width && y < d->height)
        kazupc_write32(d->base + 4 * ((uint64_t)y * d->pitch + x),
                       color);
}

/* GPU rectangle fill (straight ARGB8888, alpha blended). */
static inline void kazupc_gpu_rect(int32_t x, int32_t y, int32_t w,
                                   int32_t h, uint32_t color) {
    uint64_t gpu = kazupc_find(KAZUPC_CLASS_GPU);
    if (!gpu || w <= 0 || h <= 0)
        return;
    kazupc_write32(gpu + KAZUPC_GPU_X, (uint32_t)x);
    kazupc_write32(gpu + KAZUPC_GPU_Y, (uint32_t)y);
    kazupc_write32(gpu + KAZUPC_GPU_W, (uint32_t)w);
    kazupc_write32(gpu + KAZUPC_GPU_H, (uint32_t)h);
    kazupc_write32(gpu + KAZUPC_GPU_COLOR, color);
    kazupc_write32(gpu + KAZUPC_GPU_COMMAND, KAZUPC_GPU_RECT);
}

static inline void kazupc_present(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_PRESENT);
    if (base)
        kazupc_write32(base + KAZUPC_PRESENT_COMMAND,
                       KAZUPC_PRESENT_FULL);
}

static inline void kazupc_present_rect(int32_t x, int32_t y, int32_t w,
                                       int32_t h) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_PRESENT);
    if (!base || w <= 0 || h <= 0)
        return;
    int32_t x0 = x < 0 ? 0 : x;
    int32_t y0 = y < 0 ? 0 : y;
    w = x + w - x0;
    h = y + h - y0;
    if (w <= 0 || h <= 0)
        return;
    kazupc_write32(base + KAZUPC_PRESENT_RECT_X, (uint32_t)x0);
    kazupc_write32(base + KAZUPC_PRESENT_RECT_Y, (uint32_t)y0);
    kazupc_write32(base + KAZUPC_PRESENT_RECT_W, (uint32_t)w);
    kazupc_write32(base + KAZUPC_PRESENT_RECT_H, (uint32_t)h);
    kazupc_write32(base + KAZUPC_PRESENT_COMMAND, KAZUPC_PRESENT_RECT);
}

/* ---- Metrics, NVRAM, system ---- */

static inline uint64_t kazupc_metric(uint32_t index) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_METRICS);
    return base ? kazupc_read64(base + 8 * index) : 0;
}

static inline uint64_t kazupc_ram_bytes(void) {
    return kazupc_metric(KAZUPC_METRICS_RAM_BYTES / 8);
}

static inline uint64_t kazupc_nvram(void) {
    return kazupc_find(KAZUPC_CLASS_NVRAM);
}

static inline void kazupc_reboot(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_SYSTEM);
    if (base)
        kazupc_write32(base, KAZUPC_SYSTEM_REBOOT);
    for (;;)
        kazupc_idle();
}

/* Mask keys/buttons held right now out of the guest-visible
   input state until each is physically released and pressed
   again. Firmware calls this at boot handoff so the Enter or
   click that selected the boot entry is not seen by the guest
   as a fresh press; boot does not wait for the release. */
static inline void kazupc_suppress_held_input(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_SYSTEM);
    if (base)
        kazupc_write32(base, KAZUPC_SYSTEM_SUPPRESS_HELD_INPUT);
}

static inline void kazupc_shutdown(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_SYSTEM);
    if (base)
        kazupc_write32(base, KAZUPC_SYSTEM_SHUTDOWN);
    for (;;)
        kazupc_idle();
}

/* ---- Storage (KPSC) ---- */

static inline uint32_t kazupc_storage_count(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_STORAGE);
    return base ? kazupc_read32(base + KAZUPC_STORAGE_DISK_COUNT) : 0;
}

static inline uint64_t kazupc_storage_capacity(uint32_t slot) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_STORAGE);
    if (!base || slot >= KAZUPC_STORAGE_MAX_DISKS)
        return 0;
    kazupc_write32(base + KAZUPC_STORAGE_DISK_SELECT, slot);
    return kazupc_read32(base + KAZUPC_STORAGE_CAPACITY_LO) |
           ((uint64_t)kazupc_read32(base + KAZUPC_STORAGE_CAPACITY_HI)
            << 32);
}

/* Issue one READ/WRITE/FLUSH and poll for completion (2 s). */
static inline int kazupc_storage_command(uint32_t slot, uint32_t command,
                                         uint64_t lba, uint32_t count,
                                         uint64_t dma) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_STORAGE);
    if (!base || slot >= KAZUPC_STORAGE_MAX_DISKS)
        return 0;
    if (command != KAZUPC_STORAGE_FLUSH &&
        (count == 0 || count > KAZUPC_STORAGE_MAX_SECTORS ||
         (dma & 3) != 0))
        return 0;
    kazupc_write32(base + KAZUPC_STORAGE_DISK_SELECT, slot);
    kazupc_write32(base + KAZUPC_STORAGE_LBA_LO, (uint32_t)lba);
    kazupc_write32(base + KAZUPC_STORAGE_LBA_HI, (uint32_t)(lba >> 32));
    kazupc_write32(base + KAZUPC_STORAGE_SECTOR_COUNT, count);
    kazupc_write32(base + KAZUPC_STORAGE_DMA_LO, (uint32_t)dma);
    kazupc_write32(base + KAZUPC_STORAGE_DMA_HI, (uint32_t)(dma >> 32));
    kazupc_write32(base + KAZUPC_STORAGE_COMMAND, command);
    uint64_t start = kazupc_timer();
    for (;;) {
        uint32_t status = kazupc_read32(base + KAZUPC_STORAGE_STATUS);
        if (status == KAZUPC_STORAGE_STATUS_COMPLETED)
            return 1;
        if (status == KAZUPC_STORAGE_STATUS_ERROR)
            return 0;
        if (kazupc_timer() - start > 2000000)
            return 0;
    }
}

static inline int kazupc_storage_read(uint32_t slot, uint64_t lba,
                                      uint32_t count, void *dma) {
    return kazupc_storage_command(slot, KAZUPC_STORAGE_READ, lba, count,
                                  (uint64_t)(uintptr_t)dma);
}

static inline int kazupc_storage_write(uint32_t slot, uint64_t lba,
                                       uint32_t count, const void *dma) {
    return kazupc_storage_command(slot, KAZUPC_STORAGE_WRITE, lba,
                                  count, (uint64_t)(uintptr_t)dma);
}

static inline int kazupc_storage_flush(uint32_t slot) {
    return kazupc_storage_command(slot, KAZUPC_STORAGE_FLUSH, 0, 0, 0);
}

/* ---- Audio (s16 stereo 48 kHz ring buffer in guest RAM) ---- */

/* Point the device at an 8192-frame ring buffer in guest RAM
 * (32768 bytes, 4-byte aligned) and start playback. Fill frames
 * ahead of kazupc_audio_write_pos(), then publish them with
 * kazupc_audio_set_write_pos(). One frame is always kept empty,
 * so at most 8191 frames (~171 ms) can be queued; read
 * buffer_frames/free_frames instead of assuming a size.
 * Returns 0 on success. */
static inline int kazupc_audio_start(uint64_t dma) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    if (!base)
        return -1;
    kazupc_write32(base + KAZUPC_AUDIO_CONTROL, 0);
    kazupc_write32(base + KAZUPC_AUDIO_DMA_LO, (uint32_t)dma);
    kazupc_write32(base + KAZUPC_AUDIO_DMA_HI, (uint32_t)(dma >> 32));
    kazupc_write32(base + KAZUPC_AUDIO_WRITE_POS, 0);
    kazupc_write32(base + KAZUPC_AUDIO_CONTROL,
                   KAZUPC_AUDIO_CONTROL_ENABLE);
    return (kazupc_read32(base + KAZUPC_AUDIO_STATUS) &
            KAZUPC_AUDIO_STATUS_RUNNING)
               ? 0
               : -1;
}

static inline void kazupc_audio_stop(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    if (base)
        kazupc_write32(base + KAZUPC_AUDIO_CONTROL, 0);
}

static inline uint32_t kazupc_audio_status(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    return base ? kazupc_read32(base + KAZUPC_AUDIO_STATUS) : 0;
}

static inline uint32_t kazupc_audio_write_pos(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    return base ? kazupc_read32(base + KAZUPC_AUDIO_WRITE_POS) : 0;
}

static inline void kazupc_audio_set_write_pos(uint32_t pos) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    if (base)
        kazupc_write32(base + KAZUPC_AUDIO_WRITE_POS,
                       pos % KAZUPC_AUDIO_FORMAT_BUFFER_FRAMES);
}

static inline uint32_t kazupc_audio_read_pos(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    return base ? kazupc_read32(base + KAZUPC_AUDIO_READ_POS) : 0;
}

/* Frames that can still be queued before the ring is full. */
static inline uint32_t kazupc_audio_free_frames(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    return base ? kazupc_read32(base + KAZUPC_AUDIO_FREE_FRAMES) : 0;
}

static inline uint32_t kazupc_audio_underruns(void) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_AUDIO);
    return base ? kazupc_read32(base + KAZUPC_AUDIO_UNDERRUN_COUNT)
                : 0;
}

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* KAZUPC_HAL_H */
"#;

fn gen_c(spec: &Spec) -> Result<String, String> {
    let mut lines = vec![
        format!("/* {GENERATED} */"),
        "/* KazuPC guest HAL for C (zig cc / clang, riscv64 freestanding).".into(),
        " * Device BARs are auto-assigned by the host; discover".into(),
        " * them by class or UUID through the KazuPC Bus. Only".into(),
        " * the bus configuration window (KAZUPC_BUS_BASE) is".into(),
        " * fixed. */".into(),
        "#ifndef KAZUPC_HAL_H".into(),
        "#define KAZUPC_HAL_H".into(),
        String::new(),
        "#include <stdint.h>".into(),
        String::new(),
    ];
    for (name, value, kind) in collect(spec)? {
        let suffix = if kind == Kind::Addr { "ULL" } else { "u" };
        lines.push(format!("#define KAZUPC_{name} {value:#x}{suffix}"));
    }
    lines.push(String::new());
    for meta in device_meta(spec)? {
        let prefix = meta.id.to_uppercase();
        let bytes: Vec<String> = meta.uuid.iter().map(|b| format!("{b:#04x}")).collect();
        lines.push(format!(
            "static const uint8_t KAZUPC_{prefix}_UUID[16] = {{{}}};",
            bytes.join(", ")
        ));
        lines.push(format!("#define KAZUPC_{prefix}_NAME {:?}", meta.name));
        lines.push(format!(
            "#define KAZUPC_{prefix}_DESCRIPTION {:?}",
            meta.description
        ));
    }
    lines.push(C_API.to_owned());
    Ok(lines.join("\n"))
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn gen_hal(check: bool) -> Result<(), String> {
    let root = root();
    let text = fs::read_to_string(root.join("devices.toml"))
        .map_err(|err| format!("read devices.toml: {err}"))?;
    let spec = parse_spec(&text)?;
    let outputs = [
        (
            root.join("crates/kazupc-hal/src/device_map.rs"),
            gen_rust(&spec)?,
        ),
        (root.join("include/kazupc_hal.h"), gen_c(&spec)?),
        (root.join("sdk/kazupc_hal.h"), gen_c(&spec)?),
    ];
    if check {
        let stale: Vec<String> = outputs
            .iter()
            .filter(|(path, text)| fs::read_to_string(path).ok().as_deref() != Some(text))
            .map(|(path, _)| {
                path.strip_prefix(&root)
                    .unwrap_or(path)
                    .display()
                    .to_string()
            })
            .collect();
        if !stale.is_empty() {
            println!("stale generated files: {}", stale.join(", "));
            println!("regenerate with: cargo xtask gen-hal");
            return Err("generated HAL files are stale".into());
        }
        println!("generated HAL files are up to date");
        return Ok(());
    }
    for (path, text) in &outputs {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        fs::write(path, text).map_err(|err| format!("write {}: {err}", path.display()))?;
        println!(
            "wrote {}",
            path.strip_prefix(&root).unwrap_or(path).display()
        );
    }
    Ok(())
}

const HELP: &str = "\
Usage: cargo xtask <task> [options]

Tasks:
  gen-hal [--check]  Regenerate the Rust device map and the C HAL
                     header from devices.toml. With --check, only
                     verify that the generated files are up to date.
  help               Show this help.

Options:
  -h, --help         Show this help.";

const GEN_HAL_HELP: &str = "\
Usage: cargo xtask gen-hal [--check]

Regenerate crates/kazupc-hal/src/device_map.rs,
include/kazupc_hal.h and sdk/kazupc_hal.h from devices.toml,
the single source of
truth for the device map.

Options:
      --check        Do not write files; fail if the generated
                     files differ from devices.toml.
  -h, --help         Show this help.";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let check = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["help"] | ["--help"] | ["-h"] => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        ["gen-hal", "--help"] | ["gen-hal", "-h"] | ["help", "gen-hal"] => {
            println!("{GEN_HAL_HELP}");
            return ExitCode::SUCCESS;
        }
        ["gen-hal"] => false,
        ["gen-hal", "--check"] => true,
        ["gen-hal", ..] => {
            eprintln!("xtask: unknown arguments: {}\n", args.join(" "));
            eprintln!("{GEN_HAL_HELP}");
            return ExitCode::from(2);
        }
        [task, ..] if !task.starts_with('-') => {
            eprintln!("xtask: unknown task {task:?}\n");
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
        _ => {
            eprintln!("xtask: unknown arguments: {}\n", args.join(" "));
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match gen_hal(check) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("xtask: {err}");
            ExitCode::FAILURE
        }
    }
}
