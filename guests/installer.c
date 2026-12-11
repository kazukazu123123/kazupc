// Installer guest: a minimal setup wizard that writes the embedded
// payload to the internal disk (KPSC slot 0) as a KZBOOT01 boot
// image, then offers to reboot. Firmware boots the internal disk
// first, so the next boot runs the payload.
//
// Screens: Welcome -> Confirm -> Installing (progress bar) -> Done,
// or an error screen if a disk step fails. Buttons are clickable;
// Enter activates the primary button and Esc goes back from the
// confirm screen. Redraws are paced by the display 0 vsync IRQ.
#include <stdint.h>
#include "mouse_payload.h"

#define MOUSE ((volatile uint32_t *)0x300000000ULL)
#define KEYBOARD ((volatile uint32_t *)0x300001000ULL)
#define IRQ ((volatile uint32_t *)0x300003000ULL)
#define PRESENT ((volatile uint32_t *)0x300004000ULL)
#define GPU ((volatile uint32_t *)0x300005000ULL)
#define SYSTEM ((volatile uint32_t *)0x300008000ULL)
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

static int kpsc_write(uint64_t lba, const uint8_t *dma) {
    KPSC[0x10 / 4] = 0; // DISK_SELECT: internal disk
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
    KPSC[0x10 / 4] = 0;
    KPSC[0x14 / 4] = 3; // COMMAND: FLUSH
    while (KPSC[0x08 / 4] == 1) {
    }
    int ok = KPSC[0x08 / 4] == 2;
    KPSC[0x48 / 4] = 1;
    return ok;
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
    // space . , : ( ) / - > _ ! % + <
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

// ------------------------------------------------------------------
// Wizard state and layout.
// ------------------------------------------------------------------

enum Screen { WELCOME, CONFIRM, INSTALLING, DONE, ERROR };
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
    if (screen == WELCOME || screen == CONFIRM) {
        const char *step = screen == WELCOME ? "STEP 1/2" : "STEP 2/2";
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
            "EMBEDDED PROGRAM TO THE",
            "INTERNAL DISK.",
            "",
            "PRESS NEXT TO CONTINUE.",
        };
        draw_lines(body_x, body_y, lines, 7, COL_TEXT);
        add_button("NEXT >", ACT_NEXT, 1);
        break;
    }
    case CONFIRM: {
        char payload_line[48];
        char *end = append_text(payload_line, "PAYLOAD: ");
        end = append_number(end, sizeof(payload));
        append_text(end, " BYTES");
        const char *lines[] = {
            "READY TO INSTALL.",
            "",
            "TARGET: INTERNAL DISK (SLOT 0)",
            payload_line,
            "",
            "WARNING: THE EXISTING BOOT",
            "PROGRAM ON THE INTERNAL DISK",
            "WILL BE REPLACED.",
        };
        draw_lines(body_x, body_y, lines, 8, COL_TEXT);
        add_button("INSTALL", ACT_INSTALL, 1);
        add_button("< BACK", ACT_BACK, 0);
        break;
    }
    case INSTALLING: {
        static const char *const lines[] = {
            "INSTALLING...",
            "",
            "WRITING TO THE INTERNAL DISK.",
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
        static const char *const lines[] = {
            "INSTALLATION COMPLETE.",
            "",
            "THE INTERNAL DISK WILL BOOT",
            "ON THE NEXT RESTART.",
            "",
            "PRESS REBOOT TO CONTINUE.",
        };
        draw_lines(body_x, body_y, lines, 6, COL_TEXT);
        add_button("REBOOT", ACT_REBOOT, 1);
        break;
    }
    case ERROR: {
        static const char *const lines[] = {
            "INSTALLATION FAILED.",
            "",
            "THE INTERNAL DISK COULD NOT",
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

static void run_install(void) {
    screen = INSTALLING;
    uint64_t sectors = (sizeof(payload) + 511) / 512;
    progress_total = (int)sectors + 2; // boot record + payload + flush
    progress_done = 0;
    draw();

    for (int i = 0; i < 512; i++)
        sector[i] = 0;
    const char *magic = "KZBOOT01";
    for (int i = 0; i < 8; i++)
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
    draw();

    int prev_buttons = 0;
    int prev_enter = 0;
    int prev_esc = 0;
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
        if (esc_pressed && screen == CONFIRM)
            action = ACT_BACK;

        switch (action) {
        case ACT_NEXT:
            screen = CONFIRM;
            break;
        case ACT_BACK:
            screen = WELCOME;
            break;
        case ACT_INSTALL:
            run_install();
            // Refresh edge state so input held during the install
            // does not immediately trigger the next screen.
            prev_buttons = (int)MOUSE[2];
            prev_enter = key_down(40);
            prev_esc = key_down(41);
            break;
        case ACT_REBOOT:
            SYSTEM[0] = 1;
            for (;;)
                __asm__ volatile("wfi");
        case ACT_NONE:
            break;
        }

        if (action != ACT_NONE || moved || (int)GPU[7] != drawn_w ||
            (int)GPU[8] != drawn_h) {
            draw();
            drawn_w = screen_w;
            drawn_h = screen_h;
        }
    }
}
