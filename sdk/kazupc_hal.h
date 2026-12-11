/* Generated from devices.toml by cargo xtask gen-hal; do not edit. */
/* KazuPC guest HAL for C (zig cc / clang, riscv64 freestanding).
 * Device BARs are auto-assigned by the host; discover
 * them by class or UUID through the KazuPC Bus. Only
 * the bus configuration window (KAZUPC_BUS_BASE) is
 * fixed. */
#ifndef KAZUPC_HAL_H
#define KAZUPC_HAL_H

#include <stdint.h>

#define KAZUPC_BUS_BASE 0x300009000ULL
#define KAZUPC_BUS_SIZE 0x20000ULL
#define KAZUPC_MMIO_WINDOW_BASE 0x300000000ULL
#define KAZUPC_MMIO_WINDOW_SIZE 0x20000000ULL
#define KAZUPC_VRAM_WINDOW_BASE 0x200000000ULL
#define KAZUPC_VRAM_WINDOW_SIZE 0x40000000ULL
#define KAZUPC_BUS_MAGIC 0x4b425553u
#define KAZUPC_BUS_VERSION 0x2u
#define KAZUPC_BUS_RECORD_SIZE 0x90u
#define KAZUPC_BUS_HEADER_SIZE 0x20u
#define KAZUPC_BUS_MAX_DEVICES 0x38eu
#define KAZUPC_BUS_UUID_OFFSET 0x20u
#define KAZUPC_BUS_NAME_OFFSET 0x30u
#define KAZUPC_BUS_NAME_SIZE 0x20u
#define KAZUPC_BUS_DESCRIPTION_OFFSET 0x50u
#define KAZUPC_BUS_DESCRIPTION_SIZE 0x40u
#define KAZUPC_CLASS_OTHER 0x0u
#define KAZUPC_CLASS_MOUSE 0x1u
#define KAZUPC_MOUSE_SIZE 0x24u
#define KAZUPC_CLASS_KEYBOARD 0x2u
#define KAZUPC_KEYBOARD_SIZE 0x20u
#define KAZUPC_CLASS_TIMER 0x3u
#define KAZUPC_TIMER_SIZE 0x10u
#define KAZUPC_CLASS_INTERRUPT 0x4u
#define KAZUPC_INTERRUPT_SIZE 0x8u
#define KAZUPC_CLASS_PRESENT 0x5u
#define KAZUPC_PRESENT_SIZE 0x62cu
#define KAZUPC_CLASS_GPU 0x6u
#define KAZUPC_GPU_SIZE 0x3cu
#define KAZUPC_CLASS_METRICS 0x7u
#define KAZUPC_METRICS_SIZE 0x10u
#define KAZUPC_CLASS_NVRAM 0x8u
#define KAZUPC_NVRAM_SIZE 0x1000u
#define KAZUPC_CLASS_SYSTEM 0x9u
#define KAZUPC_SYSTEM_SIZE 0x4u
#define KAZUPC_CLASS_SMP 0xau
#define KAZUPC_SMP_SIZE 0x1000u
#define KAZUPC_CLASS_STORAGE 0xbu
#define KAZUPC_STORAGE_SIZE 0x1000u
#define KAZUPC_CLASS_RTC 0xcu
#define KAZUPC_RTC_SIZE 0x30u
#define KAZUPC_CLASS_AUDIO 0xeu
#define KAZUPC_AUDIO_SIZE 0x40u
#define KAZUPC_CLASS_CUSTOM 0xdu
#define KAZUPC_MOUSE_X 0x0u
#define KAZUPC_MOUSE_Y 0x4u
#define KAZUPC_MOUSE_BUTTONS 0x8u
#define KAZUPC_MOUSE_WHEEL 0xcu
#define KAZUPC_MOUSE_DISPLAY 0x10u
#define KAZUPC_MOUSE_MODE 0x14u
#define KAZUPC_MOUSE_DELTA_X 0x18u
#define KAZUPC_MOUSE_DELTA_Y 0x1cu
#define KAZUPC_MOUSE_CAPTURED 0x20u
#define KAZUPC_TIMER_NOW 0x0u
#define KAZUPC_TIMER_COMPARE 0x8u
#define KAZUPC_INTERRUPT_PENDING 0x0u
#define KAZUPC_INTERRUPT_ACK 0x4u
#define KAZUPC_PRESENT_COMMAND 0x0u
#define KAZUPC_PRESENT_RECT_X 0x4u
#define KAZUPC_PRESENT_RECT_Y 0x8u
#define KAZUPC_PRESENT_RECT_W 0xcu
#define KAZUPC_PRESENT_RECT_H 0x10u
#define KAZUPC_PRESENT_CURSOR_X 0x14u
#define KAZUPC_PRESENT_CURSOR_Y 0x18u
#define KAZUPC_PRESENT_CURSOR_VISIBLE 0x1cu
#define KAZUPC_PRESENT_CURSOR_PIXELS 0x20u
#define KAZUPC_PRESENT_MODE_WIDTH 0x620u
#define KAZUPC_PRESENT_MODE_HEIGHT 0x624u
#define KAZUPC_PRESENT_MODE_APPLY 0x628u
#define KAZUPC_GPU_X 0x0u
#define KAZUPC_GPU_Y 0x4u
#define KAZUPC_GPU_W 0x8u
#define KAZUPC_GPU_H 0xcu
#define KAZUPC_GPU_COLOR 0x10u
#define KAZUPC_GPU_COMMAND 0x14u
#define KAZUPC_GPU_STATE 0x18u
#define KAZUPC_GPU_WIDTH 0x1cu
#define KAZUPC_GPU_HEIGHT 0x20u
#define KAZUPC_GPU_PITCH 0x24u
#define KAZUPC_GPU_FORMAT 0x28u
#define KAZUPC_GPU_VRAM_LO 0x2cu
#define KAZUPC_GPU_VRAM_HI 0x30u
#define KAZUPC_GPU_SOURCE_LO 0x34u
#define KAZUPC_GPU_SOURCE_HI 0x38u
#define KAZUPC_METRICS_BUSY 0x0u
#define KAZUPC_METRICS_RAM_BYTES 0x8u
#define KAZUPC_RTC_UNIX_LO 0x0u
#define KAZUPC_RTC_UNIX_HI 0x4u
#define KAZUPC_RTC_NANOS 0x8u
#define KAZUPC_RTC_UTC_OFFSET_MINUTES 0xcu
#define KAZUPC_RTC_YEAR 0x10u
#define KAZUPC_RTC_MONTH 0x14u
#define KAZUPC_RTC_DAY 0x18u
#define KAZUPC_RTC_HOUR 0x1cu
#define KAZUPC_RTC_MINUTE 0x20u
#define KAZUPC_RTC_SECOND 0x24u
#define KAZUPC_RTC_WEEKDAY 0x28u
#define KAZUPC_RTC_DAY_OF_YEAR 0x2cu
#define KAZUPC_AUDIO_STATUS 0x0u
#define KAZUPC_AUDIO_CONTROL 0x4u
#define KAZUPC_AUDIO_DMA_LO 0x8u
#define KAZUPC_AUDIO_DMA_HI 0xcu
#define KAZUPC_AUDIO_WRITE_POS 0x10u
#define KAZUPC_AUDIO_READ_POS 0x14u
#define KAZUPC_AUDIO_FREE_FRAMES 0x18u
#define KAZUPC_AUDIO_UNDERRUN_COUNT 0x1cu
#define KAZUPC_AUDIO_SAMPLE_RATE 0x20u
#define KAZUPC_AUDIO_CHANNELS 0x24u
#define KAZUPC_AUDIO_BITS_PER_SAMPLE 0x28u
#define KAZUPC_AUDIO_BUFFER_FRAMES 0x2cu
#define KAZUPC_AUDIO_IRQ_ENABLE 0x30u
#define KAZUPC_AUDIO_IRQ_STATUS 0x34u
#define KAZUPC_AUDIO_FRAMES_PLAYED_LO 0x38u
#define KAZUPC_AUDIO_FRAMES_PLAYED_HI 0x3cu
#define KAZUPC_STORAGE_VERSION 0x0u
#define KAZUPC_STORAGE_FEATURES 0x4u
#define KAZUPC_STORAGE_STATUS 0x8u
#define KAZUPC_STORAGE_DISK_COUNT 0xcu
#define KAZUPC_STORAGE_DISK_SELECT 0x10u
#define KAZUPC_STORAGE_COMMAND 0x14u
#define KAZUPC_STORAGE_LBA_LO 0x18u
#define KAZUPC_STORAGE_LBA_HI 0x1cu
#define KAZUPC_STORAGE_SECTOR_COUNT 0x20u
#define KAZUPC_STORAGE_ERROR 0x24u
#define KAZUPC_STORAGE_DMA_LO 0x28u
#define KAZUPC_STORAGE_DMA_HI 0x2cu
#define KAZUPC_STORAGE_CAPACITY_LO 0x30u
#define KAZUPC_STORAGE_CAPACITY_HI 0x34u
#define KAZUPC_STORAGE_SECTOR_SIZE 0x38u
#define KAZUPC_STORAGE_DISK_FLAGS 0x3cu
#define KAZUPC_STORAGE_IRQ_STATUS 0x40u
#define KAZUPC_STORAGE_IRQ_ENABLE 0x44u
#define KAZUPC_STORAGE_IRQ_ACK 0x48u
#define KAZUPC_STORAGE_RAM_BYTES_LO 0x50u
#define KAZUPC_STORAGE_RAM_BYTES_HI 0x54u
#define KAZUPC_PRESENT_FULL 0x1u
#define KAZUPC_PRESENT_RECT 0x2u
#define KAZUPC_GPU_RECT 0x1u
#define KAZUPC_GPU_GLYPH 0x2u
#define KAZUPC_GPU_ALPHA_BLIT 0x3u
#define KAZUPC_GPU_BITBLT 0x4u
#define KAZUPC_SYSTEM_REBOOT 0x1u
#define KAZUPC_SYSTEM_SHUTDOWN 0x2u
#define KAZUPC_SYSTEM_SUPPRESS_HELD_INPUT 0x3u
#define KAZUPC_STORAGE_READ 0x1u
#define KAZUPC_STORAGE_WRITE 0x2u
#define KAZUPC_STORAGE_FLUSH 0x3u
#define KAZUPC_STORAGE_IDENTIFY 0x4u
#define KAZUPC_STORAGE_STATUS_IDLE 0x0u
#define KAZUPC_STORAGE_STATUS_QUEUED 0x1u
#define KAZUPC_STORAGE_STATUS_COMPLETED 0x2u
#define KAZUPC_STORAGE_STATUS_ERROR 0x3u
#define KAZUPC_STORAGE_MAX_DISKS 0x8u
#define KAZUPC_STORAGE_MAX_SECTORS 0x80u
#define KAZUPC_MOUSE_MODE_ABSOLUTE 0x0u
#define KAZUPC_MOUSE_MODE_RELATIVE 0x1u
#define KAZUPC_AUDIO_FORMAT_SAMPLE_RATE 0xbb80u
#define KAZUPC_AUDIO_FORMAT_CHANNELS 0x2u
#define KAZUPC_AUDIO_FORMAT_BITS_PER_SAMPLE 0x10u
#define KAZUPC_AUDIO_FORMAT_BUFFER_FRAMES 0x2000u
#define KAZUPC_AUDIO_STATUS_RUNNING 0x1u
#define KAZUPC_AUDIO_STATUS_HALF_EMPTY 0x2u
#define KAZUPC_AUDIO_STATUS_HOST_OUTPUT 0x4u
#define KAZUPC_AUDIO_CONTROL_ENABLE 0x1u
#define KAZUPC_AUDIO_IRQ_HALF_EMPTY 0x1u
#define KAZUPC_IRQ_MOUSE 0x0u
#define KAZUPC_IRQ_KEYBOARD 0x1u
#define KAZUPC_IRQ_STORAGE 0x2u
#define KAZUPC_IRQ_VSYNC_BASE 0x3u
#define KAZUPC_IRQ_AUDIO 0x7u

static const uint8_t KAZUPC_OTHER_UUID[16] = {0x9f, 0xfe, 0x68, 0xd2, 0x04, 0x52, 0x57, 0x38, 0xa6, 0xe6, 0x28, 0xba, 0xd4, 0xee, 0x46, 0xab};
#define KAZUPC_OTHER_NAME "KazuPC Other Device"
#define KAZUPC_OTHER_DESCRIPTION "Unclassified KazuPC device"
static const uint8_t KAZUPC_MOUSE_UUID[16] = {0x89, 0x0b, 0xd9, 0x2d, 0xbf, 0xd6, 0x5d, 0x7d, 0xb5, 0x08, 0x3e, 0x68, 0xee, 0x06, 0x6e, 0x6b};
#define KAZUPC_MOUSE_NAME "KazuPC Mouse"
#define KAZUPC_MOUSE_DESCRIPTION "Absolute and relative pointer input"
static const uint8_t KAZUPC_KEYBOARD_UUID[16] = {0xd0, 0x44, 0x95, 0xd3, 0xdc, 0xc3, 0x56, 0xf1, 0xb7, 0x11, 0xe0, 0x83, 0xab, 0x55, 0x4d, 0x75};
#define KAZUPC_KEYBOARD_NAME "KazuPC Keyboard"
#define KAZUPC_KEYBOARD_DESCRIPTION "USB HID keyboard state"
static const uint8_t KAZUPC_TIMER_UUID[16] = {0x9d, 0xdf, 0x95, 0x9a, 0xe5, 0x11, 0x5b, 0xfc, 0xa9, 0x80, 0xe4, 0xa1, 0x7e, 0xc9, 0xbd, 0x9b};
#define KAZUPC_TIMER_NAME "KazuPC Timer"
#define KAZUPC_TIMER_DESCRIPTION "Microsecond timer and deadline compare"
static const uint8_t KAZUPC_INTERRUPT_UUID[16] = {0x79, 0x8f, 0xa0, 0x8f, 0x09, 0x46, 0x54, 0x35, 0x87, 0x55, 0xc0, 0x50, 0xbd, 0x14, 0xe5, 0xc5};
#define KAZUPC_INTERRUPT_NAME "KazuPC Interrupt Controller"
#define KAZUPC_INTERRUPT_DESCRIPTION "Pending interrupt bits and acknowledgement"
static const uint8_t KAZUPC_PRESENT_UUID[16] = {0xeb, 0x09, 0x65, 0x21, 0x90, 0x20, 0x51, 0x63, 0x9f, 0x67, 0xec, 0xa3, 0x88, 0x11, 0x34, 0x8d};
#define KAZUPC_PRESENT_NAME "KazuPC Present"
#define KAZUPC_PRESENT_DESCRIPTION "Display scanout, cursor and mode control"
static const uint8_t KAZUPC_GPU_UUID[16] = {0x88, 0xe6, 0xcf, 0x3b, 0xd8, 0x7b, 0x51, 0xb1, 0x99, 0xb5, 0x8d, 0x37, 0xba, 0x74, 0x15, 0xf3};
#define KAZUPC_GPU_NAME "KazuPC GPU"
#define KAZUPC_GPU_DESCRIPTION "2D drawing commands and display information"
static const uint8_t KAZUPC_METRICS_UUID[16] = {0x42, 0xf2, 0x8e, 0xc9, 0x6b, 0x15, 0x52, 0xb9, 0xba, 0xab, 0x9f, 0x02, 0x48, 0xad, 0xd3, 0xd8};
#define KAZUPC_METRICS_NAME "KazuPC Metrics"
#define KAZUPC_METRICS_DESCRIPTION "Host CPU load and installed RAM size"
static const uint8_t KAZUPC_NVRAM_UUID[16] = {0x7d, 0x0a, 0xe8, 0x25, 0xd8, 0x48, 0x50, 0x4e, 0x8c, 0xa7, 0x9e, 0x90, 0x97, 0x6e, 0x34, 0x0a};
#define KAZUPC_NVRAM_NAME "KazuPC NVRAM"
#define KAZUPC_NVRAM_DESCRIPTION "Persistent firmware settings storage"
static const uint8_t KAZUPC_SYSTEM_UUID[16] = {0x46, 0xfa, 0xe3, 0xbe, 0x67, 0xf5, 0x57, 0xb6, 0xa5, 0x89, 0xab, 0x7c, 0xe4, 0x3b, 0x3e, 0x5e};
#define KAZUPC_SYSTEM_NAME "KazuPC System Controller"
#define KAZUPC_SYSTEM_DESCRIPTION "Machine reset and shutdown control"
static const uint8_t KAZUPC_SMP_UUID[16] = {0x58, 0x83, 0x4c, 0x2d, 0x0d, 0x52, 0x59, 0x9d, 0xad, 0xde, 0x7f, 0xe2, 0x05, 0x2f, 0x0d, 0xf2};
#define KAZUPC_SMP_NAME "KazuPC SMP Controller"
#define KAZUPC_SMP_DESCRIPTION "Secondary hart start and park control"
static const uint8_t KAZUPC_STORAGE_UUID[16] = {0x08, 0x70, 0x1d, 0xe4, 0x2c, 0xfd, 0x57, 0x75, 0xa2, 0x18, 0x69, 0xd4, 0x1e, 0xa5, 0xf5, 0x23};
#define KAZUPC_STORAGE_NAME "KazuPC Storage Controller"
#define KAZUPC_STORAGE_DESCRIPTION "Block storage controller (KPSC)"
static const uint8_t KAZUPC_RTC_UUID[16] = {0x0e, 0x27, 0x96, 0xdf, 0xd4, 0xcf, 0x5c, 0xad, 0x89, 0xec, 0x1b, 0xba, 0xe4, 0xe1, 0x3f, 0x53};
#define KAZUPC_RTC_NAME "KazuPC RTC"
#define KAZUPC_RTC_DESCRIPTION "Host wall-clock date and time in UTC"
static const uint8_t KAZUPC_AUDIO_UUID[16] = {0xbe, 0xba, 0x11, 0xd2, 0x49, 0xc9, 0x41, 0x20, 0xb2, 0x25, 0x8b, 0x90, 0xa0, 0xeb, 0xa5, 0x3e};
#define KAZUPC_AUDIO_NAME "KazuPC Audio"
#define KAZUPC_AUDIO_DESCRIPTION "Stereo PCM output, 48 kHz s16 ring buffer"
static const uint8_t KAZUPC_CUSTOM_UUID[16] = {0x85, 0xb7, 0x47, 0x45, 0xb2, 0x57, 0x53, 0xbb, 0x81, 0xca, 0x91, 0x2b, 0xa1, 0xee, 0x15, 0xab};
#define KAZUPC_CUSTOM_NAME "KazuPC Custom Device"
#define KAZUPC_CUSTOM_DESCRIPTION "User-defined device identified by UUID"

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
