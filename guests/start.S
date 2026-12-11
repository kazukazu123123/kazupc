.section .text.start
.global _start
_start:
 # Clear BSS: a warm reset preserves RAM, so zero-initialized
 # state from a previous run must not leak into this one.
 la t0, __bss_start
 la t1, __bss_end
1:
 bgeu t0, t1, 2f
 sd zero, 0(t0)
 addi t0, t0, 8
 j 1b
2:
 # a0 carries the boot slot number from the firmware; keep it for
 # programs that care (the installer excludes its own boot disk).
 la t1, boot_slot
 sd a0, 0(t1)
 # Stack at the top of installed RAM: Metrics (0x300006000)
 # offset 8 reports RAM bytes as a u64. Zero falls back to 128 MiB.
 li t0, 0x300006000
 ld sp, 8(t0)
 bnez sp, 1f
 li sp, 0x08000000
1:
 andi sp, sp, -16
 call main
1: wfi
 j 1b
.section .data
.global boot_slot
boot_slot:
 .quad 0
