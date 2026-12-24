"""Check the installed payload architecture, independent of runner emulation."""
import argparse
from pathlib import Path
import struct

MACH_CPU = {'macos-x86_64': 0x01000007, 'macos-aarch64': 0x0100000C}


def matches(platform, path):
    with path.open('rb') as binary:
        if platform == 'windows-x86_64':
            header = binary.read(64)
            if len(header) != 64 or not header.startswith(b'MZ'):
                return False
            binary.seek(int.from_bytes(header[60:], 'little'))
            return binary.read(6) == b'PE\0\0\x64\x86'
        return binary.read(8) == struct.pack('<II', 0xfeedfacf, MACH_CPU[platform])


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('platform', choices=['windows-x86_64', *MACH_CPU])
    parser.add_argument('files', nargs='+', type=Path)
    args = parser.parse_args()
    for file in args.files:
        if not matches(args.platform, file):
            parser.error(f'{file} is not a native {args.platform} executable')
        print(f'PASS {args.platform} {file.name}')
