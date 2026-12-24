"""Native package assertions exercised without launching foreign binaries."""
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name('native.py')


class NativeBinaries(unittest.TestCase):
    def check(self, platform, data, success):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'program'
            path.write_bytes(data)
            result = subprocess.run([sys.executable, SCRIPT, platform, path], capture_output=True)
            self.assertEqual(result.returncode == 0, success, result.stderr)

    def test_windows_amd64(self):
        header = b'MZ' + bytes(58) + struct.pack('<I', 64) + b'PE\0\0'
        self.check('windows-x86_64', header + b'\x64\x86', True)
        self.check('windows-x86_64', header + b'\x4c\x01', False)
        self.check('windows-x86_64', header[:-1], False)

    def test_macos_architecture(self):
        for platform, cpu in [('macos-x86_64', 7), ('macos-aarch64', 12)]:
            header = struct.pack('<II', 0xfeedfacf, 0x1000000 | cpu)
            self.check(platform, header, True)
            self.check(platform, header[:4], False)
            self.check(platform, header[:4] + bytes(4), False)
            self.check('macos-aarch64' if cpu == 7 else 'macos-x86_64', header, False)
