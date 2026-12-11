// Installer guest: a minimal setup wizard that writes the embedded
// payload to a user-chosen disk (KPSC slots 0-7) as a BOOT
// boot image, then offers to reboot. Every slot is a plain
// writable disk. The disk the installer itself booted from (slot
// in a0, saved by start.S) is never offered as a target, like a
// real PC installer, so it cannot overwrite itself.
//
// Screens: Welcome -> Select disk -> Confirm -> Installing
// (progress bar) -> Done. Reinstalling over an existing BOOT
// payload is allowed after an explicit overwrite confirmation.
// After a successful install the NVRAM boot order is updated so
// the target disk boots first. A no-disk screen is shown when no
// writable disk
// is attached, or an error screen if a disk step fails. Buttons
// and disk rows are clickable; Enter activates the primary button,
// Up/Down move the disk selection and Esc goes back one screen.
// Redraws are paced by the display 0 vsync IRQ.
#include <stdint.h>
#include "mouse_payload.h"

#define MOUSE ((volatile uint32_t *)0x300000000ULL)
#define KEYBOARD ((volatile uint32_t *)0x300001000ULL)
#define IRQ ((volatile uint32_t *)0x300003000ULL)
#define PRESENT ((volatile uint32_t *)0x300004000ULL)
#define GPU ((volatile uint32_t *)0x300005000ULL)
#define SYSTEM ((volatile uint32_t *)0x300008000ULL)
#define BUS ((volatile uint32_t *)0x300009000ULL)
#define KPSC ((volatile uint32_t *)0x30000a000ULL)

#define COL_BG 0x000d1420
#define COL_PANEL 0x001c2733
#define COL_TITLE 0x0024465e
#define COL_BORDER 0x005a7186
#define COL_TEXT 0x00e8eef4
#define COL_DIM 0x009fb2c3
#define COL_BUTTON 0x002a3a4a
#define COL_BUTTON_HOVER 0x003a5a7a
#define COL_PRIMARY 0x002f7fc4
#define COL_PRIMARY_HOVER 0x00409be0
#define COL_ERROR 0x00b03030
#define COL_PROGRESS 0x003fae5a
#define COL_TRACK 0x00131c26

// ------------------------------------------------------------------
// Disk access: unchanged KPSC MMIO DMA sequence.
// ------------------------------------------------------------------

static uint8_t sector[512] __attribute__((aligned(512)));
static uint8_t staging[512] __attribute__((aligned(512)));

static int target_slot = 0;
// Boot slot passed by the firmware in a0 (see start.S).
extern long boot_slot;

static int kpsc_write(uint64_t lba, const uint8_t *dma) {
    KPSC[0x10 / 4] = (uint32_t)target_slot; // DISK_SELECT
    KPSC[0x18 / 4] = (uint32_t)lba;
    KPSC[0x1c / 4] = (uint32_t)(lba >> 32);
    KPSC[0x20 / 4] = 1; // SECTOR_COUNT
    uint64_t addr = (uint64_t)dma;
    KPSC[0x28 / 4] = (uint32_t)addr;
    KPSC[0x2c / 4] = (uint32_t)(addr >> 32);
    KPSC[0x14 / 4] = 2; // COMMAND: WRITE
    while (KPSC[0x08 / 4] == 1) {
    } // STATUS: queued
    int ok = KPSC[0x08 / 4] == 2;
    KPSC[0x48 / 4] = 1; // IRQ_ACK
    return ok;
}

static int kpsc_flush(void) {
    KPSC[0x10 / 4] = (uint32_t)target_slot;
    KPSC[0x14 / 4] = 3; // COMMAND: FLUSH
    while (KPSC[0x08 / 4] == 1) {
    }
    int ok = KPSC[0x08 / 4] == 2;
    KPSC[0x48 / 4] = 1;
    return ok;
}

static int kpsc_read_sector(int slot, uint64_t lba, uint8_t *dma) {
    KPSC[0x10 / 4] = (uint32_t)slot;
    KPSC[0x18 / 4] = (uint32_t)lba;
    KPSC[0x1c / 4] = (uint32_t)(lba >> 32);
    KPSC[0x20 / 4] = 1; // SECTOR_COUNT
    uint64_t addr = (uint64_t)dma;
    KPSC[0x28 / 4] = (uint32_t)addr;
    KPSC[0x2c / 4] = (uint32_t)(addr >> 32);
    KPSC[0x14 / 4] = 1; // COMMAND: READ
    while (KPSC[0x08 / 4] == 1) {
    }
    int ok = KPSC[0x08 / 4] == 2;
    KPSC[0x48 / 4] = 1; // IRQ_ACK
    return ok;
}

// One slot as shown on the select screen.
struct DiskInfo {
    int present;
    int writable;
    int bootable;
    int boot_disk;
    uint64_t existing_payload_bytes; // valid when bootable
    uint64_t sectors;
    uint64_t used_bytes; // sampled estimate, see estimate_usage
};
static struct DiskInfo disks[8]; // slots 0-7
static int any_writable;

static void probe_disks(void) {
    any_writable = 0;
    for (int slot = 0; slot <= 7; slot++) {
        struct DiskInfo *d = &disks[slot];
        KPSC[0x10 / 4] = (uint32_t)slot; // DISK_SELECT
        uint32_t flags = KPSC[0x3c / 4]; // DISK_FLAGS
        uint64_t sectors = (uint64_t)KPSC[0x30 / 4] |
                           ((uint64_t)KPSC[0x34 / 4] << 32);
        d->present = (flags & 1) != 0 && sectors != 0;
        d->boot_disk = slot == (int)boot_slot;
        d->writable = d->present && (flags & 2) != 0 && !d->boot_disk;
        d->sectors = sectors;
        d->used_bytes = 0;
        d->bootable = 0;
        d->existing_payload_bytes = 0;
        if (d->writable)
            any_writable = 1;
        if (d->present && kpsc_read_sector(slot, 0, staging)) {
            const char *magic = "BOOT";
            d->bootable = 1;
            for (int i = 0; i < 4; i++)
                if (staging[i] != (uint8_t)magic[i])
                    d->bootable = 0;
            if (d->bootable) {
                // BOOT record: payload length is the LE u64 at 8.
                uint64_t bytes = 0;
                for (int i = 0; i < 8; i++)
                    bytes |= (uint64_t)staging[8 + i] << (8 * i);
                d->existing_payload_bytes = bytes;
            }
        }
    }
    // Keep the selection on a writable slot when possible.
    if (!disks[target_slot].writable) {
        for (int slot = 0; slot <= 7; slot++)
            if (disks[slot].writable) {
                target_slot = slot;
                break;
            }
    }
}


// Estimate used space per present disk by sampling: read every
// 64th sector and count how many samples are nonzero, then scale
// by capacity. The stride doubles for large disks so a disk never
// needs more than 2048 sample reads (a 64 MiB disk is exactly
// 2048 samples at stride 64). This is only an estimate: a sector
// of zeros may still belong to a file, and vice versa. Runs once
// when the select screen is entered.
static void estimate_usage(void) {
    for (int slot = 0; slot <= 7; slot++) {
        struct DiskInfo *d = &disks[slot];
        d->used_bytes = 0;
        if (!d->present)
            continue;
        uint64_t stride = 64;
        while (d->sectors / stride > 2048)
            stride *= 2;
        uint64_t samples = 0;
        uint64_t nonzero = 0;
        for (uint64_t lba = 0; lba < d->sectors; lba += stride) {
            if (!kpsc_read_sector(slot, lba, staging))
                continue;
            samples++;
            for (int i = 0; i < 512; i++) {
                if (staging[i] != 0) {
                    nonzero++;
                    break;
                }
            }
        }
        if (samples)
            d->used_bytes = d->sectors * nonzero / samples * 512;
    }
}

// ------------------------------------------------------------------
// 5x7 bitmap font, uppercase only. Each glyph is 7 rows of 5 pixels
// stored as one 35 character string, '#' for a set pixel.
// ------------------------------------------------------------------

static const char *const glyphs[] = {
    // A-Z
    " ### ""#   #""#   #""#####""#   #""#   #""#   #",
    "#### ""#   #""#   #""#### ""#   #""#   #""#### ",
    " ### ""#   #""#    ""#    ""#    ""#   #"" ### ",
    "###  ""#  # ""#   #""#   #""#   #""#  # ""###  ",
    "#####""#    ""#    ""#### ""#    ""#    ""#####",
    "#####""#    ""#    ""#### ""#    ""#    ""#    ",
    " ### ""#   #""#    ""#  ##""#   #""#   #"" ####",
    "#   #""#   #""#   #""#####""#   #""#   #""#   #",
    " ### ""  #  ""  #  ""  #  ""  #  ""  #  "" ### ",
    "  ###""   # ""   # ""   # ""   # ""#  # "" ##  ",
    "#   #""#  # ""# #  ""##   ""# #  ""#  # ""#   #",
    "#    ""#    ""#    ""#    ""#    ""#    ""#####",
    "#   #""## ##""# # #""# # #""#   #""#   #""#   #",
    "#   #""##  #""# # #""#  ##""#   #""#   #""#   #",
    " ### ""#   #""#   #""#   #""#   #""#   #"" ### ",
    "#### ""#   #""#   #""#### ""#    ""#    ""#    ",
    " ### ""#   #""#   #""#   #""# # #""#  # "" ## #",
    "#### ""#   #""#   #""#### ""# #  ""#  # ""#   #",
    " ####""#    ""#    "" ### ""    #""    #""#### ",
    "#####""  #  ""  #  ""  #  ""  #  ""  #  ""  #  ",
    "#   #""#   #""#   #""#   #""#   #""#   #"" ### ",
    "#   #""#   #""#   #""#   #""#   #"" # # ""  #  ",
    "#   #""#   #""#   #""# # #""# # #""# # #"" # # ",
    "#   #"" # # ""  #  ""  #  ""  #  "" # # ""#   #",
    "#   #"" # # ""  #  ""  #  ""  #  ""  #  ""  #  ",
    "#####""    #""   # ""  #  "" #   ""#    ""#####",
    // 0-9
    " ### ""#   #""#  ##""# # #""##  #""#   #"" ### ",
    "  #  "" ##  ""  #  ""  #  ""  #  ""  #  "" ### ",
    " ### ""#   #""    #""   # ""  #  "" #   ""#####",
    "#####""   # ""  #  ""   # ""    #""#   #"" ### ",
    "   # ""  ## "" # # ""#  # ""#####""   # ""   # ",
    "#####""#    ""#### ""    #""    #""#   #"" ### ",
    "  ## "" #   ""#    ""#### ""#   #""#   #"" ### ",
    "#####""    #""   # ""  #  "" #   "" #   "" #   ",
    " ### ""#   #""#   #"" ### ""#   #""#   #"" ### ",
    " ### ""#   #""#   #"" ####""    #""   # "" ##  ",
    // space . , : ( ) / - > _ ! % + < ~
    "     ""     ""     ""     ""     ""     ""     ",
    "     ""     ""     ""     ""     "" ##  "" ##  ",
    "     ""     ""     ""     "" ##  ""  #  "" #   ",
    "     "" ##  "" ##  ""     "" ##  "" ##  ""     ",
    "   # ""  #  "" #   "" #   "" #   ""  #  ""   # ",
    " #   ""  #  ""   # ""   # ""   # ""  #  "" #   ",
    "    #""   # ""   # ""  #  "" #   "" #   ""#    ",
    "     ""     ""     ""#####""     ""     ""     ",
    "#    "" #   ""  #  ""   # ""  #  "" #   ""#    ",
    "     ""     ""     ""     ""     ""     ""#####",
    "  #  ""  #  ""  #  ""  #  ""  #  ""     ""  #  ",
    "##  #""## # ""   # ""  #  "" #   ""# ## ""#  ##",
    "     ""  #  ""  #  ""#####""  #  ""  #  ""     ",
    "    #""   # ""  #  "" #   ""  #  ""   # ""    #",
    "     ""     ""  ## "" #  #""##   ""     ""     ",
};

static const char *glyph(char c) {
    if (c >= 'A' && c <= 'Z')
        return glyphs[c - 'A'];
    if (c >= '0' && c <= '9')
        return glyphs[26 + c - '0'];
    const char *punct = " .,:/->_!%+";
    // '(' and ')' sit between ':' and '/' in the table.
    if (c == '(')
        return glyphs[40];
    if (c == ')')
        return glyphs[41];
    if (c == '<')
        return glyphs[49];
    if (c == '~')
        return glyphs[50];
    for (int i = 0; punct[i]; i++) {
        if (punct[i] == c) {
            int index = 36 + i;
            if (i >= 4)
                index += 2; // skip '(' and ')'
            return glyphs[index];
        }
    }
    return glyphs[36]; // space
}

// ------------------------------------------------------------------
// Drawing helpers. The current resolution is read from the GPU
// registers on every redraw, so the wizard follows mode changes.
// ------------------------------------------------------------------

static int screen_w;
static int screen_h;

// Solid fills go through the GPU rectangle command: six MMIO
// writes per rectangle instead of one bus store per pixel, which
// at 1280x720 was close to a million stores per frame.
static void fill_rect(int x, int y, int w, int h, uint32_t color) {
    int x0 = x < 0 ? 0 : x;
    int y0 = y < 0 ? 0 : y;
    int x1 = x + w > screen_w ? screen_w : x + w;
    int y1 = y + h > screen_h ? screen_h : y + h;
    if (x1 <= x0 || y1 <= y0)
        return;
    GPU[0] = (uint32_t)x0;            // destination x
    GPU[1] = (uint32_t)y0;            // destination y
    GPU[2] = (uint32_t)(x1 - x0);     // width
    GPU[3] = (uint32_t)(y1 - y0);     // height
    GPU[4] = color | 0xff000000u;     // ARGB, opaque
    GPU[5] = 1;                       // command: rectangle fill
}

static void border_rect(int x, int y, int w, int h, uint32_t color) {
    fill_rect(x, y, w, 2, color);
    fill_rect(x, y + h - 2, w, 2, color);
    fill_rect(x, y, 2, h, color);
    fill_rect(x + w - 2, y, 2, h, color);
}

static int text_width(const char *s, int scale) {
    int n = 0;
    while (s[n])
        n++;
    return n ? n * 6 * scale - scale : 0;
}

static void draw_text(int x, int y, int scale, uint32_t color, const char *s) {
    for (int n = 0; s[n]; n++) {
        const char *g = glyph(s[n]);
        for (int row = 0; row < 7; row++) {
            // One GPU rectangle per horizontal run of set pixels.
            int col = 0;
            while (col < 5) {
                if (g[row * 5 + col] != '#') {
                    col++;
                    continue;
                }
                int start = col;
                while (col < 5 && g[row * 5 + col] == '#')
                    col++;
                fill_rect(x + (n * 6 + start) * scale, y + row * scale,
                          (col - start) * scale, scale, color);
            }
        }
    }
}

// Append a decimal number to a string buffer, return the new end.
static char *append_number(char *dst, uint64_t value) {
    char digits[20];
    int n = 0;
    if (value == 0)
        digits[n++] = '0';
    while (value) {
        digits[n++] = (char)('0' + value % 10);
        value /= 10;
    }
    while (n)
        *dst++ = digits[--n];
    *dst = 0;
    return dst;
}

static char *append_text(char *dst, const char *s) {
    while (*s)
        *dst++ = *s++;
    *dst = 0;
    return dst;
}

// Append a byte size as KiB, MiB, or GiB with one decimal, sized
// to fit a disk row: "512KIB", "64MIB", "2.0GIB".
static char *append_size(char *dst, uint64_t bytes) {
    const uint64_t kib = 1024, mib = kib * 1024, gib = mib * 1024;
    if (bytes < mib) {
        dst = append_number(dst, (bytes + kib / 2) / kib);
        return append_text(dst, "KIB");
    }
    if (bytes < gib) {
        dst = append_number(dst, (bytes + mib / 2) / mib);
        return append_text(dst, "MIB");
    }
    uint64_t tenths = (bytes * 10 + gib / 2) / gib;
    dst = append_number(dst, tenths / 10);
    dst = append_text(dst, ".");
    dst = append_number(dst, tenths % 10);
    return append_text(dst, "GIB");
}

// ------------------------------------------------------------------
// Wizard state and layout.
// ------------------------------------------------------------------

enum Screen { WELCOME, SELECT, CONFIRM, INSTALLING, DONE, ERROR, NO_DISK };
enum Action { ACT_NONE, ACT_NEXT, ACT_BACK, ACT_INSTALL, ACT_REBOOT };

struct Button {
    int x, y, w, h;
    const char *label;
    enum Action action;
    int primary;
};

static enum Screen screen = WELCOME;
static struct Button buttons[2];
static int button_count;
static int progress_done;  // install steps finished
static int progress_total; // install steps overall
static int boot_order_updated;
static int mouse_x, mouse_y;

static int panel_x, panel_y, panel_w, panel_h;

static void layout(void) {
    screen_w = (int)GPU[7];  // offset 28: display width
    screen_h = (int)GPU[8];  // offset 32: display height
    panel_w = screen_w - 80;
    if (panel_w > 560)
        panel_w = 560;
    if (panel_w < 280)
        panel_w = screen_w - 16;
    panel_h = screen_h - 80;
    if (panel_h > 360)
        panel_h = 360;
    if (panel_h < 240)
        panel_h = screen_h - 16;
    panel_x = (screen_w - panel_w) / 2;
    panel_y = (screen_h - panel_h) / 2;
}

static void add_button(const char *label, enum Action action, int primary) {
    struct Button *b = &buttons[button_count++];
    b->w = 140;
    b->h = 40;
    // Primary button sits at the bottom right; a secondary button
    // goes to its left.
    b->x = panel_x + panel_w - 24 - b->w -
           (primary ? 0 : 156);
    b->y = panel_y + panel_h - 64;
    b->label = label;
    b->action = action;
    b->primary = primary;
}

static int hovered(const struct Button *b) {
    return MOUSE[4] == 0 && mouse_x >= b->x && mouse_x < b->x + b->w &&
           mouse_y >= b->y && mouse_y < b->y + b->h;
}

static void draw_lines(int x, int y, const char *const *lines, int count,
                       uint32_t color) {
    for (int i = 0; i < count; i++)
        if (lines[i][0])
            draw_text(x, y + i * 22, 2, color, lines[i]);
}

static void draw_cursor(void) {
    if (MOUSE[4] != 0)
        return;
    // Small arrow with the hotspot at the mouse position, in case
    // the host cursor is not visible over the window.
    static const char *const arrow[] = {
        "#       ", "##      ", "#.#     ", "#..#    ",
        "#...#   ", "#....#  ", "#.....# ", "#......#",
        "#...####", "#..#    ", "#.# #   ", "##  #   ",
        "#    #  ",
    };
    for (int row = 0; row < 13; row++) {
        int col = 0;
        while (col < 8) {
            char p = arrow[row][col];
            if (p == ' ') {
                col++;
                continue;
            }
            int start = col;
            while (col < 8 && arrow[row][col] == p)
                col++;
            fill_rect(mouse_x + start, mouse_y + row, col - start, 1,
                      p == '#' ? COL_TEXT : 0x00000000);
        }
    }
}

// Select-screen disk rows: shared by drawing and click handling.
#define DISK_ROW_H 24
static int disk_row_x(void) { return panel_x + 28; }
static int disk_row_y(int i) { return panel_y + 76 + 20 + i * DISK_ROW_H; }
static int disk_row_w(void) { return panel_w - 56; }
static int disk_row_hovered(int i) {
    int x = disk_row_x(), y = disk_row_y(i);
    return MOUSE[4] == 0 && mouse_x >= x && mouse_x < x + disk_row_w() &&
           mouse_y >= y && mouse_y < y + DISK_ROW_H - 2;
}

static void draw(void) {
    layout();
    fill_rect(0, 0, screen_w, screen_h, COL_BG);
    fill_rect(panel_x, panel_y, panel_w, panel_h, COL_PANEL);
    border_rect(panel_x, panel_y, panel_w, panel_h, COL_BORDER);
    // Title bar.
    uint32_t title_col = screen == ERROR ? COL_ERROR : COL_TITLE;
    fill_rect(panel_x + 2, panel_y + 2, panel_w - 4, 44, title_col);
    int title_scale = panel_w >= 440 ? 3 : 2;
    draw_text(panel_x + 20, panel_y + (title_scale == 3 ? 13 : 16),
              title_scale, COL_TEXT, "KAZUPC INSTALLER");
    if (screen == WELCOME || screen == SELECT || screen == CONFIRM) {
        const char *step = screen == WELCOME   ? "STEP 1/3"
                           : screen == SELECT  ? "STEP 2/3"
                                               : "STEP 3/3";
        draw_text(panel_x + panel_w - 20 - text_width(step, 2),
                  panel_y + 16, 2, COL_DIM, step);
    }

    int body_x = panel_x + 28;
    int body_y = panel_y + 76;
    button_count = 0;

    switch (screen) {
    case WELCOME: {
        static const char *const lines[] = {
            "WELCOME TO THE KAZUPC INSTALLER.",
            "",
            "THIS INSTALLER WRITES THE",
            "EMBEDDED PROGRAM TO A DISK",
            "YOU CHOOSE. THE INSTALLER",
            "DISK ITSELF IS EXCLUDED.",
            "",
            "PRESS NEXT TO CONTINUE.",
        };
        draw_lines(body_x, body_y, lines, 8, COL_TEXT);
        add_button("NEXT >", ACT_NEXT, 1);
        break;
    }
    case SELECT: {
        draw_text(body_x, body_y, 2, COL_TEXT, "CHOOSE THE TARGET DISK:");
        for (int i = 0; i < 8; i++) {
            int slot = i;
            struct DiskInfo *d = &disks[i];
            int x = disk_row_x(), y = disk_row_y(i), w = disk_row_w();
            int selected = slot == target_slot && d->writable;
            if (selected)
                fill_rect(x, y, w, DISK_ROW_H - 2, COL_PRIMARY);
            else if (d->writable && disk_row_hovered(i))
                fill_rect(x, y, w, DISK_ROW_H - 2, COL_BUTTON_HOVER);
            border_rect(x, y, w, DISK_ROW_H - 2, COL_BORDER);
            char line[64];
            char *end = append_text(line, "DISK ");
            end = append_number(end, (uint64_t)slot);
            end = append_text(end, ": ");
            if (!d->present) {
                append_text(end, "EMPTY");
            } else {
                end = append_size(end, d->sectors * 512);
                end = append_text(end, ", ~");
                end = append_size(end, d->used_bytes);
                end = append_text(end, " USED");
                if (d->boot_disk)
                    append_text(end, " (INSTALLER)");
                else if (d->bootable)
                    append_text(end, " (BOOTABLE)");
            }
            draw_text(x + 12, y + 5, 2,
                      d->writable ? COL_TEXT : COL_DIM, line);
        }
        add_button("NEXT >", ACT_NEXT, 1);
        add_button("< BACK", ACT_BACK, 0);
        break;
    }
    case NO_DISK: {
        static const char *const lines[] = {
            "NO WRITABLE DISK FOUND.",
            "",
            "ATTACH A DISK TO INSTALL TO",
            "WITH THE DISK MENU OR THE",
            "--DISK OPTION, THEN REBOOT",
            "AND RUN THE INSTALLER AGAIN.",
            "",
            "THE INSTALLER DISK ITSELF",
            "CANNOT BE THE TARGET.",
        };
        draw_lines(body_x, body_y, lines, 9, COL_TEXT);
        add_button("REBOOT", ACT_REBOOT, 1);
        break;
    }
    case CONFIRM: {
        struct DiskInfo *target = &disks[target_slot];
        char payload_line[48];
        char *end = append_text(payload_line, "NEW PAYLOAD: ");
        end = append_number(end, sizeof(payload));
        append_text(end, " BYTES");
        char existing_line[48];
        end = append_text(existing_line, "EXISTING: ");
        end = append_number(end, target->existing_payload_bytes);
        append_text(end, " BYTES");
        char target_line[48];
        end = append_text(target_line, "TARGET: DISK ");
        end = append_number(end, (uint64_t)target_slot);
        end = append_text(end, " (SLOT ");
        end = append_number(end, (uint64_t)target_slot);
        append_text(end, ")");
        const char *lines[] = {
            target->bootable ? "REINSTALL ON THIS DISK?"
                             : "READY TO INSTALL.",
            "",
            target_line,
            target->bootable ? existing_line : payload_line,
            target->bootable ? payload_line : "",
            "",
            target->bootable
                ? "WARNING: THE EXISTING BOOT"
                : "WARNING: THE BOOT AREA ON",
            target->bootable
                ? "PROGRAM WILL BE OVERWRITTEN."
                : "THIS DISK WILL BE WRITTEN.",
            target->bootable
                ? "PRESS INSTALL TO OVERWRITE."
                : "IT WILL BOOT FIRST AFTER.",
        };
        draw_lines(body_x, body_y, lines, 9, COL_TEXT);
        add_button("INSTALL", ACT_INSTALL, 1);
        add_button("< BACK", ACT_BACK, 0);
        break;
    }
    case INSTALLING: {
        char writing_line[48];
        char *wend = append_text(writing_line, "WRITING TO DISK ");
        wend = append_number(wend, (uint64_t)target_slot);
        append_text(wend, ".");
        const char *lines[] = {
            "INSTALLING...",
            "",
            writing_line,
            "DO NOT TURN OFF THE MACHINE.",
        };
        draw_lines(body_x, body_y, lines, 4, COL_TEXT);
        int bar_x = body_x;
        int bar_y = body_y + 5 * 22;
        int bar_w = panel_w - 56;
        int bar_h = 24;
        fill_rect(bar_x, bar_y, bar_w, bar_h, COL_TRACK);
        border_rect(bar_x, bar_y, bar_w, bar_h, COL_BORDER);
        int filled = progress_total
                         ? (bar_w - 4) * progress_done / progress_total
                         : 0;
        fill_rect(bar_x + 2, bar_y + 2, filled, bar_h - 4, COL_PROGRESS);
        char percent[16];
        char *end = append_number(
            percent, progress_total
                         ? (uint64_t)(100 * progress_done / progress_total)
                         : 0);
        append_text(end, "%");
        draw_text(bar_x + (bar_w - text_width(percent, 2)) / 2,
                  bar_y + bar_h + 12, 2, COL_DIM, percent);
        break;
    }
    case DONE: {
        char done_line[48];
        char *dend = append_text(done_line, "DISK ");
        dend = append_number(dend, (uint64_t)target_slot);
        append_text(dend, " WILL BOOT FIRST");
        const char *lines[] = {
            "INSTALLATION COMPLETE.",
            "",
            boot_order_updated ? "BOOT ORDER UPDATED."
                               : "BOOT ORDER NOT UPDATED.",
            boot_order_updated ? done_line
                               : "USE F12 OR SETUP TO BOOT",
            boot_order_updated ? "ON THE NEXT RESTART."
                               : "THE INSTALLED DISK.",
            "",
            "PRESS REBOOT TO CONTINUE.",
        };
        draw_lines(body_x, body_y, lines, 7, COL_TEXT);
        add_button("REBOOT", ACT_REBOOT, 1);
        break;
    }
    case ERROR: {
        static const char *const lines[] = {
            "INSTALLATION FAILED.",
            "",
            "THE TARGET DISK COULD NOT",
            "BE WRITTEN. CHECK THAT THE",
            "DISK IS PRESENT AND TRY AGAIN.",
        };
        draw_lines(body_x, body_y, lines, 5, COL_TEXT);
        add_button("REBOOT", ACT_REBOOT, 1);
        break;
    }
    }

    for (int i = 0; i < button_count; i++) {
        struct Button *b = &buttons[i];
        uint32_t fill = b->primary
                            ? (hovered(b) ? COL_PRIMARY_HOVER : COL_PRIMARY)
                            : (hovered(b) ? COL_BUTTON_HOVER : COL_BUTTON);
        fill_rect(b->x, b->y, b->w, b->h, fill);
        border_rect(b->x, b->y, b->w, b->h, COL_BORDER);
        draw_text(b->x + (b->w - text_width(b->label, 2)) / 2,
                  b->y + (b->h - 14) / 2, 2, COL_TEXT, b->label);
    }

    draw_cursor();
    PRESENT[0] = 1; // queue flip at next vsync
}

// ------------------------------------------------------------------
// Install sequence, with progress redraws between disk steps.
// ------------------------------------------------------------------

static void wait_vsync(void) {
    while ((IRQ[0] & 8) == 0) {
        // Ack input bits so MEI deasserts and wfi actually sleeps;
        // a pending mouse bit would spin this loop at full speed.
        IRQ[1] = IRQ[0] & ~8u;
        __asm__ volatile("wfi");
    }
    IRQ[1] = IRQ[0]; // acknowledge vsync and input bits
}

static int install_step(int ok) {
    // Show progress before the step, paced to vsync so each update
    // is visible even though the writes themselves are fast.
    wait_vsync();
    draw();
    if (!ok)
        return 0;
    progress_done++;
    return 1;
}


// Find NVRAM (bus class 8) through the KazuPC Bus device list.
static volatile uint32_t *find_nvram(void) {
    if (BUS[0] != 0x4b425553u || BUS[1] != 1) // magic, version
        return 0;
    uint32_t count = BUS[2];
    if (count > 2047)
        count = 2047;
    for (uint32_t i = 0; i < count; i++) {
        volatile uint32_t *record = BUS + 8 + i * 8; // 32-byte records
        if (record[1] != 8)                          // class: NVRAM
            continue;
        uint64_t base = (uint64_t)record[4] | ((uint64_t)record[5] << 32);
        uint64_t size = (uint64_t)record[6] | ((uint64_t)record[7] << 32);
        if (base && size >= 8)
            return (volatile uint32_t *)(uintptr_t)base;
    }
    return 0;
}

// Move the target slot to the front of the saved boot order,
// preserving the relative order of the other slots. NVRAM word 1
// (offset 4) holds eight 3-bit slot numbers in priority order in
// bits 0-23 with a 0x4B magic byte in bits 24-31; word 0 (boot
// delay/logo) is left untouched. A plain MMIO write persists
// synchronously on the host. Returns 1 when the new order was
// written and read back.
static int update_boot_order(void) {
    volatile uint32_t *nvram = find_nvram();
    if (!nvram)
        return 0;
    int order[8] = {0, 1, 2, 3, 4, 5, 6, 7};
    uint32_t word = nvram[1];
    if ((word >> 24) == 0x4b) {
        int seen = 0;
        int valid = 1;
        for (int i = 0; i < 8; i++) {
            order[i] = (int)((word >> (3 * i)) & 7);
            if (seen & (1 << order[i]))
                valid = 0;
            seen |= 1 << order[i];
        }
        if (!valid || seen != 0xff)
            for (int i = 0; i < 8; i++)
                order[i] = i;
    }
    uint32_t next = 0x4b000000u | (uint32_t)target_slot;
    int position = 1;
    for (int i = 0; i < 8; i++) {
        if (order[i] == target_slot)
            continue;
        next |= (uint32_t)order[i] << (3 * position++);
    }
    nvram[1] = next;
    return nvram[1] == next;
}

static void run_install(void) {
    screen = INSTALLING;
    uint64_t sectors = (sizeof(payload) + 511) / 512;
    progress_total = (int)sectors + 3; // record + payload + flush + boot order
    progress_done = 0;
    draw();

    for (int i = 0; i < 512; i++)
        sector[i] = 0;
    const char *magic = "BOOT";
    for (int i = 0; i < 4; i++)
        sector[i] = magic[i];
    uint64_t fields[4] = {sizeof(payload), 0, 0, 1};
    for (int f = 0; f < 4; f++)
        for (int i = 0; i < 8; i++)
            sector[8 + f * 8 + i] = (uint8_t)(fields[f] >> (8 * i));

    int ok = install_step(1) && kpsc_write(0, sector);
    for (uint64_t s = 0; ok && s < sectors; s++) {
        for (int i = 0; i < 512; i++) {
            uint64_t at = s * 512 + i;
            staging[i] = at < sizeof(payload) ? payload[at] : 0;
        }
        ok = install_step(ok) && kpsc_write(1 + s, staging);
    }
    ok = install_step(ok) && kpsc_flush();
    boot_order_updated = 0;
    if (ok) {
        // The payload is safely on disk; a boot-order failure does
        // not fail the install, it is reported on the done screen.
        install_step(1);
        boot_order_updated = update_boot_order();
    }
    if (ok) {
        progress_done = progress_total;
        wait_vsync();
        draw(); // show the full bar before the done screen
    }
    screen = ok ? DONE : ERROR;
}

// ------------------------------------------------------------------
// Input and main loop.
// ------------------------------------------------------------------

static int key_down(int usage) {
    return (KEYBOARD[usage / 32] >> (usage % 32)) & 1;
}

int main(void) {
    // Enable the external interrupt so wfi wakes on vsync/input.
    __asm__ volatile("csrw mie, %0" ::"r"(1ULL << 11));
    // GPU state must reach 3 before drawing commands run; the
    // state register only accepts 0 or the next step up.
    GPU[6] = 0;
    GPU[6] = 1;
    GPU[6] = 2;
    GPU[6] = 3;
    mouse_x = (int)MOUSE[0];
    mouse_y = (int)MOUSE[1];
    probe_disks();
    if (!any_writable)
        screen = NO_DISK;
    draw();

    int prev_buttons = 0;
    int prev_enter = 0;
    int prev_esc = 0;
    int prev_up = 0;
    int prev_down = 0;
    int drawn_w = screen_w;
    int drawn_h = screen_h;

    for (;;) {
        wait_vsync();
        int new_x = (int)MOUSE[0];
        int new_y = (int)MOUSE[1];
        int moved = new_x != mouse_x || new_y != mouse_y;
        mouse_x = new_x;
        mouse_y = new_y;

        int buttons_now = (int)MOUSE[2];
        int clicked = (buttons_now & 1) && !(prev_buttons & 1) &&
                      MOUSE[4] == 0;
        prev_buttons = buttons_now;
        int enter = key_down(40);
        int esc = key_down(41);
        int enter_pressed = enter && !prev_enter;
        int esc_pressed = esc && !prev_esc;
        prev_enter = enter;
        prev_esc = esc;
        int up = key_down(82);
        int down_key = key_down(81);
        int up_pressed = up && !prev_up;
        int down_pressed = down_key && !prev_down;
        prev_up = up;
        prev_down = down_key;

        int selection_changed = 0;
        if (screen == SELECT && (up_pressed || down_pressed)) {
            int step = down_pressed ? 1 : -1;
            for (int slot = target_slot + step; slot >= 0 && slot <= 7;
                 slot += step) {
                if (disks[slot].writable) {
                    target_slot = slot;
                    selection_changed = 1;
                    break;
                }
            }
        }
        if (screen == SELECT && clicked) {
            for (int i = 0; i < 8; i++)
                if (disks[i].writable && disk_row_hovered(i)) {
                    target_slot = i;
                    selection_changed = 1;
                }
        }

        enum Action action = ACT_NONE;
        if (clicked) {
            for (int i = 0; i < button_count; i++)
                if (hovered(&buttons[i]))
                    action = buttons[i].action;
        }
        if (enter_pressed) {
            for (int i = 0; i < button_count; i++)
                if (buttons[i].primary)
                    action = buttons[i].action;
        }
        if (esc_pressed && (screen == CONFIRM || screen == SELECT))
            action = ACT_BACK;

        switch (action) {
        case ACT_NEXT:
            if (screen == WELCOME) {
                probe_disks();
                if (any_writable)
                    estimate_usage();
                screen = any_writable ? SELECT : NO_DISK;
            } else if (screen == SELECT) {
                screen = CONFIRM;
            }
            break;
        case ACT_BACK:
            screen = screen == CONFIRM ? SELECT : WELCOME;
            break;
        case ACT_INSTALL:
            run_install();
            // Refresh edge state so input held during the install
            // does not immediately trigger the next screen.
            prev_buttons = (int)MOUSE[2];
            prev_enter = key_down(40);
            prev_esc = key_down(41);
            prev_up = key_down(82);
            prev_down = key_down(81);
            break;
        case ACT_REBOOT:
            SYSTEM[0] = 1;
            for (;;)
                __asm__ volatile("wfi");
        case ACT_NONE:
            break;
        }

        if (action != ACT_NONE || selection_changed || moved ||
            (int)GPU[7] != drawn_w ||
            (int)GPU[8] != drawn_h) {
            draw();
            drawn_w = screen_w;
            drawn_h = screen_h;
        }
    }
}
