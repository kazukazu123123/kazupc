# SMP

1–64 harts, independent native threads for secondary harts, shared RAM/ROM/MMIO. Hart 0 boots; others park. Host API: core_count, core_state, start_core, park_core.

Controller base 0x30001A000, size 0x1000, class 10. u32 version at 0, count at 4. Core records at 0x20 + hart_id * 0x10: state at 0, entry low/high at 4/8, command at 12 (1 start, 2 park). States 0 Parked, 1 Running, 2 Paused, 3 Halted, 4 Waiting. Hart 0 cannot be started/parked through MMIO. Guest initializes secondary stack.

Local IRQ records at 0x800 + hart_id * 0x20: u32 IPI level at 0, pending at 4 (MSIP bit 3, MTIP bit 7); u64 elapsed microseconds at 8, compare at 16 (default UINT64_MAX). WFI waits with notifications and 1 ms timeout checks. Hart 0 retains original timer/input IRQ path.

Dedicated guest startup, interrupt delivery, WFI wakeup, AMO/LR-SC contention and lifecycle race tests remain necessary. Exit-mask policy may intercept traps. Guest SMP scheduling, secondary throttling and per-core metrics are not implemented.

