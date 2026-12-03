"""Reads and writes corpus files (*.mdc): records of raw bytes.

A record is "@ <id>\\n<length>\\n<bytes>\\n". The bytes are passed to the
parser as they are, so a corpus can hold any input: CR, NUL, invalid UTF-8.
"""

from pathlib import Path


def write(path, records):
    """Writes (id, bytes) pairs; ids must be unique and have no newline."""
    seen = set()
    out = bytearray()
    for ident, data in records:
        if ident in seen or "\n" in ident:
            raise ValueError(f"bad or repeated id: {ident!r}")
        seen.add(ident)
        if isinstance(data, str):
            data = data.encode("utf-8")
        out += f"@ {ident}\n{len(data)}\n".encode("utf-8") + data + b"\n"
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_bytes(bytes(out))
    return len(seen)


def read(path):
    """Yields (id, bytes) pairs."""
    data = Path(path).read_bytes()
    pos = 0
    while pos < len(data):
        end = data.index(b"\n", pos)
        header = data[pos:end].decode("utf-8")
        if not header.startswith("@ "):
            raise ValueError(f"bad record header at {pos}: {header!r}")
        pos = end + 1
        end = data.index(b"\n", pos)
        length = int(data[pos:end])
        pos = end + 1
        body = data[pos:pos + length]
        if data[pos + length:pos + length + 1] != b"\n":
            raise ValueError(f"record {header[2:]} does not end with a newline")
        pos += length + 1
        yield header[2:], body
