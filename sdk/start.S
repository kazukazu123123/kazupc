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
 # Stack at the top of installed RAM: scan the bus records for
 # Metrics (class 7, auto-assigned BAR); offset 8 reports RAM
 # bytes as a u64. Missing/zero falls back to 128 MiB. Only the
 # bus configuration window itself has a fixed address.
 li t0, 0x300009000
 lw t1, 8(t0)
 addi t2, t0, 32
 li sp, 0x08000000
1:
 beqz t1, 3f
 lw t3, 4(t2)
 li t4, 7
 beq t3, t4, 2f
 addi t2, t2, 144
 addi t1, t1, -1
 j 1b
2:
 lw t3, 16(t2)
 lw t4, 20(t2)
 slli t3, t3, 32
 srli t3, t3, 32
 slli t4, t4, 32
 or t3, t3, t4
 ld t5, 8(t3)
 beqz t5, 3f
 mv sp, t5
3:
 andi sp, sp, -16
 call main
1: wfi
 j 1b
.section .data
.global boot_slot
boot_slot:
 .quad 0
