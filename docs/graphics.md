# Graphics

640 x 480 default desktop framebuffer, little-endian XRGB8888. Present nonzero u32 write at offset 0 copies back buffer to front; read returns counter. Not page flipping.

GPU aligned u32 registers (hex offsets): 00/04 destination x/y, 08/0C width/height, 10 color, 14 command, 18 state (drawing requires 3), 1C/20 display width/height, 24 pitch, 28 format (1), 2C/30 VRAM low/high, 34/38 source parameters. Display information is read-only.

Commands: 1 rectangle fill, 2 legacy 5x7 character (width holds code), 3 Alpha Blit, 4 BitBlt. Alpha Blit reads tightly packed Alpha8 mask at source low/high, blends RGB, clips signed destination to screen; maximum 4096 per dimension and 1 MiB total. BitBlt uses source x/y and overlap-safe row copies. Commands are synchronous. Serialize register sequences across harts.

The KazuPC GPU and firmware text path build successfully. Focused Alpha Blit and BitBlt tests and GUI verification remain pending. Arbitrary clipping regions, async queues and incremental scrolling are not implemented.


GPU color register (offset 16) uses straight ARGB8888 for rectangle, glyph and Alpha8 mask commands. Alpha 0 skips drawing, alpha 255 is opaque; mask coverage multiplies color alpha. VRAM remains XRGB8888. Rectangle blending clips to the display and uses a fast opaque fill path.

Present MMIO: command 1 at offset 0 copies full VRAM; command 2 copies a clipped rectangle from registers x/y/w/h at offsets 4/8/12/16. Setup submits the union of UI damage and old/new cursor bounds. Host frame callbacks and window uploads still use full frames.

Present cursor plane: signed X/Y at 20/24, visibility at 28, 16x24 ARGB pixels at 32..1567. Alpha zero is transparent; nonzero is opaque. Cursor is composited into captured frames without modifying VRAM.
