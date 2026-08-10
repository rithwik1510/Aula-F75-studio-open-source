"""Locate code references to diagnostic strings in a local PE executable.

This is a read-only research helper. It does not patch, launch, hook, or copy
the target binary. Capstone and pefile are intentionally external development
dependencies rather than product dependencies.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from pathlib import Path
import struct

import pefile
from capstone import Cs, CS_ARCH_X86, CS_MODE_32, CS_MODE_64
from capstone.x86 import X86_OP_IMM, X86_OP_MEM


DEFAULT_NEEDLES = (
    "SyncCfg: GetLED Err: read valid data, retry now.",
    "CDev3632::GetMatrix layer=%d",
    "CDev3632::SetMatrix layer=%d",
    "GetMacro failed",
    "CDev3632::AccessData param err",
    "ReadData: read err",
)


@dataclass(frozen=True)
class LocatedString:
    text: str
    encoding: str
    file_offset: int
    virtual_address: int


def locate_strings(pe: pefile.PE, data: bytes, needles: list[str]) -> list[LocatedString]:
    located: list[LocatedString] = []
    for needle in needles:
        for encoding in ("ascii", "utf-16le"):
            encoded = needle.encode(encoding)
            start = 0
            while (offset := data.find(encoded, start)) >= 0:
                rva = pe.get_rva_from_offset(offset)
                located.append(
                    LocatedString(
                        text=needle,
                        encoding=encoding,
                        file_offset=offset,
                        virtual_address=pe.OPTIONAL_HEADER.ImageBase + rva,
                    )
                )
                start = offset + len(encoded)
    return located


def executable_instructions(pe: pefile.PE):
    mode = CS_MODE_64 if pe.FILE_HEADER.Machine == 0x8664 else CS_MODE_32
    disassembler = Cs(CS_ARCH_X86, mode)
    disassembler.detail = True
    instructions = []
    for section in pe.sections:
        if not section.IMAGE_SCN_MEM_EXECUTE:
            continue
        address = pe.OPTIONAL_HEADER.ImageBase + section.VirtualAddress
        instructions.extend(disassembler.disasm(section.get_data(), address))
    return instructions


def disassembler_for(pe: pefile.PE) -> Cs:
    mode = CS_MODE_64 if pe.FILE_HEADER.Machine == 0x8664 else CS_MODE_32
    disassembler = Cs(CS_ARCH_X86, mode)
    disassembler.detail = True
    return disassembler


def references_target(instruction, targets: set[int]) -> bool:
    for operand in instruction.operands:
        if operand.type == X86_OP_IMM and operand.imm in targets:
            return True
        if operand.type == X86_OP_MEM and operand.mem.disp in targets:
            return True
    return False


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("executable", type=Path)
    parser.add_argument("--needle", action="append", dest="needles")
    parser.add_argument("--context", type=int, default=18)
    parser.add_argument(
        "--address",
        action="append",
        type=lambda value: int(value, 0),
        default=[],
        help="virtual address to disassemble from (repeatable)",
    )
    parser.add_argument("--instructions", type=int, default=180)
    parser.add_argument(
        "--pointer",
        action="append",
        type=lambda value: int(value, 0),
        default=[],
        help="find raw 32-bit pointers and print surrounding dwords",
    )
    args = parser.parse_args()

    data = args.executable.read_bytes()
    pe = pefile.PE(data=data, fast_load=False)
    needles = args.needles or list(DEFAULT_NEEDLES)
    strings = locate_strings(pe, data, needles)
    instructions = executable_instructions(pe)
    local_disassembler = disassembler_for(pe)
    index_by_address = {
        instruction.address: index for index, instruction in enumerate(instructions)
    }

    for address in args.address:
        offset = pe.get_offset_from_rva(address - pe.OPTIONAL_HEADER.ImageBase)
        print(f"\ndisassembly_start=0x{address:x} file=0x{offset:x}")
        for instruction in local_disassembler.disasm(
            data[offset : offset + 0x2000], address, count=args.instructions
        ):
            print(
                f"  0x{instruction.address:08x}: "
                f"{instruction.mnemonic:7} {instruction.op_str}"
            )

    for pointer in args.pointer:
        encoded = struct.pack("<I", pointer)
        start = 0
        while (offset := data.find(encoded, start)) >= 0:
            print(f"\npointer=0x{pointer:x} file=0x{offset:x}")
            window_start = max(0, offset - 0x80)
            window_end = min(len(data), offset + 0x84)
            for item_offset in range(window_start, window_end, 4):
                value = struct.unpack_from("<I", data, item_offset)[0]
                marker = "=>" if item_offset == offset else "  "
                try:
                    item_va = (
                        pe.OPTIONAL_HEADER.ImageBase
                        + pe.get_rva_from_offset(item_offset)
                    )
                except pefile.PEFormatError:
                    item_va = 0
                print(
                    f"  {marker} file+0x{item_offset:08x} "
                    f"va=0x{item_va:08x} value=0x{value:08x}"
                )
            start = offset + 4

    print(
        f"image_base=0x{pe.OPTIONAL_HEADER.ImageBase:x} "
        f"machine=0x{pe.FILE_HEADER.Machine:04x} "
        f"instructions={len(instructions)}"
    )
    for located in strings:
        print(
            f"\nstring={located.text!r} encoding={located.encoding} "
            f"file=0x{located.file_offset:x} va=0x{located.virtual_address:x}"
        )
        rva = located.virtual_address - pe.OPTIONAL_HEADER.ImageBase
        raw_references = []
        for value_kind, value in (("va", located.virtual_address), ("rva", rva)):
            encoded = struct.pack("<I", value)
            start = 0
            while (offset := data.find(encoded, start)) >= 0:
                raw_references.append((value_kind, offset))
                start = offset + len(encoded)
        if raw_references:
            print(
                "raw_refs="
                + ", ".join(
                    f"{kind}@file+0x{offset:x}" for kind, offset in raw_references
                )
            )
            for kind, raw_offset in raw_references:
                target_values = {located.virtual_address, rva}
                containing = []
                for delta in range(1, 16):
                    start_offset = raw_offset - delta
                    start_address = (
                        pe.OPTIONAL_HEADER.ImageBase
                        + pe.get_rva_from_offset(start_offset)
                    )
                    instruction = next(
                        local_disassembler.disasm(
                            data[start_offset : raw_offset + 16],
                            start_address,
                            count=1,
                        ),
                        None,
                    )
                    if instruction and references_target(instruction, target_values):
                        containing.append((start_offset, instruction))
                for start_offset, instruction in containing:
                    print(
                        f"  decoded_raw_ref={kind} file+0x{raw_offset:x} "
                        f"at 0x{instruction.address:x}: "
                        f"{instruction.mnemonic} {instruction.op_str}"
                    )
                    prologue_offset = data.rfind(
                        b"\x55\x8b\xec", max(0, start_offset - 0x4000), start_offset
                    )
                    if prologue_offset < 0:
                        continue
                    prologue_address = (
                        pe.OPTIONAL_HEADER.ImageBase
                        + pe.get_rva_from_offset(prologue_offset)
                    )
                    function_instructions = list(
                        local_disassembler.disasm(
                            data[prologue_offset : start_offset + 160],
                            prologue_address,
                        )
                    )
                    reference_index = next(
                        (
                            index
                            for index, candidate in enumerate(function_instructions)
                            if candidate.address == instruction.address
                        ),
                        None,
                    )
                    if reference_index is None:
                        continue
                    print(f"  nearest_prologue=0x{prologue_address:x}")
                    for candidate in function_instructions[
                        max(0, reference_index - args.context) :
                        reference_index + args.context + 1
                    ]:
                        marker = "=>" if candidate.address == instruction.address else "  "
                        print(
                            f"  {marker} 0x{candidate.address:08x}: "
                            f"{candidate.mnemonic:7} {candidate.op_str}"
                        )
        references = [
            instruction
            for instruction in instructions
            if references_target(instruction, {located.virtual_address, rva})
        ]
        print(f"xrefs={len(references)}")
        for reference in references:
            reference_index = index_by_address[reference.address]
            start = max(0, reference_index - args.context)
            end = min(len(instructions), reference_index + args.context + 1)
            print(f"  xref=0x{reference.address:x}")
            for instruction in instructions[start:end]:
                marker = "=>" if instruction.address == reference.address else "  "
                print(
                    f"  {marker} 0x{instruction.address:08x}: "
                    f"{instruction.mnemonic:7} {instruction.op_str}"
                )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
