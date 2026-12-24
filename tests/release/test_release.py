"""Release contract checks, using only the standard library."""
import json
import pathlib
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / 'packaging/release/artifacts.py'


class Artifacts(unittest.TestCase):
    def run_cli(self, *args, ok=True):
        result = subprocess.run(['python3', SCRIPT, *args], cwd=ROOT, capture_output=True, text=True)
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        return result.stdout.strip()

    def test_version(self):
        version = json.loads((ROOT / 'apps/desktop/package.json').read_text())['version']
        self.assertEqual(self.run_cli('version', '--tag', 'v' + version), version)
        for tag in ['latest', 'v0.0.0', 'v1.2.3/../../', version]:
            self.run_cli('version', '--tag', tag, ok=False)

    def test_complete_matrix_and_corruption(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            names = self.run_cli('list').splitlines()
            self.assertEqual(len(names), 17)
            for name in names:
                (root / name).write_bytes(b'example')
            self.run_cli('verify', tmp, ok=False)
            self.run_cli('checksums', tmp)
            self.run_cli('verify', tmp)
            extra = root / 'unexpected.exe'
            extra.write_bytes(b'extra')
            self.run_cli('verify', tmp, ok=False)
            extra.unlink()
            file = root / names[0]
            file.unlink()
            file.symlink_to(root / names[1])
            self.run_cli('verify', tmp, ok=False)
            file.unlink()
            file.write_bytes(b'changed')
            self.run_cli('verify', tmp, ok=False)
            self.run_cli('checksums', tmp, ok=False)
            file.unlink()
            self.run_cli('verify', tmp, ok=False)

    def test_partial_matrix_is_not_a_release(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            target = 'linux-x86_64'
            names = self.run_cli('list', '--platform', target).splitlines()
            self.assertEqual(len(names), 6)
            for name in names:
                (root / name).write_bytes(b'example')
            self.run_cli('checksums', '--platform', target, tmp)
            self.run_cli('verify', '--platform', target, tmp)
            self.run_cli('manifest', tmp, ok=False)
            self.assertFalse((root / 'SHA256SUMS').exists())
