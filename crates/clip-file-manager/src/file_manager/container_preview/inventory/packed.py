"""Read a pinned RAR or 7-Zip stream. Only emit metadata and requested bytes.

No member name is ever used to open a path. The parent sets resource limits,
validates names and sizes again and handles any private snapshot output.
"""
import ctypes as c
import json
import stat
import sys

lib = c.CDLL("libarchive.so.13")
ptr = c.c_void_p

def bind(name, result, *args):
    function = getattr(lib, "archive_" + name)
    function.restype = result
    function.argtypes = args
    return function

create = bind("read_new", ptr)
release = bind("read_free", c.c_int, ptr)
open_file = bind("read_open_filename", c.c_int, ptr, c.c_char_p, c.c_size_t)
next_header = bind("read_next_header", c.c_int, ptr, c.POINTER(ptr))
read_data = bind("read_data", c.c_ssize_t, ptr, ptr, c.c_size_t)
pathname = bind("entry_pathname_utf8", c.c_char_p, ptr)
file_type = bind("entry_filetype", c.c_uint, ptr)
hard_link = bind("entry_hardlink", ptr, ptr)
link = bind("entry_symlink", ptr, ptr)
encrypted = bind("entry_is_encrypted", c.c_int, ptr)
file_size = bind("entry_size", c.c_int64, ptr)
error = bind("error_string", c.c_char_p, ptr)
out = sys.stdout.buffer


def check(archive, code):
    if code < 0:
        message = error(archive) or b"Could not read archive"
        raise ValueError(message.decode("utf-8", errors="replace")[:256])
    return code


def payload(archive, size):
    buffer = c.create_string_buffer(64 * 1024)
    while count := check(archive, read_data(archive, buffer, len(buffer))):
        size -= count
        if size < 0:
            raise ValueError("Member exceeds declared size")
        out.write(buffer.raw[:count])
    if size:
        raise ValueError("Truncated member")


def member_type(entry):
    mode = file_type(entry)
    if encrypted(entry) or hard_link(entry) or link(entry):
        raise ValueError("Encrypted or linked members are unsupported")
    if not (stat.S_ISREG(mode) or stat.S_ISDIR(mode)):
        raise ValueError("Unsupported member type")
    size = file_size(entry)
    if size < 0:
        raise ValueError("Unknown member size")
    return stat.S_ISREG(mode), size


def scan(archive, kind, request, budget, path):
    for name in (("7zip",) if kind == "7z" else ("rar", "rar5")):
        enable = bind("read_support_format_" + name, c.c_int, ptr)
        check(archive, enable(archive))
    check(archive, open_file(archive, path.encode(), 64 * 1024))
    entry = ptr()
    names_left = 2 * 1024 * 1024
    for index in range(4097):
        if check(archive, next_header(archive, c.byref(entry))) == 1:  # ARCHIVE_EOF
            return
        if index == 4096:
            raise ValueError("Archive exceeds 4,096 entries")
        name = pathname(entry)
        if not name or len(name) > 4096 or len(name) > names_left:
            raise ValueError("Invalid or oversized member name")
        names_left -= len(name)
        regular, size = member_type(entry)
        row = (name.decode("utf-8"), not regular, size)
        out.write(json.dumps(row, ensure_ascii=False).encode("utf-8") + b"\n")
        if regular and request in ("all", str(index)):
            budget -= size
            if budget < 0:
                raise ValueError("Archive payload exceeds the reading limit")
            payload(archive, size)


if __name__ == "__main__":
    reader = create()
    if not reader:
        sys.exit("Archive reader unavailable")
    try:
        scan(reader, sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4])
    except ValueError as exc:
        sys.exit(str(exc))
    finally:
        release(reader)
