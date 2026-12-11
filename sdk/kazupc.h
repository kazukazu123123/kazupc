/* KazuPC guest SDK, high-level API.
 *
 * One header for writing a guest program in a few lines:
 *
 *     #include "kazupc.h"
 *
 *     int main(void) {
 *         kazupc_init();
 *         for (;;) {
 *             kazupc_clear(KAZUPC_DARK_BLUE);
 *             kazupc_rect(kazupc_mouse_x(), kazupc_mouse_y(), 8, 8,
 *                         KAZUPC_WHITE);
 *             kazupc_present();
 *             kazupc_wait_vsync();
 *         }
 *     }
 *
 * Colors are 0xAARRGGBB; an alpha of 0 is treated as opaque, so
 * plain 0xRRGGBB works too. Drawing goes to display 0 through GPU
 * commands (clipped to the screen); kazupc_present() queues the
 * frame for the next vsync. Input is polled: read the mouse and
 * keyboard state whenever you need it.
 *
 * This header is hand-written on top of the generated low-level
 * HAL (kazupc_hal.h, included below). Everything from the HAL --
 * bus enumeration, storage, NVRAM, reboot, mode setting -- stays
 * available when you outgrow this layer.
 */
#ifndef KAZUPC_H
#define KAZUPC_H

#include "kazupc_hal.h"

/* ---- Colors ---- */

#define KAZUPC_RGB(r, g, b)                                                \
    (0xff000000u | ((uint32_t)(r) << 16) | ((uint32_t)(g) << 8) |          \
     (uint32_t)(b))
#define KAZUPC_RGBA(r, g, b, a)                                            \
    (((uint32_t)(a) << 24) | ((uint32_t)(r) << 16) |                       \
     ((uint32_t)(g) << 8) | (uint32_t)(b))

#define KAZUPC_BLACK 0xff000000u
#define KAZUPC_WHITE 0xffffffffu
#define KAZUPC_RED 0xffff0000u
#define KAZUPC_GREEN 0xff00ff00u
#define KAZUPC_BLUE 0xff0000ffu
#define KAZUPC_YELLOW 0xffffff00u
#define KAZUPC_CYAN 0xff00ffffu
#define KAZUPC_MAGENTA 0xffff00ffu
#define KAZUPC_ORANGE 0xffff8000u
#define KAZUPC_GRAY 0xff808080u
#define KAZUPC_DARK_BLUE 0xff002060u

/* ---- Keys (USB HID usage codes for kazupc_key_down) ---- */
/* Letters are 4 (A) to 29 (Z), digits 30 (1) to 39 (0). */

#define KAZUPC_KEY_ENTER 40
#define KAZUPC_KEY_ESC 41
#define KAZUPC_KEY_BACKSPACE 42
#define KAZUPC_KEY_TAB 43
#define KAZUPC_KEY_SPACE 44
#define KAZUPC_KEY_RIGHT 79
#define KAZUPC_KEY_LEFT 80
#define KAZUPC_KEY_DOWN 81
#define KAZUPC_KEY_UP 82
#define KAZUPC_KEY_F1 58
#define KAZUPC_KEY_F2 59
#define KAZUPC_KEY_F12 69

#ifdef __cplusplus
extern "C" {
#endif

/* Alpha 0 means "forgot the alpha byte": treat as opaque. */
static inline uint32_t kazupc__color(uint32_t color) {
    return (color >> 24) == 0 ? color | 0xff000000u : color;
}

/* Call once at startup. Enables the interrupts wait_vsync and
 * sleep_ms rely on and brings the GPU to its drawing state.
 * Returns 1 when a display is present, 0 otherwise. */
static inline int kazupc_init(void) {
    kazupc_interrupts(1);
    uint64_t gpu = kazupc_find(KAZUPC_CLASS_GPU);
    if (gpu) {
        /* The GPU state register only accepts 0 or the next step
         * up, and drawing commands run only in state 3. */
        for (uint32_t state = 0; state <= 3; state++)
            kazupc_write32(gpu + KAZUPC_GPU_STATE, state);
    }
    return kazupc_display_get().width > 0;
}

/* ---- Screen ---- */

static inline int kazupc_screen_width(void) {
    return kazupc_display_get().width;
}

static inline int kazupc_screen_height(void) {
    return kazupc_display_get().height;
}

/* Read display 0 resolution into *width and *height. Either
 * pointer may be NULL to skip that dimension. */
static inline void kazupc_get_resolution(int *width, int *height) {
    kazupc_display d = kazupc_display_get();
    if (width)
        *width = d.width;
    if (height)
        *height = d.height;
}

/* Change display 0 resolution. Valid modes are 64..=3840 wide
 * and 64..=2160 high; an invalid mode is ignored. Takes effect
 * immediately: the host window resizes and the next frame
 * should be drawn at the new size. Returns 1 when the new
 * mode is in effect, 0 otherwise. */
static inline int kazupc_set_resolution(int width, int height) {
    uint64_t base = kazupc_find(KAZUPC_CLASS_PRESENT);
    if (!base || width < 64 || width > 3840 || height < 64 ||
        height > 2160)
        return 0;
    kazupc_write32(base + KAZUPC_PRESENT_MODE_WIDTH, (uint32_t)width);
    kazupc_write32(base + KAZUPC_PRESENT_MODE_HEIGHT, (uint32_t)height);
    kazupc_write32(base + KAZUPC_PRESENT_MODE_APPLY, 1);
    return kazupc_screen_width() == width &&
           kazupc_screen_height() == height;
}

/* Filled rectangle, clipped to the screen. Alpha blends. */
static inline void kazupc_rect(int x, int y, int w, int h,
                               uint32_t color) {
    kazupc_display d = kazupc_display_get();
    if (x < 0) {
        w += x;
        x = 0;
    }
    if (y < 0) {
        h += y;
        y = 0;
    }
    if (x + w > d.width)
        w = d.width - x;
    if (y + h > d.height)
        h = d.height - y;
    if (w > 0 && h > 0)
        kazupc_gpu_rect(x, y, w, h, kazupc__color(color));
}

static inline void kazupc_clear(uint32_t color) {
    kazupc_rect(0, 0, kazupc_screen_width(), kazupc_screen_height(),
                color);
}

static inline void kazupc_draw_pixel(int x, int y, uint32_t color) {
    kazupc_display d = kazupc_display_get();
    kazupc_pixel(&d, x, y, color & 0x00ffffffu);
}

/* 5x7 text through the GPU glyph command. Letters render in
 * uppercase; digits and . / % : are available, anything else
 * shows as ?. Each character advances 6 pixels, '\n' starts a
 * new line 8 pixels down. Characters partly off the left or
 * top edge are skipped. */
static inline void kazupc_text(int x, int y, uint32_t color,
                               const char *text) {
    uint64_t gpu = kazupc_find(KAZUPC_CLASS_GPU);
    if (!gpu || !text)
        return;
    int start_x = x;
    for (const char *p = text; *p; p++) {
        if (*p == '\n') {
            x = start_x;
            y += 8;
            continue;
        }
        if (x >= 0 && y >= 0) {
            kazupc_write32(gpu + KAZUPC_GPU_X, (uint32_t)x);
            kazupc_write32(gpu + KAZUPC_GPU_Y, (uint32_t)y);
            kazupc_write32(gpu + KAZUPC_GPU_W, (unsigned char)*p);
            kazupc_write32(gpu + KAZUPC_GPU_COLOR,
                           kazupc__color(color));
            kazupc_write32(gpu + KAZUPC_GPU_COMMAND, KAZUPC_GPU_GLYPH);
        }
        x += 6;
    }
}

/* kazupc_present() from the HAL queues the frame just drawn;
 * it scans out at the next vsync. */

/* Block until the next vsync of display 0. The usual frame
 * pacing: draw, present, wait_vsync, repeat. Input edges that
 * arrive while waiting are acknowledged (input is polled, so
 * nothing is lost). */
static inline void kazupc_wait_vsync(void) {
    if (!kazupc_find(KAZUPC_CLASS_INTERRUPT))
        return;
    kazupc_interrupts(1);
    const uint32_t vsync = 1u << KAZUPC_IRQ_VSYNC_BASE;
    while ((kazupc_pending() & vsync) == 0) {
        kazupc_ack_mask(kazupc_pending() & ~vsync);
        kazupc_idle();
    }
    kazupc_ack_mask(vsync);
}

/* ---- Devices ---- */

/* A UUID identifies a device type (the KAZUPC_<DEVICE>_UUID
 * constants), not a single instance: several devices may carry
 * the same UUID, and that is not an error. Fill *out with the
 * first such device in bus enumeration order, or return 0 when
 * absent. kazupc_find_uuid_first() from the HAL returns just
 * its BAR base; kazupc_device_name() and
 * kazupc_device_description() read the record strings. Class
 * lookup (kazupc_find(KAZUPC_CLASS_MOUSE)) keeps working. */
static inline int kazupc_device_by_uuid(const uint8_t uuid[16],
                                        kazupc_device *out) {
    if (!uuid || !out)
        return 0;
    uint32_t count = kazupc_device_count();
    for (uint32_t i = 0; i < count; i++) {
        if (!kazupc_device_get(i, out))
            continue;
        int equal = 1;
        for (uint32_t j = 0; j < 16; j++)
            equal &= out->uuid[j] == uuid[j];
        if (equal)
            return 1;
    }
    return 0;
}

/* Fill out[] with the records of every device carrying this
 * device-type UUID, in bus enumeration order, up to max
 * entries (out may be NULL when max is 0, to just count).
 * Returns the total number of matches, which may exceed max;
 * pick an instance by its index in this order. For BAR bases
 * only, kazupc_find_uuid(uuid, bases, max) from the HAL does
 * the same enumeration. */
static inline uint32_t kazupc_devices_by_uuid(
    const uint8_t uuid[16], kazupc_device *out, uint32_t max) {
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
        if (out && total < max)
            out[total] = dev;
        total++;
    }
    return total;
}

/* ---- Input ---- */

/* kazupc_mouse_x(), kazupc_mouse_y() and kazupc_mouse_buttons()
 * come from the HAL. Buttons is a bitmask; nonzero means some
 * button is held. */

/* 1 while the key with this HID usage code is held down. */
static inline int kazupc_key_down(int hid_code) {
    return hid_code >= 0 && kazupc_key((uint32_t)hid_code);
}

/* ---- Time ---- */

/* Wall-clock Unix seconds (UTC) from the RTC, 0 if absent.
 * kazupc_rtc_unix() also comes from the HAL; reading it latches
 * the snapshot kazupc_rtc_date() reports. */
typedef struct {
    uint32_t year, month, day;
    uint32_t hour, minute, second;
    uint32_t weekday; /* 0 = Sunday */
} kazupc_date;

static inline kazupc_date kazupc_rtc_date(void) {
    kazupc_date d = {0, 0, 0, 0, 0, 0, 0};
    uint64_t base = kazupc_find(KAZUPC_CLASS_RTC);
    if (!base)
        return d;
    kazupc_rtc_unix(); /* latch a consistent snapshot */
    d.year = kazupc_read32(base + KAZUPC_RTC_YEAR);
    d.month = kazupc_read32(base + KAZUPC_RTC_MONTH);
    d.day = kazupc_read32(base + KAZUPC_RTC_DAY);
    d.hour = kazupc_read32(base + KAZUPC_RTC_HOUR);
    d.minute = kazupc_read32(base + KAZUPC_RTC_MINUTE);
    d.second = kazupc_read32(base + KAZUPC_RTC_SECOND);
    d.weekday = kazupc_read32(base + KAZUPC_RTC_WEEKDAY);
    return d;
}

/* Milliseconds since boot (the timer counts microseconds). */
static inline uint64_t kazupc_time_ms(void) {
    return kazupc_timer() / 1000;
}

/* Sleep for about ms milliseconds, waking on the timer instead
 * of spinning. A vsync that lands during the sleep stays
 * pending for the next kazupc_wait_vsync(). */
static inline void kazupc_sleep_ms(uint32_t ms) {
    if (!kazupc_find(KAZUPC_CLASS_TIMER))
        return;
    kazupc_interrupts(1);
    uint64_t end = kazupc_timer() + (uint64_t)ms * 1000;
    kazupc_deadline(end);
#if defined(__riscv)
    /* Mask the external interrupt while sleeping, or a pending
     * vsync/input bit would wake wfi in a busy loop. */
    __asm__ volatile("csrc mie, %0" ::"r"(1ULL << 11));
#endif
    while (kazupc_timer() < end)
        kazupc_idle();
#if defined(__riscv)
    __asm__ volatile("csrs mie, %0" ::"r"(1ULL << 11));
#endif
    kazupc_deadline(~0ULL);
}


/* ---- Audio (s16 stereo 48 kHz) ---- */

/* Queue interleaved s16 stereo samples for playback, starting
 * the device on first use. Blocks (polling) until every frame
 * is queued; the ring holds 8191 frames (~171 ms), so a
 * frame-loop feed has several frames of underrun slack.
 * Returns frames queued,
 * or 0 if there is no audio device. The HAL also exposes the
 * raw ring (kazupc_audio_start/free_frames/write_pos) for
 * interrupt-driven feeding; the half-empty IRQ is pending
 * bit KAZUPC_IRQ_AUDIO. */
static inline uint32_t kazupc_audio_write(const int16_t *samples,
                                          uint32_t frames) {
    static int16_t ring[KAZUPC_AUDIO_FORMAT_BUFFER_FRAMES * 2];
    static int started;
    if (!kazupc_find(KAZUPC_CLASS_AUDIO) || !samples)
        return 0;
    if (!started) {
        if (kazupc_audio_start((uint64_t)(uintptr_t)ring) != 0)
            return 0;
        started = 1;
    }
    uint32_t done = 0;
    while (done < frames) {
        uint32_t free_frames = kazupc_audio_free_frames();
        if (free_frames == 0)
            continue;
        uint32_t chunk = frames - done;
        if (chunk > free_frames)
            chunk = free_frames;
        uint32_t pos = kazupc_audio_write_pos();
        for (uint32_t i = 0; i < chunk; i++) {
            uint32_t at = (pos + i) % KAZUPC_AUDIO_FORMAT_BUFFER_FRAMES;
            ring[at * 2] = samples[(done + i) * 2];
            ring[at * 2 + 1] = samples[(done + i) * 2 + 1];
        }
        kazupc_audio_set_write_pos(pos + chunk);
        done += chunk;
    }
    return done;
}

static inline void kazupc_audio_stop_playback(void) {
    kazupc_audio_stop();
}

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* KAZUPC_H */
