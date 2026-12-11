# Firmware

KCCIOI is no_std Rust linked at 0x100000000. Host build.rs compiles it and embeds ROM. Startup sets stack, calls boot, jumps to zero on normal handoff. Before handing off to a guest or disk boot entry, firmware clears VRAM to black and presents it, so splash and setup pixels never leak into the booted program. General BSS initialization is not guaranteed.

F2 setup: boot delay 2–5 seconds and logo are persisted. Processor, core count, RAM and device count are informational. No demonstration rows are included. Setup uses a flat gray sidebar with Main (boot settings) and System (read-only hardware information). Tab moves focus, arrows change selection or values, and Enter activates the focused control. Boot delay uses a ComboBox: Enter opens it, Up/Down highlight options, Enter commits, and Escape cancels. Boot logo uses a CheckBox. Mouse presses activate controls immediately. Mouse controls activate on press. Save and discard remain fixed. The current pages fit without scrolling.

The original KazuPC bitmap font covers all 95 printable ASCII characters, including distinct lowercase and uppercase glyphs. tools/generate_firmware_font.py generates proportional 14 and 32 pixel atlases from hand-authored bit patterns using only the Python standard library. No external font or Pillow is required. Firmware text uses the GPU Alpha8 blit path. Hardware cursor overlays the captured display without modifying VRAM. The setup redraws on page, focus, value or hovered-control changes. Incremental scrolling is not implemented.


Interactive setup controls and alert buttons highlight on pointer hover. Setup redraws when the hovered control changes, not on every pointer movement.

Font atlases rasterize connected design-grid strokes at target resolution instead of replicating pixels. Normal strokes are one pixel wide; heading strokes are two pixels wide. CheckBox draws a centered geometric X independent of font metrics.

Setup uses the shared Focus traversal helper and a viewport-aware ComboBox popup. TextBox and ScrollBar support keyboard selection and thumb dragging respectively for future screens.

Setup compares current settings with their original values. Escape or Discard opens a modal confirmation only when values differ. Cancel retains edits; Discard changes reboots without saving. Setting rows no longer draw a full-width focus background.

The unsaved-settings confirmation uses a dimmed backdrop without blur; dialog and cursor remain sharp.
