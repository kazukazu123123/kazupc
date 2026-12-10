# Agent instructions

- Read docs/README.md and relevant hardware documentation before editing.
- Use Rust 2024 and existing workspace boundaries. Never create mod.rs; use module.rs and module/.
- Put all tests in root tests/, split by functionality, and register them in the host Cargo manifest.
- Do not add legacy compatibility or migration layers unless requested.
- Keep firmware no_std and avoid writable globals without startup initialization.
- Keep UI conventional and functional. Preserve unrelated user changes.
- Update English Markdown docs when interfaces change. Specify MMIO widths, alignment, reset and errors.
- Avoid holding core-control locks during guest execution. Verify concurrency and shutdown.
- Run cargo fmt --all and cargo test --workspace --release. Add focused tests. Report failures and unverified behavior.
- Firmware builds automatically; do not restore manual ROM generation or require llvm-objcopy for firmware.
- Keep third-party notices current; verify font redistribution terms. Do not commit local fonts, NVRAM or build output.


- Use KazuPC as the product-name prefix in public hardware names (KazuPC Bus, KazuPC CPU, KazuPC GPU, KazuPC Storage Controller). Use concise functional Rust type names within the kazupc crate. Keep KCCIOI as the firmware name.

Use the full kazupc_hal crate name; do not alias it as h or hal.

Prefer GPU drawing commands over guest per-pixel loops for UI effects and animations. Commit coherent, tested changes at reasonable feature or fix boundaries; avoid unrelated changes and generated local artifacts. Do not push unless requested.
