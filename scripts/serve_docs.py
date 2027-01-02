#!/usr/bin/env python3
"""Serve the built site on loopback with live Files input for known samples."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import math
import os
from pathlib import Path
import secrets
import shutil
import struct
import subprocess
from threading import Lock, Timer
from time import monotonic


# Mount only the programs each nested reader actually starts.
ARTWORK_WORKERS = {
    'animation': 'clip-lottie-worker',
    **dict.fromkeys(('pixelmator-pro', 'pixelmator'), 'clip-design-worker'),
}
ARTWORK_READERS = {
    'bpg': ('ffmpeg',),
    **dict.fromkeys(('jxr', 'wdp'), ('JxrDecApp',)),
    'illustrator': ('pdfinfo', 'pdftocairo', 'gs'),
    'eps': ('gs',),
    'cab': ('python3',),
    **dict.fromkeys(('disk-image', 'apple-disk'), ('7zz', '7z')),
    'coreldraw': ('cdr2xhtml', 'inkscape', 'rsvg-convert'),
    **dict.fromkeys(('emf', 'wmf'), ('inkscape', 'rsvg-convert')),
    'cgm': ('inkscape', 'python3', 'rsvg-convert'),  # Inkscape's cgm_input extension.
    **dict.fromkeys(('pixelmator-pro', 'pixelmator'), ('python3',)),
    'film': ('ffmpeg',),
    'animation': (),
    **dict.fromkeys(('heics', 'heifs'), ('ffmpeg', 'ffprobe')),
    'wordperfect': ('wpd2raw',),
    'pages': ('pages2raw',),
    'keynote': ('key2raw',),
}


def isolated_readers(command, target, name):
    # Isolated package and artwork workers inherit only /usr from this sandbox. Keep executables
    # scoped to the active sample, even inside the nested sandbox.
    sample = name.removeprefix('viewer-')
    readers = ARTWORK_READERS.get(sample)
    if readers is not None:
        command.extend(['--ro-bind', '/usr/bin/bwrap', '/bin/bwrap'])
        if worker := ARTWORK_WORKERS.get(sample):
            command.extend(['--ro-bind', target / 'debug' / worker, '/' + worker])
        for helper in readers:
            location = '/usr/bin/' + helper
            command.extend(['--ro-bind-try', location, location])
        for helper, data in [('gs', 'ghostscript'), ('inkscape', 'inkscape')]:
            if helper in readers:
                location = '/usr/share/' + data
                command.extend(['--ro-bind-try', location, location])
        return
    if name not in {'viewer-openscad', 'viewer-ifc', 'viewer-usdz'}:
        return
    # These readers start a second, isolated conversion process. Expose only
    # the executables and trusted runtime used by the selected example.
    command.extend(['--ro-bind', '/usr/bin/bwrap', '/usr/bin/bwrap'])
    if name == 'viewer-openscad':
        worker = target / 'debug/clip-scad-worker'
        if worker.is_file() and 'LITTLE_CLIP_OPENSCAD_ROOT' not in os.environ:
            command.extend(['--ro-bind', worker, '/clip-scad-worker'])
            return
        default = '/usr' if Path('/usr/bin/openscad').is_file() else target / 'openscad/usr'
        prefix = Path(os.environ.get('LITTLE_CLIP_OPENSCAD_ROOT', default))
        command.extend(['--ro-bind', '/usr/bin/sh', '/usr/bin/sh',
                        '--ro-bind', '/usr/bin/cat', '/usr/bin/cat',
                        '--ro-bind-try', prefix / 'bin/openscad', '/cad/bin/openscad',
                        '--setenv', 'LITTLE_CLIP_OPENSCAD_ROOT', '/cad'])
        if prefix != Path('/usr'):
            command.extend(['--ro-bind-try', prefix / 'lib', '/cad/lib'])
        return
    if name == 'viewer-ifc':
        worker = target / 'debug/clip-scene-worker'
        if worker.is_file():
            command.extend(['--ro-bind', worker, '/clip-scene-worker',
                            '--ro-bind', '/usr/bin/sh', '/usr/bin/sh'])
    packages = Path(os.environ.get('LITTLE_CLIP_TABLE_PACKAGES', target / 'table-packages'))
    command.extend(['--ro-bind', '/usr/bin/python3', '/usr/bin/python3',
                    '--ro-bind-try', '/usr/bin/assimp', '/usr/bin/assimp'])
    if packages.is_dir():
        command.extend(['--ro-bind', packages, '/packages',
                        '--setenv', 'LITTLE_CLIP_TABLE_PACKAGES', '/packages'])


def screen_command(target, key, path):
    """Keep native controls away from the desktop, network and personal files."""
    name = key.removeprefix('screen-')
    workbench = name.startswith('tool-')
    binary = target / 'debug' / ('clip-workbench' if workbench else 'clip-file-manager')
    command = ['bwrap', '--unshare-all', '--die-with-parent', '--new-session', '--clearenv',
               '--dev', '/dev', '--proc', '/proc', '--tmpfs', '/tmp', '--dir', '/tmp/demo',
               '--setenv', 'HOME', '/tmp/demo', '--setenv', 'XDG_RUNTIME_DIR', '/tmp/demo',
               '--setenv', 'LANG', 'C.UTF-8', '--setenv', 'ALSA_CONFIG_PATH', '/dev/null',
               '--chdir', '/tmp/demo', '--ro-bind', binary, '/app']
    for resource in ['/lib', '/lib64', '/usr/lib', '/usr/lib64', '/etc/fonts',
                     '/usr/share/fonts', '/usr/share/fontconfig', '/usr/share/zoneinfo',
                     '/usr/share/glvnd/egl_vendor.d', '/usr/share/poppler']:
        command.extend(['--ro-bind-try', resource, resource])
    if os.getenv('CLIP_DOC_TRACE'):
        command.extend(['--setenv', 'CLIP_DOC_TRACE', '1'])
    args = ['/app', '--internal-doc-screen', name.removeprefix('tool-')]
    if name == 'tool-antenna-coverage':
        command.extend(['--ro-bind', path, '/tmp/demo/.local/share/little-screen-clip/geography/terrain'])
    if name == 'tool-quick-palette':
        command.extend(['--ro-bind', path, '/snapshot.wav',
                        '--setenv', 'LITTLE_CLIP_DOC_SNAPSHOT', '/snapshot.wav'])
    if not workbench:
        folder = path if path.is_dir() else path.parent
        command.extend(['--ro-bind', folder, '/Examples'])
        command.extend(['--setenv', 'PATH', '/bin'])
        isolated_readers(command, target, name)
        if name == 'viewer-raw' and (exiftool := shutil.which('exiftool')):
            command.extend(['--ro-bind', exiftool, '/bin/exiftool',
                            '--ro-bind', '/usr/bin/perl', '/bin/perl',
                            '--ro-bind', '/usr/bin/perl', '/usr/bin/perl',
                            '--ro-bind', '/usr/bin/env', '/usr/bin/env',
                            '--ro-bind-try', '/usr/share/perl', '/usr/share/perl',
                            '--ro-bind-try', '/usr/share/perl5', '/usr/share/perl5'])
        if name == 'viewer-video':
            worker = '/bin/clip-media-worker'
            command.extend(['--ro-bind', target / 'debug/clip-media-worker', worker,
                            '--setenv', 'LITTLE_CLIP_MEDIA_WORKER', worker])
        for helper in ('pdfinfo', 'pdftoppm', 'pdftotext', 'pdfimages', 'ffprobe', 'ffmpeg', 'rsvg-convert'):
            if executable := shutil.which(helper):
                command.extend(['--ro-bind', executable, '/bin/' + helper])
        args.append(Path('/Examples') / path.relative_to(folder))
    return command + args


class Renderer:
    """Keep an egui context and texture history for one canvas."""

    def __init__(self, target, path, key):
        self.key = key
        binary = target / 'debug/clip-file-manager'
        env = {**os.environ, 'XDG_CACHE_HOME': str(target / 'doc-cache'),
               'ALSA_CONFIG_PATH': '/dev/null', 'PULSE_SERVER': 'unix:/dev/null'}
        swiftshader = Path('/usr/lib/chromium/vk_swiftshader_icd.json')
        if path.suffix == '.ply' and not Path('/dev/dri').exists() and swiftshader.exists():
            env.setdefault('VK_DRIVER_FILES', str(swiftshader))
            env.setdefault('WGPU_BACKEND', 'vulkan')
        command = (screen_command(target, key, path) if key.startswith('screen-')
                   else [binary, '--internal-doc-strip', path])
        self.child = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.path = path
        self.used = monotonic()

    def draw(self, width, scale, events, wait=0, modifiers=0):
        self.used = monotonic()
        request = json.dumps(dict(width=width, scale=scale, events=events, wait=wait, modifiers=modifiers))
        timer = Timer(15, self.child.kill)
        timer.start()
        try:
            self.child.stdin.write(request.encode() + b'\n')
            self.child.stdin.flush()
            length, = struct.unpack('<I', self.child.stdout.read(4))
            data = self.child.stdout.read(length)
            if len(data) != length:
                raise EOFError('Incomplete Files frame')
            return data
        finally:
            timer.cancel()

    def close(self):
        self.child.stdin.close()
        try:
            self.child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()
        self.child.stdout.close()


POINTER = frozenset(('down', 'move', 'up', 'leave'))
SCREEN = POINTER.union(('wheel', 'right-down', 'right-up', 'middle-down', 'middle-up', 'char',
                        'Backspace', 'Enter', 'Delete', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'))
TIMELINE = SCREEN.union(('edit',))


def validate_event(event, allowed, modifiers):
    kind, x, y = event
    if kind not in allowed:
        raise ValueError('Event unavailable for this example')
    if kind == 'edit':
        letters = 'bdzy' if modifiers & 2 else 'abdfglqs23456789'
        if modifiers & 4 or type(x) is not int or not 0 <= x < 128 or chr(x).lower() not in letters:
            raise ValueError('Invalid editing key')
    if kind == 'char':
        if type(x) is not int or not 0 <= x < 65536 or not chr(x).isprintable() or y != 0:
            raise ValueError('Invalid character')
        return
    if not (abs(x) < 10000 and abs(y) < 10000):
        raise ValueError('Invalid pointer event')


def frame_inputs(key, request):
    events = request['events']
    if not isinstance(events, list) or len(events) > 64:
        raise ValueError('Invalid event batch')
    timeline = key == 'screen-viewer-timeline'
    modifiers = request.get('modifiers', 0)
    if type(modifiers) is not int or not 0 <= modifiers <= (7 if timeline else 0):
        raise ValueError('Invalid modifiers')
    allowed = TIMELINE if timeline else SCREEN if key.startswith('screen-') else POINTER
    for event in events:
        validate_event(event, allowed, modifiers)
    return events, modifiers


class Server(ThreadingHTTPServer):
    def __init__(self, target, port):
        super().__init__(('127.0.0.1', port), Handler)
        self.target = target
        root = target / 'doc-fixtures'
        self.samples = {key: root / name for key, name in json.loads((root / 'paths.json').read_text()).items()}
        self.sessions = {}
        self.lock = Lock()
        # bwrap --die-with-parent follows the *launching thread*. A request
        # handler exits after one frame. Keep one parent for all sessions.
        self.launcher = ThreadPoolExecutor(max_workers=1)

    def service_actions(self):
        with self.lock:
            for key, renderer in list(self.sessions.items()):
                if monotonic() - renderer.used > 45:
                    self.sessions.pop(key).close()

    def server_close(self):
        super().server_close()
        with self.lock:
            for renderer in self.sessions.values():
                renderer.close()
            self.launcher.shutdown()

    def frame(self, key, request):
        token = request.get('session')
        events, modifiers = frame_inputs(key, request)
        width, scale = int(request['width']), float(request['scale'])
        if not math.isfinite(scale):
            raise ValueError('Invalid display scale')
        renderer = self.sessions.get(token)
        new = renderer is None or renderer.key != key
        if new:
            if len(self.sessions) >= 4:
                oldest = min(self.sessions, key=lambda k: self.sessions[k].used)
                self.sessions.pop(oldest).close()
            token = secrets.token_hex(16)
            renderer = self.launcher.submit(Renderer, self.target, self.samples[key], key).result()
            self.sessions[token] = renderer
        try:
            return token, renderer.draw(width, scale, events, 120 if new else 0, modifiers)
        except (OSError, EOFError, struct.error):
            self.sessions.pop(token).close()
            raise


class Handler(SimpleHTTPRequestHandler):
    def __init__(self, request, address, server):
        super().__init__(request, address, server, directory=server.target / 'web-docs')

    def end_headers(self):
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('Cache-Control', 'no-store')
        super().end_headers()

    def handle(self):
        # Scrolling a row off screen cancels its in-flight frame request.
        try:
            super().handle()
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        if self.path == '/live.json':
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.end_headers()
            self.wfile.write(b'true')
            return
        super().do_GET()

    def do_POST(self):
        host = f'127.0.0.1:{self.server.server_port}'
        if self.headers.get('Host') != host or self.headers.get('Origin') != 'http://' + host:
            self.send_error(403)
            return
        key = self.path.removeprefix('/strip/')
        if key == self.path or key not in self.server.samples:
            self.send_error(404)
            return
        try:
            length = int(self.headers.get('Content-Length', '0'))
            if not 0 < length <= 8192:
                raise ValueError('Invalid body size')
            request = json.loads(self.rfile.read(length))
            if not isinstance(request, dict):
                raise ValueError('Invalid request')
            with self.server.lock:
                token, data = self.server.frame(key, request)
        except (TypeError, ValueError, KeyError, OverflowError):
            self.send_error(400)
            return
        except (OSError, EOFError, struct.error):
            self.send_error(502)
            return
        payload = gzip.compress(data, compresslevel=1)
        self.send_response(200)
        self.send_header('Content-Type', 'application/octet-stream')
        self.send_header('Content-Encoding', 'gzip')
        self.send_header('Content-Length', str(len(payload)))
        self.send_header('X-Strip-Session', token)
        self.end_headers()
        self.wfile.write(payload)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--port', type=int, default=8317)
    args = parser.parse_args()
    target = json.loads(subprocess.check_output(
        ['cargo', 'metadata', '--format-version=1', '--no-deps']))['target_directory']
    with Server(Path(target), args.port) as server:
        print(f'User guides at http://127.0.0.1:{server.server_port}/', flush=True)
        server.serve_forever()
