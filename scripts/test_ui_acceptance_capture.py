"""Checks for the private UI acceptance runner without starting a compositor."""
import contextlib
import io
import itertools
import json
import os
from pathlib import Path
import socket
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import file_manager_acceptance as files
import ui_acceptance_capture as capture


class AcceptanceRoutes(unittest.TestCase):
    def test_all_primary_routes_are_mutually_exclusive(self):
        parser = capture.create_parser()
        routes = [
            ["--component-gallery"],
            *[[f"--{fixture}", "fixture"] for fixture in ("image", "audio", "pdf", "midi", "scene")],
            ["--fake-model3d", "valid"],
            *[[f"--fake-{name}"] for name in (
                "audio-transition", "text-preview", "pdf-preview", "csv-preview",
                "multisheet-xlsx", "binary-diff", "diff-preview", "image-diff-preview",
                "node-machine", "reload-error",
            )],
        ]
        defaults = ["--output-dir", "output", "--appearance", "dark"]
        for left, right in itertools.combinations(routes, 2):
            with self.subTest(left=left, right=right), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as exit:
                    parser.parse_args([*defaults, *left, *right])
                self.assertEqual(exit.exception.code, 2)

    def test_pdf_return_and_fake_reload_validate_route_specific_actions(self):
        parser = capture.create_parser()
        with tempfile.TemporaryDirectory() as directory, patch.object(capture.shutil, "which", return_value="/wtype"):
            binary = Path(directory) / "workbench"
            binary.touch()
            base = ["--output-dir", "outputs", "--appearance", "light", "--binary", str(binary)]
            for route, bad_action, needed in [
                ("--fake-pdf-preview", ["--verify-viewer-return"], ["--key-action", "r", "--click", "10", "20"]),
                ("--fake-reload-error", [], ["--click", "420", "32"]),
            ]:
                with self.assertRaises(SystemExit):
                    capture.validate_cli(parser.parse_args([*base, route, *bad_action]), Path(directory))
                self.assertEqual(
                    capture.validate_cli(parser.parse_args([*base, route, *bad_action, *needed]), Path(directory)),
                    binary,
                )

    def test_default_files_binary_is_relative_to_the_repository(self):
        with tempfile.TemporaryDirectory() as directory, patch("sys.argv", [
            "capture.py", "--output-dir", "output", "--appearance", "dark",
        ]):
            previous = Path.cwd()
            try:
                os.chdir(directory)
                args = files.application_arguments("capture", Path("target/debug/clip-file-manager"))
            finally:
                os.chdir(previous)
        self.assertEqual(args.binary, capture.REPO_ROOT / "target/debug/clip-file-manager")


class AcceptanceFailures(unittest.TestCase):
    def test_failed_screenshot_and_cleanup_do_not_replace_the_primary_error(self):
        observer = Mock(side_effect=RuntimeError("no window"))
        session = SimpleNamespace(observe=observer, observations=["started"])
        report = {"status": "running"}
        files.capture_failure(report, RuntimeError("application exited with 42"), session)
        children = Mock()
        children.cleanup.side_effect = OSError("process cleanup failed")
        with tempfile.TemporaryDirectory() as directory, contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(files.finish_run(Path(directory), children, report), 1)
            saved = json.loads((Path(directory) / "report.json").read_text())
        self.assertEqual(saved["error"], "application exited with 42")
        self.assertEqual(saved["capture_error"], "no window")
        self.assertEqual(saved["cleanup_error"], "process cleanup failed")
        self.assertEqual(saved["observations"], ["started"])

    def test_stalled_connections_do_not_stop_the_fake_daemons(self):
        for fixture in (capture.FakeAudioTransitionDaemon, capture.FakeTextPreviewDaemon):
            with self.subTest(fixture=fixture), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                daemon = fixture(root, root / "events.json")
                try:
                    with socket.socket(socket.AF_UNIX) as stalled, socket.socket(socket.AF_UNIX) as client:
                        stalled.connect(str(daemon.socket_path))
                        stalled.sendall(b'"Get')
                        client.settimeout(3)
                        client.connect(str(daemon.socket_path))
                        client.sendall(b'"GetStateSummary"\n')
                        with client.makefile("rb") as response:
                            self.assertIn("StateSummary", json.loads(response.readline()))
                finally:
                    daemon.close()
                self.assertFalse(daemon.thread.is_alive())
                self.assertTrue(any(event["kind"] == "protocol_error" for event in daemon.events))


if __name__ == "__main__":
    unittest.main()
