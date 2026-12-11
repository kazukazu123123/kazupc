// Mouse test guest: draws a 4x4 square at the mouse position
// (white, red while a button is held), paced by the display 0
// vsync IRQ (bit 3) so a high-polling-rate mouse cannot make it
// present thousands of frames per second. Present is required
// after drawing: VRAM writes alone never reach the screen. The
// current resolution is read from the GPU registers every frame,
// so the guest follows host config and runtime mode changes.
#include <stdint.h>

#define VRAM ((volatile uint32_t *)0x200000000ULL)
#define MOUSE ((volatile uint32_t *)0x300000000ULL)
#define IRQ ((volatile uint32_t *)0x300003000ULL)
#define PRESENT ((volatile uint32_t *)0x300004000ULL)
#define GPU ((volatile uint32_t *)0x300005000ULL)

static void square(int x, int y, int width, uint32_t color) {
    for (int dy = 0; dy < 4; dy++)
        for (int dx = 0; dx < 4; dx++)
            VRAM[(y + dy) * width + x + dx] = color;
}

int main(void) {
    // Enable the external interrupt so wfi wakes on vsync/input.
    __asm__ volatile("csrw mie, %0" ::"r"(1ULL << 11));
    int old_x = 0, old_y = 0;
    for (;;) {
        while ((IRQ[0] & 8) == 0) {
            // Ack input bits so MEI deasserts and wfi actually
            // sleeps; a pending mouse bit would spin this loop.
            IRQ[1] = IRQ[0] & ~8u;
            __asm__ volatile("wfi");
        }
        IRQ[1] = IRQ[0]; // acknowledge vsync and input bits
        int width = (int)GPU[7];  // offset 28: display width
        int height = (int)GPU[8]; // offset 32: display height
        // Clear the old square only if it is still in bounds; the
        // mode may have shrunk since it was drawn.
        if (old_x + 4 <= width && old_y + 4 <= height)
            square(old_x, old_y, width, 0);
        // MOUSE[4] is the display the pointer is over; this guest
        // draws on display 0 only, so hide the square elsewhere.
        if (MOUSE[4] != 0) {
            PRESENT[0] = 1;
            continue;
        }
        int x = (int)MOUSE[0];
        int y = (int)MOUSE[1];
        uint32_t buttons = MOUSE[2];
        if (x > width - 4)
            x = width - 4;
        if (y > height - 4)
            y = height - 4;
        if (x < 0)
            x = 0;
        if (y < 0)
            y = 0;
        square(x, y, width, buttons ? 0x00ff0000 : 0xffffffff);
        old_x = x;
        old_y = y;
        PRESENT[0] = 1; // copy VRAM to the front buffer
    }
}
