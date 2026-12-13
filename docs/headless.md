# Headless frontend (kazupc-cli)

`crates/kazupc-cli` is a headless frontend: it builds the same
machine as the desktop GUI (displays with present + GPU, mouse,
keyboard, timer, interrupt and system controllers, RTC, audio,
storage, metrics, NVRAM, KCCIOI firmware) but opens no window and
no host audio device. Instead it serves one TCP client at a time
(default `127.0.0.1:6080`): BGRA8888 frames (full or row-diff)
and 48 kHz s16 stereo audio stream to the client, which sends
keyboard/mouse input and reset/speed/pause commands back. The
guest keeps running between clients.

Audio uses the device's external-consumer mode
(`Audio::set_external_output`): the frontend pulls the guest ring
at wall-clock 48 kHz and forwards PCM, so no host output stream
is opened and guest-visible free-space/underrun/IRQ timing
follows the pull rate.

Machine defaults come from `kazupc-machine.toml` (read if
present, never created) or `--config`; `--disk`, `--cores`,
`--speed`, `--ram-mb`, `--displays`, `--width`, `--height`,
`--refresh`, `--fps`, `--nvram`, `--bind`, `--port` override it
(--displays resizes the [[display]] entry list; --width,
--height and --refresh apply to every entry). Unlike the GUI,
kazupc-cli does not watch the file: the display set is fixed at
startup, since the protocol HELLO describes it per connection.
There is no authentication; keep the loopback bind unless the
network is trusted.

The wire protocol and a reference Python client are documented in
`crates/kazupc-cli/README.md`.
