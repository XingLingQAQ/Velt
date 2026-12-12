"""Read PE metadata and compressed data only. Never run either release binary."""
import argparse
import ctypes
import hashlib
import re
import struct
from pathlib import Path
from xml.etree import ElementTree as ET

def require(ok, message):
    if not ok:
        raise ValueError(message)

def inspect(image, machine, version, name, level):
    def word(at):
        return struct.unpack_from("<H", image, at)[0]
    def dword(at):
        return struct.unpack_from("<I", image, at)[0]
    pe = dword(60)
    require(image[:2] == b"MZ" and image[pe:pe+4] == b"PE\0\0", "not a PE")
    require(word(pe+4) == machine and word(pe+24) == 0x20B, "wrong architecture")
    sections = pe + 24 + word(pe+20)
    def offset(rva, size):
        for i in range(word(pe+6)):
            table = sections + i * 40
            delta = rva - dword(table+12)
            if delta >= 0 and delta + size <= dword(table+16):
                pos = dword(table+20) + delta
                require(pos + size <= len(image), "section exceeds image")
                return pos
        raise ValueError("unmapped resource")
    resources = pe + 24 + 112 + 2 * 8
    rsrc_size = dword(resources+4)
    base = offset(dword(resources), rsrc_size)
    def entry(directory, wanted, branch):
        require(0 <= directory <= rsrc_size-16, "invalid resource directory")
        head = base + directory
        count = word(head+12) + word(head+14)
        require(directory + 16 + 8 * count <= rsrc_size, "invalid resource count")
        for j in range(count):
            at = head + 16 + 8*j
            if wanted is None or dword(at) == wanted:
                child = dword(at+4)
                require(bool(child & 0x80000000) == branch, "invalid resource node")
                return child & 0x7fffffff
        raise ValueError("missing required resource")
    entry(0, 14, True)  # group icon
    table = entry(entry(entry(0, 24, True), 1, True), None, False)
    require(table <= rsrc_size-16, "invalid manifest resource entry")
    length = dword(base + table + 4)
    begin = offset(dword(base + table), length)
    xml = ET.fromstring(image[begin:begin+length].rstrip(b"\0"))
    identity = xml.find("{*}assemblyIdentity")
    execution = xml.find(".//{*}requestedExecutionLevel")
    require(identity is not None and identity.get("name") == name and identity.get("version") == version + ".0", "product/version mismatch")
    require(execution is not None and execution.get("level") == level, "execution level mismatch")

def compare_payload(compressed, app):
    cabinet = ctypes.WinDLL("cabinet.dll", winmode=0x800)  # system32 only
    handle = ctypes.c_void_p()
    require(cabinet.CreateDecompressor(5, None, ctypes.byref(handle)), "LZMS unavailable")
    try:
        output = ctypes.create_string_buffer(len(app))
        actual = ctypes.c_size_t()
        require(cabinet.Decompress(handle, compressed, ctypes.c_size_t(len(compressed)), output, ctypes.c_size_t(len(app)), ctypes.byref(actual)), "LZMS decode failed")
        require(actual.value == len(app) and output.raw == app, "embedded bytes do not match portable executable")
    finally:
        cabinet.CloseDecompressor(handle)

def main():
    p = argparse.ArgumentParser()
    p.add_argument("release", type=Path)
    p.add_argument("arch", choices=["x64", "arm64"])
    p.add_argument("tag")
    args = p.parse_args()
    require(re.fullmatch(r"v\d+\.\d+\.\d+", args.tag), "stable tag required")
    arch = {"x64": 0x8664, "arm64": 0xaa64}[args.arch]
    app = (args.release / "velt.exe").read_bytes()
    setup = (args.release / "velt-setup.exe").read_bytes()
    inspect(app, arch, args.tag[1:], "Velt.TaskManager", "asInvoker")
    inspect(setup, arch, args.tag[1:], "Velt.Setup", "requireAdministrator")
    embedded = set()
    for item in (args.release / "build").glob("velt-setup-*/out/velt.exe.lzms"):
        data = item.read_bytes()
        if data and data in setup:
            embedded.add(data)
    require(len(embedded) == 1, "missing or ambiguous embedded program")
    compare_payload(embedded.pop(), app)
    for name, data in [("velt.exe", app), ("velt-setup.exe", setup)]:
        print(name, len(data), hashlib.sha256(data).hexdigest())

if __name__ == "__main__":
    main()
