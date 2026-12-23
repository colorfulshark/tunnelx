"""Static checks for user-only startup definitions."""
from configparser import ConfigParser
from pathlib import Path
import plistlib

root = Path('packaging/desktop')
service = ConfigParser(interpolation=None)
service.read(root / 'tunnelxd.service')
assert service['Service']['ExecStart'] == '%h/.local/bin/tunnelxd --desktop'
assert service['Install']['WantedBy'] == 'default.target'
agent = plistlib.loads((root / 'dev.tunnelx.daemon.plist').read_bytes())
assert agent['ProgramArguments'] == ['/usr/local/bin/tunnelxd', '--desktop']
assert agent['Label'] == 'dev.tunnelx.daemon' and agent['RunAtLoad']
