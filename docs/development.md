# Development

```sh
cargo fmt --all
cargo test --workspace --release
```

Use a separate --target-dir if Windows locks the running executable. Root tests cover lifecycle, RAM, displays, GPU registers, input IRQ, timer, NVRAM, present, reset and basic secondary execution. The release workspace suite contains 24 tests, including twelve widget state and input tests in tests/widgets.rs. The host release suite passes with RUSTFLAGS="-D warnings". GUI and performance unverified. Add Alpha Blit, overlapping BitBlt, guest SMP startup, IPI/timer and concurrent atomic tests. See AGENTS.md for conventions.


Mouse mode/reset and guest instruction read-to-clear tests bring the workspace total to 26 tests.

CPU backdrop blur was removed; one RGB dimming test replaces the two blur tests. Current total: 25 tests.

GPU ARGB rectangle blending test replaces the CPU dimming test; total remains 25.

Animation easing/reversal and popup anchoring tests bring the total to 27.

After editing `devices.toml`, run `cargo xtask gen-hal` to regenerate the Rust device map, `include/kazupc_hal.h` and `sdk/kazupc_hal.h`; the `hal_header` test fails while they are stale.

Enable the bundled git hooks once per clone so the same check also runs on every commit:

```sh
git config core.hooksPath .githooks
```

The `pre-commit` hook runs `cargo xtask gen-hal --check` and rejects the commit while the generated files are stale; run `cargo xtask gen-hal`, stage the regenerated files, and commit again. Git for Windows executes the hook with its bundled `sh`, so no extra shell setup is needed on Windows.
