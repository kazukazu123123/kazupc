# kazucpu System Call ABI

The calling convention between a guest program and the emulator, defined by
kazucpu itself. These are **custom numbers**, unrelated to any OS's convention.

## How to call

Trigger a call with RISC-V's `ecall` instruction.

- **`a7` (x17)** ... system call number
- **`a0`-`a2` (x10-x12)** ... arguments
- **`a0`** ... return value (only when there is one)

```asm
li a7, 1        # set the number
li a0, 42       # set the argument
ecall           # make the call
```

## List

| a7 | Name | Arguments | Return | Description |
|---:|------|-----------|--------|-------------|
| 1 | `print_int` | a0 = value | - | Print a0 as a signed decimal, followed by a newline |
| 2 | `write` | a0 = fd<br>a1 = buffer address<br>a2 = length | a0 = number of bytes written | Output memory `[a1, a1+a2)` to fd. fd=1: standard output / fd=2: standard error |
| 4 | `putchar` | a0 = character code | - | Print the lower 8 bits of a0 as a single character |
| 5 | `exit` | a0 = exit code | (does not return) | Terminate the program |
| 6 | `read` | a0 = fd<br>a1 = buffer address<br>a2 = length | a0 = number of bytes read | Read into memory `[a1, a1+a2)` from fd. fd=0: standard input. Returns 0 on EOF |

Calling an undefined number prints a warning to standard error and is ignored (it does not halt).

## Notes

- `write` simply transfers the byte sequence as-is, so UTF-8 (including Japanese) can be output directly.
- crt/libc is not needed. Link with `-nostdlib` and make `main` the entry point.
  When `main` does `return`, its return value (a0) is used as the exit code and the program stops
  (you can terminate without explicitly calling `exit`).

## Build example

```sh
clang --target=riscv32 -march=rv32imc -mabi=ilp32 \
      -nostdlib -ffreestanding -e main \
      -I include -O1 -o program.elf program.c

cargo run -- program.elf
```

When calling from C, include [`include/kazucpu.h`](include/kazucpu.h).
