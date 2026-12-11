// Minimal KazuPC guest: fill the screen dark blue, draw a white
// square that follows the mouse, and present every vsync.
#include "../kazupc_hal.h"

int main(void) {
    // Enable the external interrupt so wfi wakes on vsync/input.
    __asm__ volatile("csrw mie, %0" ::"r"(1ULL << 11));
    int old_x = -1, old_y = -1;
    for (;;) {
        while ((kazupc_pending() & (1u << KAZUPC_IRQ_VSYNC_BASE)) == 0) {
            kazupc_ack_mask(kazupc_pending() &
                            ~(1u << KAZUPC_IRQ_VSYNC_BASE));
            kazupc_idle();
        }
        kazupc_ack();
        kazupc_display d = kazupc_display_get();
        if (old_x < 0) {
            for (int y = 0; y < d.height; y++)
                for (int x = 0; x < d.width; x++)
                    kazupc_pixel(&d, x, y, 0x00002060);
        } else {
            for (int dy = 0; dy < 8; dy++)
                for (int dx = 0; dx < 8; dx++)
                    kazupc_pixel(&d, old_x + dx, old_y + dy, 0x00002060);
        }
        int x = kazupc_mouse_x();
        int y = kazupc_mouse_y();
        if (x > d.width - 8)
            x = d.width - 8;
        if (y > d.height - 8)
            y = d.height - 8;
        if (x < 0)
            x = 0;
        if (y < 0)
            y = 0;
        uint32_t color = kazupc_mouse_buttons() ? 0x00ff0000 : 0x00ffffff;
        for (int dy = 0; dy < 8; dy++)
            for (int dx = 0; dx < 8; dx++)
                kazupc_pixel(&d, x + dx, y + dy, color);
        old_x = x;
        old_y = y;
        kazupc_present();
    }
}
