"""Cross-compile rc-easytier into entry/libs/<abi>/librc_easytier.so for HarmonyOS."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess

APP = Path(__file__).resolve().parents[1]
ARCHES = {'arm64-v8a': 'aarch64', 'x86_64': 'x86_64'}

DEFAULT_WRAPPER_DIR = Path('C:/Users/Peter/.ohos-bin')
DEFAULT_NDK = Path('C:/Users/Peter/.ohos-sdk/native')
DEFAULT_TOOLCHAIN = '1.95'


def resolve_toolchain(env, arch, ndk, profile):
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

    if cc_key not in env:
        if os.name == 'nt' and wrapper_cc.exists():
            env[cc_key] = str(wrapper_cc)
            flags = '-fPIC' + (' -O2' if profile != 'debug' else '')
            env.setdefault(f'CFLAGS_{platform}', flags)
        elif ndk_root:
            clang = ndk_root / 'llvm' / 'bin' / ('clang' + suffix)
            if not clang.exists():
                raise SystemExit(f'Missing NDK compiler: {clang}')
            sysroot = ndk_root / 'sysroot'
            if not sysroot.exists():
                raise SystemExit(f'Missing NDK sysroot: {sysroot}')
            env[cc_key] = str(clang)
            flags = f'--target={arch}-linux-ohos --sysroot="{sysroot.as_posix()}" -fPIC'
            if profile != 'debug':
                flags += ' -O2'
            env.setdefault('CC_SHELL_ESCAPED_FLAGS', '1')
            env.setdefault(f'CFLAGS_{platform}', flags)
        else:
            raise SystemExit(f'Cannot locate OHOS clang wrapper or NDK; set {cc_key} or OHOS_NDK_HOME')

    if cxx_key not in env:
        if os.name == 'nt' and wrapper_cxx.exists():
            env[cxx_key] = str(wrapper_cxx)
            flags = '-fPIC' + (' -O2' if profile != 'debug' else '')
            env.setdefault(f'CXXFLAGS_{platform}', flags)
        elif ndk_root:
            clangxx = ndk_root / 'llvm' / 'bin' / ('clang++' + suffix)
            if not clangxx.exists():
                raise SystemExit(f'Missing NDK C++ compiler: {clangxx}')
            sysroot = ndk_root / 'sysroot'
            env[cxx_key] = str(clangxx)
            flags = f'--target={arch}-linux-ohos --sysroot="{sysroot.as_posix()}" -fPIC'
            if profile != 'debug':
                flags += ' -O2'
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


def build(ndk, plugin_repo, abi, profile, toolchain):
    arch = ARCHES[abi]
    if not (plugin_repo / 'rc-easytier' / 'Cargo.toml').exists():
        raise SystemExit(f'Missing rc-easytier crate under: {plugin_repo}')

    env = os.environ.copy()
    target = resolve_toolchain(env, arch, ndk, profile)
    env.setdefault('CARGO_PROFILE_DEV_DEBUG', '0')
    env.setdefault('CARGO_PROFILE_RELEASE_PANIC', 'unwind')

    cmd = ['cargo']
    if toolchain:
        cmd.append(f'+{toolchain}')
    cmd.extend(['build', '--lib', '-p', 'rc-easytier', '--target', target])
    if profile != 'debug':
        cmd.extend(['--profile', profile])
    subprocess.run(cmd, cwd=plugin_repo, env=env, check=True)

    source = plugin_repo / 'target' / target / profile / 'librc_easytier.so'
    output = APP / 'entry' / 'libs' / abi / 'librc_easytier.so'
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
    parser.add_argument(
        '--plugin-repo',
        default=os.environ.get('RC_EASYTIER_REPO') or (APP.parents[2] / 'rc-easytier-plugin'),
        type=Path,
    )
    parser.add_argument('--abi', choices=ARCHES, default='arm64-v8a')
    parser.add_argument('--profile', choices=['debug', 'release', 'mini'], default='release')
    parser.add_argument('--toolchain', default=os.environ.get('RC_EASYTIER_TOOLCHAIN', DEFAULT_TOOLCHAIN))
    args = parser.parse_args()
    build(args.ndk, args.plugin_repo.resolve(), args.abi, args.profile, args.toolchain)


if __name__ == '__main__':
    main()
