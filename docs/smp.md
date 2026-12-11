# SMP

1–64 harts, independent native threads for secondary harts, shared RAM/ROM/MMIO. Hart 0 boots; others park. Host API: core_count, core_state, start_core, park_core, hart_metrics, machine_metrics.

Controller size 0x1000, class 10, BAR auto-assigned. u32 version at 0, count at 4. Core records at 0x20 + hart_id * 0x10: state at 0, entry low/high at 4/8, command at 12 (1 start, 2 park). States 0 Parked, 1 Running, 2 Paused, 3 Halted, 4 Waiting. Hart 0 cannot be started/parked through MMIO. Guest initializes secondary stack. All registers are u32, naturally aligned; other widths or unaligned accesses fault.

Park is a request, not an instant transition: the MMIO write returns immediately (so self-park and mutual park cannot deadlock), and the state register keeps reporting Running until the hart's current execution batch has finished, then reports Parked. A parked hart executes no further instructions. Starting a hart whose park is still in flight faults; poll the state until it reads Parked first. The host `park_core` API waits for completion. Pause likewise waits for the current batch; reset and shutdown park every secondary hart and join their threads on drop.

Local IRQ records at 0x800 + hart_id * 0x20: u32 IPI level at 0, pending at 4 (MSIP bit 3, MTIP bit 7); u64 elapsed microseconds at 8, compare at 16 (default UINT64_MAX). WFI waits with notifications and 1 ms timeout checks. Hart 0 retains original timer/input IRQ path.

## CPU speed limit

CPU Speed is a **per-hart** limit in instructions per second, set by `[machine] speed`, `--speed N`, or Machine > CPU Speed per Hart. The same value applies to every hart, but each hart is throttled independently: 10 MIPS with 4 harts allows 10 MIPS per hart and up to 40 MIPS in total. Zero means unlimited on all harts. There is no total-machine limit, no shared budget, and no redistribution from idle harts. Existing config values therefore now also limit secondary harts, which were previously unthrottled.

Each hart runs a token bucket with a 10 ms burst capacity, so WFI, pause, park, and reset cannot accumulate an unbounded burst; runtime speed changes clamp the bucket to the new rate. While throttled, harts sleep in slices of at most 1 ms (secondary) or 10 ms (hart 0, waking early on input), keeping park/pause/shutdown and interrupt latency bounded. A pending interrupt may run a small batch on token debt, repaid by later batches, so the long-term average still respects the limit.

## Performance metrics

`hart_metrics(id)` and `machine_metrics()` report, per hart: state, cumulative executed instructions since start/reset, IPS/MIPS over the interval since the previous snapshot, guest busy percent, WFI wait percent, speed-limit wait percent, and the applied per-hart limit. The machine snapshot samples all harts at one instant; total IPS is the summed instruction delta over that interval, alongside average busy percent and running/waiting/stopped hart counts.

Busy percent counts time the guest was runnable: executing plus waiting only because of the speed limit, so a continuously runnable guest stays near 100% even at a low limit. WFI and throttle percents are shares of the same wall-clock interval; throttle is already included in busy. These are guest-side figures, not host thread CPU usage. Counters reset on start and reset. The status bar shows total MIPS and the per-hart limit; CPU State lists every hart.

## Atomics and coherence

AMO operations and page-table A/D updates are host compare-exchange operations on the RAM cells, atomic against plain stores from other harts and DMA. LR/SC use the address space's exclusive monitor with an 8-byte reservation granule: any store to the granule (guest, DMA, or host) breaks the reservation, and SC re-checks it under a value CAS. AMO/LR/SC to non-RAM addresses access-fault. `fence` is a full host fence; `fence.i` bumps a shared generation so sibling harts invalidate decoded blocks before their next run slice. Residual: a same-value plain store racing the final SC CAS can still let that SC succeed (the rsemu monitor residual); value-changing stores are always observed. Dedicated guest SMP scheduling remains the guest's responsibility.
