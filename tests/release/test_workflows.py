"""Regression checks for the boundary between unsigned tests and signing jobs."""
import unittest
from pathlib import Path


WORKFLOWS = Path(__file__).resolve().parents[2] / '.github/workflows'


class NativeWorkflow(unittest.TestCase):
    def test_unsigned_job_has_no_signing_access(self):
        workflow = (WORKFLOWS / 'native-install.yml').read_text()
        for forbidden in ('secrets.', 'contents: write', 'environment:', 'gh release', 'tags:'):
            self.assertNotIn(forbidden, workflow)
        for platform in ('windows-x86_64', 'macos-x86_64', 'macos-aarch64'):
            self.assertIn(f'platform: {platform}', workflow)
        self.assertLess(workflow.index('tests/release/windows.ps1'), workflow.index('upload-artifact'))
        self.assertLess(workflow.index('artifacts.py verify'), workflow.index('upload-artifact'))

    def test_intel_source_matches_wheel_version(self):
        folder = Path(__file__).parent
        pin, = (line for line in (folder / 'requirements.txt').read_text().splitlines()
                if line.startswith('cryptography=='))
        intel = (folder / 'macos-intel.txt').read_text().splitlines()[-1]
        self.assertEqual(intel.split()[0], pin)
        self.assertRegex(intel, r' --hash=sha256:[0-9a-f]{64}$')
        for name in ('native-install.yml', 'release.yml'):
            workflow = (WORKFLOWS / name).read_text()
            self.assertLess(workflow.index('macos-intel.txt'), workflow.index('requirements.txt'))

    def test_signing_happens_after_build(self):
        workflow = (WORKFLOWS / 'release.yml').read_text()
        for platform, secret in [('windows', 'WINDOWS_CERTIFICATE_BASE64'), ('macos', 'MACOS_CERTIFICATE_BASE64')]:
            self.assertLess(workflow.index(f'packaging/{platform}/build.'), workflow.index(secret))
        self.assertIn('package.ps1 -SkipBuild', workflow)
        self.assertIn('package.sh --skip-build', workflow)
        self.assertIn('--verify-tag --draft', workflow)
