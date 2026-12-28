"""Exercise report access checks without inspecting the host or starting Files."""
import unittest

from system_preview_io_acceptance import report_reads


class ReportAccess(unittest.TestCase):
    def test_only_the_callers_own_runtime_mappings_are_exempt(self):
        lines = [
            '20 openat(AT_FDCWD, "/proc/self/maps", O_RDONLY) = 3</proc/20/maps>',
            '20 read(3</proc/20/maps>, "...", 32) = 32',
        ]
        self.assertEqual(report_reads(lines, "/dev/null", []), {})
        for line in lines:
            with self.subTest(line=line), self.assertRaises(AssertionError):
                report_reads([line.replace("20 ", "21 ", 1)], "/dev/null", [])

    def test_pinned_reopen_and_split_reads_use_the_resolved_reports_budget(self):
        path = "/proc/uptime"
        pin = '15 openat(AT_FDCWD, "/proc/uptime", O_PATH) = 3</proc/uptime>'
        opened = '15 openat(AT_FDCWD, "/proc/self/fd/3", O_RDONLY) = 4</proc/uptime>'
        read = '15 read(4</proc/uptime>, "...", 8192) = 8192'
        self.assertEqual(report_reads([pin, opened, read], path, [path]), {path: 8192})
        for lines in ([pin, read], [pin, opened], [opened, read, read]):
            with self.subTest(lines=lines), self.assertRaises(AssertionError):
                report_reads(lines, path, [path])


if __name__ == "__main__":
    unittest.main()
