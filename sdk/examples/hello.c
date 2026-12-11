// Minimal KazuPC guest with the high-level SDK: dark blue
// screen, a square that follows the mouse (red while a button
// is held), presented every vsync.
#include "../kazupc.h"

int main(void) {
    kazupc_init();
    for (;;) {
        kazupc_clear(KAZUPC_DARK_BLUE);
        kazupc_text(16, 16, KAZUPC_WHITE, "HELLO KAZUPC");
        kazupc_rect(kazupc_mouse_x() - 4, kazupc_mouse_y() - 4, 8, 8,
                    kazupc_mouse_buttons() ? KAZUPC_RED : KAZUPC_WHITE);
        kazupc_present();
        kazupc_wait_vsync();
    }
}
