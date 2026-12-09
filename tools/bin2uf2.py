#!/usr/bin/env python3
"""Convert a flat RP2040 flash image (starting at 0x10000000) to UF2.

Usage: bin2uf2.py <input.bin> <output.uf2>
"""
import struct
import sys

UF2_MAGIC0 = 0x0A324655
UF2_MAGIC1 = 0x9E5D5157
UF2_MAGIC_END = 0x0AB16F30
FLAG_FAMILY_ID = 0x00002000
RP2040_FAMILY = 0xE48BFF56
BASE = 0x10000000
PAYLOAD = 256


def main() -> None:
    src, dst = sys.argv[1], sys.argv[2]
    data = open(src, "rb").read()
    if len(data) % PAYLOAD:
        data += b"\x00" * (PAYLOAD - len(data) % PAYLOAD)
    n = len(data) // PAYLOAD
    out = bytearray()
    for i in range(n):
        chunk = data[i * PAYLOAD:(i + 1) * PAYLOAD]
        hdr = struct.pack(
            "<IIIIIIII", UF2_MAGIC0, UF2_MAGIC1, FLAG_FAMILY_ID,
            BASE + i * PAYLOAD, PAYLOAD, i, n, RP2040_FAMILY,
        )
        block = hdr + chunk + b"\x00" * (476 - PAYLOAD) + struct.pack("<I", UF2_MAGIC_END)
        assert len(block) == 512
        out += block
    open(dst, "wb").write(out)
    print(f"{dst}: {n} blocks, {len(data)} bytes")


if __name__ == "__main__":
    main()
