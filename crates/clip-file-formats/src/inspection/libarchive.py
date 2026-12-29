"""Read-only libarchive bindings shared by disposable archive readers."""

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
