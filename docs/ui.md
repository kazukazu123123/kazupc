# Firmware UI widgets

The kccioi-ui crate is a no_std, allocation-free UI library. Rect provides shared geometry and hit testing; theme provides shared colors. Widget drawing uses Ui and the GPU. `Ui::text_fit_clipped` takes the vertical clip as a `top..bottom` range with an exclusive bottom edge. State and input handling can be tested without accessing MMIO.

| Widget | Behavior |
|---|---|
| Button | Hover and focus rendering; mouse press or focused Enter activates |
| ComboBox | Borrowed options, popup, keyboard selection, Escape cancellation |
| CheckBox | Boolean state; mouse press, Enter, Space or horizontal arrows |
| Sidebar | Borrowed labels, shared row geometry, selection and hover drawing |
| ListBox | Visible rows, selection, keyboard navigation and wheel scrolling |
| ScrollBar | Vertical thumb geometry, wheel and track page movement |
| TextBox | Fixed-capacity ASCII buffer, insertion, caret movement, Backspace and Delete |
| ProgressBar | Bounded proportional fill; zero maximum displays empty |

Setup uses Button, ComboBox, CheckBox, ScrollBar and Sidebar, with a vertical Ui offset for scrolling the content area under a fixed sidebar and button row. Alert uses the shared Button. Other widgets are available for future screens. Focus provides ordered traversal and skips controls absent from the active order. Screen code owns popup layering. ComboBox flips above the field when needed and clamps to its viewport; oversized option lists are clipped and do not yet scroll. ScrollBar supports thumb dragging outside the track until release. TextBox supports Shift letters and digits (US layout), Shift+Left/Right selection, Ctrl+A, replacement and deletion of selected text. Mouse caret placement, clipboard and full keyboard layout mapping are not implemented.

Tests in tests/widgets.rs exercise input transitions, hit boundaries, cancellation, scrolling and capacity limits. Rendering and live GUI behavior still require manual verification.

ConfirmDialog provides a modal confirmation overlay with Cancel as the initial focus. The caller owns modal event routing and handles DialogResult.

The effects module draws a single ARGB rectangle (0x33000000) for 20 percent modal dimming. No guest per-pixel loop or blur is used.

ComboBox popup opens and closes with a 150 ms fixed-point smoothstep animation, anchored to the field. GPU rectangles and vertically clipped Alpha8 glyph rows render each frame. Input waits on a timer only during animation; hidden rows cannot be selected by mouse.

Setup uses a dirty rectangle covering previous and current popup bounds and changed controls. Rectangle and glyph drawing are clipped to that region; page changes and modal transitions still redraw the full scene. Present still transfers the full framebuffer.
