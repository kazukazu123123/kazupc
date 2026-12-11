# Graphics

Desktop framebuffer, little-endian XRGB8888. The host config width/height set the initial mode (640 x 480 by default); the guest can change the resolution at runtime through the present mode registers (below). VRAM is allocated for the maximum mode, 3840 x 2160, regardless of the initial mode, and the active mode defines the stride. Present is a scanout flip queue like real hardware: writing a present command snapshots VRAM into a pending frame, which becomes the scanned-out front buffer at the next vsync (vblank), just before the vsync IRQ is raised. The latest present before vblank wins; earlier queued frames are dropped. This adds up to one refresh interval of latency. Reading offset 0 returns the flip counter, which increments only when a queued frame or cursor update actually scans out.

GPU aligned u32 registers (hex offsets): 00/04 destination x/y, 08/0C width/height, 10 color, 14 command, 18 state (drawing requires 3), 1C/20 display width/height, 24 pitch, 28 format (1), 2C/30 VRAM low/high, 34/38 source parameters. Display information is read-only.

Commands: 1 rectangle fill, 2 legacy 5x7 character (width holds code), 3 Alpha Blit, 4 BitBlt. Alpha Blit reads tightly packed Alpha8 mask at source low/high, blends RGB, clips signed destination to screen; maximum 4096 per dimension and 1 MiB total. BitBlt uses source x/y and overlap-safe row copies. Commands are synchronous. Serialize register sequences across harts.

The KazuPC GPU and firmware text path build successfully. Focused Alpha Blit and BitBlt tests and GUI verification remain pending. Arbitrary clipping regions, async queues and incremental scrolling are not implemented.


GPU color register (offset 16) uses straight ARGB8888 for rectangle, glyph and Alpha8 mask commands. Alpha 0 skips drawing, alpha 255 is opaque; mask coverage multiplies color alpha. VRAM remains XRGB8888. Rectangle blending clips to the display and uses a fast opaque fill path.

Present MMIO (aligned u32 registers): command 1 at offset 0 queues a full-VRAM frame; command 2 queues a frame updated by a clipped rectangle from registers x/y/w/h at offsets 4/8/12/16, starting from the queued frame if one exists, otherwise from the scanned-out frame. Writing 0 is a no-op; other values are BadAccess. The guest may redraw VRAM as soon as present returns; the queued snapshot is unaffected. Setup submits the union of UI damage and old/new cursor bounds. Host frame callbacks and window uploads still use full frames.

Present cursor plane: signed X/Y at 20/24, visibility at 28, 16x24 ARGB pixels at 32..1567. Alpha zero is transparent; nonzero is opaque. Cursor writes take effect at the next flip, at vblank rate, and the cursor is composited into captured frames without modifying VRAM.

Present mode registers (u32, aligned): offset 1568 mode width, 1572 mode height, 1576 apply. Reading 1568/1572 returns the current mode. To change resolution, write the new width and height, then write 1 to 1576. Valid modes are 64..=3840 wide and 64..=2160 high; applying an invalid mode is ignored and the current mode stays. A successful apply takes effect immediately (not at the next flip): it clears the front buffer and any queued frame, bumps the flip counter, and the GPU width/height/pitch registers, present copies, cursor compositing and host frame size all follow the new mode. The host window resizes to the new frame size. Present MMIO size is 1580 bytes.
