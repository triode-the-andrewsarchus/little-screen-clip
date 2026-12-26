"""Owned shutdown fixtures: no running user daemon or attached media are touched."""
import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest

REPO = Path(__file__).resolve().parents[1]


class ShutdownTests(unittest.TestCase):
    def stop_owned(self, directory, busy, timeout="1"):
        import shutil
        import sys

        target = directory / "target"
        executable = target / "debug/little-clipd"
        executable.parent.mkdir(parents=True)
        shutil.copy2(sys.executable, executable)
        pid = directory / "pid"
        script = """
import signal, sys, time
if sys.argv[1] == 'busy':
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
print('ready', flush=True)
time.sleep(10)
"""
        with subprocess.Popen([executable, "-c", script, "busy" if busy else "ready"],
                              cwd=directory, stdout=subprocess.PIPE, text=True) as child:
            try:
                self.assertEqual(child.stdout.readline().strip(), "ready")
                pid.write_text(str(child.pid))
                result = subprocess.run(
                    [sys.executable, REPO / "scripts/daemon_process.py", "stop", pid, target],
                    env=os.environ | {"LITTLE_CLIP_STOP_TIMEOUT_SECONDS": timeout},
                    text=True, capture_output=True, timeout=5,
                )
                if busy or result.returncode == 2:
                    self.assertIsNone(child.poll())
                    self.assertEqual(pid.read_text(), str(child.pid))
                else:
                    self.assertEqual(child.wait(timeout=1), -15)
                return result
            finally:
                if child.poll() is None:
                    child.kill()

    def test_busy_stop_leaves_the_owner_running(self):
        with tempfile.TemporaryDirectory() as temp:
            result = self.stop_owned(Path(temp), True)
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn("draining", result.stderr)

    def test_systemd_stop_waits_for_the_owned_daemon(self):
        with tempfile.TemporaryDirectory() as temp:
            result = self.stop_owned(Path(temp), False, "0")
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_invalid_timeout_refuses_before_signalling(self):
        with tempfile.TemporaryDirectory() as temp:
            result = self.stop_owned(Path(temp), False, "-1")
            self.assertEqual(result.returncode, 2, result.stderr)

    @unittest.skipUnless(os.environ.get('CLIP_DRIVE_NATIVE_TESTS') == '1',
                         'requires the test-support drive fixture, tmpfs and FUSE')
    def test_sigterm_flushes_open_ram_file_before_process_exit_and_restart(self):
        # Reuse the existing acceptance transport; this test never launches a GUI.
        from portable_drive_acceptance import completed, request, status
        binary = REPO / 'target/debug/examples/drive_fixture'
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            runtime, source, state = [directory / name for name in ('runtime', 'source', 'state')]
            runtime.mkdir(mode=0o700)
            source.mkdir()
            (source / 'original').write_bytes(b'portable fixture')
            env = os.environ | {'XDG_RUNTIME_DIR': str(runtime),
                                'LITTLE_CLIP_DRIVE_STATE_DIR': str(state)}
            process = None
            held = None

            def launch():
                (runtime / 'little-screen-clip.sock').unlink(missing_ok=True)
                child = subprocess.Popen([str(binary), str(state), str(source)], env=env,
                                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline:
                    self.assertIsNone(child.poll(), 'Owned fixture exited during startup')
                    try:
                        view = status(env)
                        if view['drives']:
                            return child, view
                    except (OSError, ValueError):
                        pass
                    time.sleep(.05)
                child.kill()
                child.wait()
                self.fail('Owned fixture did not publish its drive')

            try:
                process, initial = launch()
                drive = initial['drives'][0]['id']
                completed(env, request(env, {'CopyToRam': {'drive': drive}}))
                ram = status(env)['ram'][0]
                completed(env, request(env, {'Pause': {'pair': ram['id'], 'paused': True}}))
                path = Path(ram['path']) / 'held-across-sigterm'
                held = os.open(path, os.O_CREAT | os.O_WRONLY, 0o600)
                payload = b'acknowledged write without close or fsync'
                os.write(held, payload)
                self.assertFalse((source / path.name).exists())
                process.terminate()
                self.assertEqual(process.wait(timeout=15), 0)
                process, _ = launch()
                deadline = time.monotonic() + 15
                while not status(env)['ram'][0]['backing']['mounted']:
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(.05)
                self.assertEqual(path.read_bytes(), payload)
                self.assertFalse((source / path.name).exists())
                os.close(held)
                held = None
                completed(env, request(env, {'DiscardRam': {'session': ram['id'], 'confirmed': True}}))
            finally:
                if held is not None:
                    os.close(held)
                if process is not None and process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=15)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait()


if __name__ == '__main__':
    unittest.main()
