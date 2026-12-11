# Extract a raw guest binary from a linked ELF by copying each PT_LOAD
# segment's file bytes to its virtual address. zig objcopy -O binary
# drops the first segment when a later segment starts at a nonzero
# address, so guests are extracted this way instead.
import struct
import sys

data = open(sys.argv[1], "rb").read()
e_phoff = struct.unpack_from("<Q", data, 32)[0]
e_phentsize, e_phnum = struct.unpack_from("<HH", data, 54)
out = bytearray()
for i in range(e_phnum):
    off = e_phoff + i * e_phentsize
    p_type = struct.unpack_from("<I", data, off)[0]
    if p_type != 1:
        continue
    p_offset, p_vaddr, _p_paddr, p_filesz = struct.unpack_from("<QQQQ", data, off + 8)
    end = p_vaddr + p_filesz
    if end > len(out):
        out.extend(b"\0" * (end - len(out)))
    out[p_vaddr:end] = data[p_offset : p_offset + p_filesz]
open(sys.argv[2], "wb").write(out)
print(f"{sys.argv[2]}: {len(out)} bytes")
