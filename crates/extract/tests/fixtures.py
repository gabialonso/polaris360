"""Builds the test archives. Usage: python3 -I fixtures.py <case> <folder>"""
import hashlib, os, stat, struct, subprocess, sys, zipfile
from zlib import crc32

DATA = bytes(range(256)) * 400
SALT, IV = b"s" * 16, b"i" * 16


def vint(n):
    out = b""
    while n > 127:
        out += bytes([n & 127 | 128])
        n >>= 7
    return out + bytes([n])


def block5(body, data=b""):
    body = vint(len(body)) + body
    return struct.pack("<I", crc32(body)) + body + data


def file5(name, data, crc=None, size=None, flags=0, extra=b"", mode=0o100644):
    name = name.encode()
    crc = crc32(data) if crc is None else crc
    size = len(data) if size is None else size
    body = vint(2) + vint(2 | flags | (1 if extra else 0))
    body += vint(len(extra)) if extra else b""
    body += vint(len(data)) + vint(4) + vint(size) + vint(mode) + struct.pack("<I", crc)
    body += vint(0) + vint(1) + vint(len(name)) + name + extra
    return block5(body, data)


def link5(name, kind, target):
    rec = vint(5) + vint(kind) + vint(0) + vint(len(target)) + target.encode()
    return file5(name, b"", extra=vint(len(rec)) + rec, mode=0o120777 if kind == 1 else 0o100644)


def rar5(*blocks, main=vint(0), more=0):
    return b"Rar!\x1a\x07\x01\x00" + block5(vint(1) + vint(0) + main) + b"".join(blocks) + block5(vint(5) + vint(0) + vint(more))


def keys5(password):
    kdf = lambda extra: hashlib.pbkdf2_hmac("sha256", password, SALT, 2**10 + extra)
    fold = bytearray(8)
    for i, b in enumerate(kdf(32)):
        fold[i % 8] ^= b
    return kdf(0), bytes(fold) + hashlib.sha256(fold).digest()[:4]


def aes(key, data):
    return subprocess.run(
        ["openssl", "enc", "-aes-256-cbc", "-nopad", "-K", key.hex(), "-iv", IV.hex()],
        input=data + b"\0" * (-len(data) % 16), stdout=subprocess.PIPE, check=True).stdout


def crypt5(name, data, password):
    key, check = keys5(password)
    rec = vint(1) + vint(0) + vint(1) + bytes([10]) + SALT + IV + check
    return file5(name, aes(key, data), crc32(data), len(data), extra=vint(len(rec)) + rec)


def hidden5(password, name, data):
    """RAR5 with encrypted names: each header is stored as IV + AES."""
    key, check = keys5(password)
    crypt = block5(vint(4) + vint(0) + vint(0) + vint(1) + bytes([10]) + SALT + check)
    head = crypt5(name, data, password)
    enc = aes(key, data)
    seal = lambda block: IV + aes(key, block)
    return (b"Rar!\x1a\x07\x01\x00" + crypt + seal(block5(vint(1) + vint(0) + vint(0)))
            + seal(head[:-len(enc)]) + enc + seal(block5(vint(5) + vint(0) + vint(0))))


def block4(kind, flags, body, data=b""):
    head = struct.pack("<BHH", kind, flags, 7 + len(body)) + body
    return struct.pack("<H", crc32(head) & 0xFFFF) + head + data


def file4(name, data, crc=None, size=None, flags=0, mode=0o100644):
    name = name.encode()
    body = struct.pack("<IIBIIBBHI", len(data), len(data) if size is None else size, 3,
                       crc32(data) if crc is None else crc, 0x5A210000, 20, 0x30, len(name), mode) + name
    return block4(0x74, 0x8000 | flags, body, data)


def rar4(*blocks, main=0, more=0):
    return b"Rar!\x1a\x07\x00" + block4(0x73, main, b"\0" * 6) + b"".join(blocks) + block4(0x7B, 0x4000 | more, b"")


def zip_(entries):
    def write(path):
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
            for name, data, *mode in entries:
                info = zipfile.ZipInfo(name)
                info.create_system = 3
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = (mode[0] if mode else 0o100644) << 16
                z.writestr(info, data)
    return write


LINK = stat.S_IFLNK | 0o777
A, B = DATA[:60000], DATA[60000:]


def lying_zip(path):
    zip_([("bomb.bin", b"\0" * 50_000_000)])(path)
    raw = open(path, "rb").read().replace(struct.pack("<I", 50_000_000), struct.pack("<I", 1000))
    open(path, "wb").write(raw)


CASES = {
    "zip-dotdot": {"a.zip": zip_([("../outside.txt", b"x")])},
    "zip-backslash": {"a.zip": zip_([("..\\outside.txt", b"x")])},
    "zip-abs": {"a.zip": zip_([("/tmp/polaris-outside.txt", b"x")])},
    "zip-link": {"a.zip": zip_([("l", b"../../outside", LINK)])},
    "zip-through": {"a.zip": zip_([("l", b"..", LINK), ("l/outside.txt", b"x")])},
    "zip-twice": {"a.zip": zip_([("l", b"../outside.txt", LINK), ("./l", b"x")])},
    "zip-inner-link": {"a.zip": zip_([("d/a.txt", b"hello"), ("l", b"d/a.txt", LINK)])},
    "zip-closed": {"a.zip": zip_([("d/", b"", stat.S_IFDIR | 0o500), ("d/a.txt", b"hello")])},
    "zip-bomb": {"a.zip": lying_zip},
    "rar5": {"a.rar": rar5(file5("d/ü.bin", DATA))},
    "rar4": {"a.rar": rar4(file4("d\\a.bin", DATA))},
    "rar-nested": {"a.rar": rar5(file5("inner.rar", rar5(file5("x.txt", b"x"))))},
    "rar-crypt": {"a.rar": rar5(crypt5("a.bin", DATA, b"-password"))},
    "rar-hidden": {"a.rar": hidden5(b"-password", "a.bin", DATA)},
    "rar-crc": {"a.rar": rar5(file5("a.bin", DATA, crc=1))},
    "rar-cut": {"a.rar": rar5(file5("a.bin", DATA))[:50000]},
    "rar-garbage": {"a.rar": rar5()[:8] + b"garbage" * 9},
    "rar-lying": {"a.rar": rar5(file5("a.bin", DATA, size=10))},
    "rar-dotdot": {"a.rar": rar5(file5("../outside.txt", b"x"))},
    "rar-abs": {"a.rar": rar5(file5("/tmp/polaris-outside.txt", b"x"))},
    "rar-link": {"a.rar": rar5(link5("l", 1, "../../outside"))},
    "rar-through": {"a.rar": rar5(link5("l", 1, ".."), file5("l/outside.txt", b"x"))},
    "rar-hard": {"a.rar": rar5(link5("l", 4, "../secret"))},
    "rar4-link": {"a.rar": rar4(file4("l", b"../../outside", mode=0o120777))},
    "rar5-parts": {
        "a.part1.rar": rar5(file5("b.txt", b"b"), file5("a.bin", A, size=len(DATA), flags=16), main=vint(1), more=1),
        "a.part2.rar": rar5(file5("a.bin", B, crc=crc32(DATA), size=len(DATA), flags=8), main=vint(3) + vint(1)),
    },
    "rar4-parts": {
        "a.rar": rar4(file4("b.txt", b"b"), file4("a.bin", A, size=len(DATA), flags=2), main=0x101, more=1),
        "a.r00": rar4(file4("a.bin", B, crc=crc32(DATA), size=len(DATA), flags=1), main=1),
    },
}

case, folder = sys.argv[1:]
for name, content in CASES[case].items():
    path = os.path.join(folder, name)
    if callable(content):
        content(path)
    else:
        with open(path, "wb") as f:
            f.write(content)
