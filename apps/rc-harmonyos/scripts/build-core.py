"""Build the HarmonyOS static library (librc_ohos.a) and copy it for CMake linking."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess

APP = Path(__file__).resolve().parents[1]
ROOT = APP.parents[1]
ARCHES = {'arm64-v8a': 'aarch64'}

DEFAULT_WRAPPER_DIR = Path('C:/Users/Peter/.ohos-bin')
DEFAULT_NDK = Path('C:/Users/Peter/.ohos-sdk/native')


def resolve_toolchain(env, arch, ndk):
    target = f'{arch}-unknown-linux-ohos'
    platform = target.replace('-', '_')
    target_upper = target.upper().replace('-', '_')
    suffix = '.exe' if os.name == 'nt' else ''

    cc_key = f'CC_{platform}'
    cxx_key = f'CXX_{platform}'
    ar_key = f'AR_{platform}'
    linker_key = f'CARGO_TARGET_{target_upper}_LINKER'

    wrapper_cc = DEFAULT_WRAPPER_DIR / f'{arch}-ohos-clang.cmd'
    wrapper_cxx = DEFAULT_WRAPPER_DIR / f'{arch}-ohos-clang++.cmd'
    ndk_root = ndk.resolve() if ndk else (DEFAULT_NDK if DEFAULT_NDK.exists() else None)
    if ndk_root and not (ndk_root / 'llvm').exists() and (ndk_root / 'native' / 'llvm').exists():
        ndk_root = ndk_root / 'native'

    if cc_key not in env:
        if os.name == 'nt' and wrapper_cc.exists():
            env[cc_key] = str(wrapper_cc)
        elif ndk_root:
            clang = ndk_root / 'llvm' / 'bin' / ('clang' + suffix)
            if not clang.exists():
                raise SystemExit(f'Missing NDK compiler: {clang}')
            env[cc_key] = str(clang)
            flags = f'--target={arch}-linux-ohos --sysroot="{(ndk_root / "sysroot").as_posix()}" -fPIC'
            env.setdefault('CC_SHELL_ESCAPED_FLAGS', '1')
            env.setdefault(f'CFLAGS_{platform}', flags)
        else:
            raise SystemExit(f'Cannot locate OHOS clang wrapper or NDK; set {cc_key} or OHOS_NDK_HOME')

    if cxx_key not in env:
        if os.name == 'nt' and wrapper_cxx.exists():
            env[cxx_key] = str(wrapper_cxx)
        elif ndk_root:
            clangxx = ndk_root / 'llvm' / 'bin' / ('clang++' + suffix)
            if not clangxx.exists():
                raise SystemExit(f'Missing NDK C++ compiler: {clangxx}')
            env[cxx_key] = str(clangxx)
            flags = f'--target={arch}-linux-ohos --sysroot="{(ndk_root / "sysroot").as_posix()}" -fPIC'
            env.setdefault('CC_SHELL_ESCAPED_FLAGS', '1')
            env.setdefault(f'CXXFLAGS_{platform}', flags)

    if ar_key not in env:
        if ndk_root:
            ar = ndk_root / 'llvm' / 'bin' / ('llvm-ar' + suffix)
            if not ar.exists():
                raise SystemExit(f'Missing NDK archiver: {ar}')
            env[ar_key] = str(ar)

    if linker_key not in env:
        env[linker_key] = env[cc_key]

    return target


def build(ndk, abi, profile, check_only):
    arch = ARCHES[abi]
    env = os.environ.copy()
    target = resolve_toolchain(env, arch, ndk)
    env.setdefault('CARGO_PROFILE_DEV_DEBUG', '0')
    env.setdefault('CARGO_TARGET_DIR', str(ROOT / 'target'))

    subcmd = 'check' if check_only else 'build'
    cmd = ['cargo', subcmd, '--locked', '-p', 'rc-ohos', '--target', target]
    if profile != 'debug':
        cmd.extend(['--profile', profile])
    subprocess.run(cmd, cwd=ROOT, env=env, check=True)

    if check_only:
        print(f'cargo check ok: {target} ({profile})')
        return

    source = Path(env['CARGO_TARGET_DIR']) / target / profile / 'librc_ohos.a'
    # Matches CMakeLists.txt: ${CMAKE_CURRENT_SOURCE_DIR}/../../../build-native/${OHOS_ARCH}/librc_core.a
    output = APP / 'entry' / 'build-native' / abi / 'librc_core.a'
    output.parent.mkdir(exist_ok=True, parents=True)
    if (
        not output.exists()
        or source.stat().st_mtime_ns != output.stat().st_mtime_ns
        or source.stat().st_size != output.stat().st_size
    ):
        shutil.copy2(source, output)
    print(f'{output}: {output.stat().st_size} bytes ({profile})')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ndk', default=os.environ.get('OHOS_NDK_HOME'), type=Path)
    parser.add_argument('--abi', choices=ARCHES, default='arm64-v8a')
    parser.add_argument('--profile', choices=['debug', 'ohos-fast', 'release'], default='ohos-fast')
    parser.add_argument('--check-only', action='store_true')
    args = parser.parse_args()
    build(args.ndk, args.abi, args.profile, args.check_only)


if __name__ == '__main__':
    main()
