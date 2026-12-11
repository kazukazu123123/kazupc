// 60 fps animation test guest: a white bar sweeping across the
// screen, paced by the display 0 vsync IRQ (bit 3).
#include <stdint.h>

#define VRAM ((volatile uint32_t *)0x200000000ULL)
#define IRQ ((volatile uint32_t *)0x300003000ULL)
#define PRESENT ((volatile uint32_t *)0x300004000ULL)
#define WIDTH 640
#define HEIGHT 480

static void bar(int x, uint32_t color) {
    for (int y = 0; y < HEIGHT; y++)
        for (int dx = 0; dx < 8; dx++)
            VRAM[y * WIDTH + x + dx] = color;
}

int main(void) {
    __asm__ volatile("csrw mie, %0" ::"r"(1ULL << 11)); // MEIE
    int old_x = 0;
    for (uint64_t frame = 0;; frame++) {
        while ((IRQ[0] & 8) == 0) {
            // Ack input bits so MEI deasserts and wfi actually
            // sleeps; a pending mouse bit would spin this loop.
            IRQ[1] = IRQ[0] & ~8u;
            __asm__ volatile("wfi");
        }
        IRQ[1] = IRQ[0]; // acknowledge vsync (and any input bits)
        bar(old_x, 0);
        int x = (int)((frame * 4) % (WIDTH - 8));
        bar(x, 0xffffffff);
        old_x = x;
        PRESENT[0] = 1;
    }
}
