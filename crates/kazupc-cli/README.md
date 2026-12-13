# kazupc-cli

Headless KazuPC frontend. Runs the machine with no window and no
host audio device, and serves it over TCP: display frames and
48 kHz audio stream to one connected client, which sends back
keyboard/mouse input and machine commands. The guest keeps
running between clients, so this suits a headless server where a
browser or native client attaches on demand.

```sh
cargo run --release -p kazupc-cli -- --disk doom.kvd
python3 crates/kazupc-cli/client.py --frame frame.ppm --wav audio.wav
```

Machine defaults come from `kazupc-machine.toml` in the working
directory (same file as the GUI; it is read if present, never
created), or `--config PATH`. Options override the file:
`--bind`, `--port` (default `127.0.0.1:6080`), `--disk` (repeatable,
fills the lowest empty slot), `--cores`, `--speed` (per-hart IPS,
0 = unlimited), `--ram-mb`, `--displays`, `--width`, `--height`,
`--refresh`, `--fps` (frame send cap, default 60), `--nvram`.

There is no authentication and the client fully controls the
guest, so keep the loopback default unless the network is
trusted (tunnel it over SSH/VPN for remote use).

## Protocol

Binary, little-endian. Every message is framed as
`[type: u8][payload_len: u32][payload]`; payloads over 64 MiB are
rejected. One client at a time: a second connection gets an
`ERROR` and is closed. Slow clients drop frames/audio rather
than stall emulation (frame diffs are computed against the last
frame actually sent, so the picture always converges).

### Server -> client

| Type | Name | Payload |
|---|---|---|
| `0x01` | HELLO | `version u16` (=1), `display_count u8`, `reserved u8`, `audio_rate u32` (48000), `audio_channels u8` (2), `audio_bits u8` (16), then per display: `id u32`, `width u32`, `height u32`, `refresh u32` (initial mode; FRAME carries the live mode) |
| `0x02` | FRAME | `display_id u32`, `generation u64`, `width u32`, `height u32`, `format u8` (0 = BGRA8888), `encoding u8`, then frame data (below) |
| `0x03` | AUDIO | `frames u32`, then interleaved s16 LE stereo samples at 48 kHz. Sent only while the guest audio device is running and the machine is running; the server consumes the guest ring at wall-clock 48 kHz, so underruns/silence behave as on a real output |
| `0x04` | STATUS | `state u8` (0 stopped, 1 running, 2 paused), `speed_ips u64` (per hart, 0 = unlimited), `total_ips u64`, `total_steps u64`, `audio_running u8`. Sent on connect, on change, and once per second |
| `0x05` | ERROR | UTF-8 message |
| `0x06` | PONG | echo of the PING payload |

FRAME encodings: `0` full — `width*height*4` BGRA bytes.
`1` row diff — `row_count u32`, then per changed row
`y u32` + `width*4` BGRA bytes, applied over the previous frame
of the same display and size. The server picks whichever is
smaller and always sends full after a mode change, so a client
only needs the last reconstructed frame per display.

### Client -> server

| Type | Name | Payload |
|---|---|---|
| `0x81` | KEY | `code u8` (USB HID usage), `down u8` |
| `0x82` | MOUSE_POS | `x i32`, `y i32`, `display i32` (guest pixels, absolute mode) |
| `0x83` | MOUSE_BUTTON | `bit u8` (0 left, 1 right), `down u8` |
| `0x84` | MOUSE_WHEEL | `delta i32` |
| `0x85` | MOUSE_MOTION | `dx i32`, `dy i32` (relative mode; needs capture) |
| `0x86` | MOUSE_CAPTURE | `on u8` (only takes effect when the guest selected relative mode) |
| `0x87` | RESET | empty; warm reset and restart |
| `0x88` | SPEED | `ips u64` per hart, 0 = unlimited |
| `0x89` | RUN | `on u8`; 0 pauses, 1 resumes (or starts a stopped machine) |
| `0x8a` | PING | any payload, echoed as PONG |
| `0x8b` | REQUEST_FRAME | empty (all displays) or `display_id u32`; force-sends current frame(s), bypassing the fps cap |

Key codes are USB HID usages, the same mapping the GUI uses:
A-Z = 4-29, 1-0 = 30-39, Enter 40, Esc 41, Backspace 42, Tab 43,
Space 44, F1-F12 = 58-69, arrows Right/Left/Down/Up = 79-82,
modifiers LeftCtrl/Shift/Alt/Super = 224-227, right side 228-231.

On disconnect the server releases all keys/buttons. A
guest-initiated reset or shutdown is reflected in STATUS, and a
fresh frame is pushed so the client resyncs.

`client.py` in this directory is a reference client: it prints
HELLO/STATUS, saves frames as PPM, records audio to WAV, and
forwards typed commands (`key 40 1`, `mouse 320 240`,
`button 0 1`, `reset`, `speed 0`, ...).
