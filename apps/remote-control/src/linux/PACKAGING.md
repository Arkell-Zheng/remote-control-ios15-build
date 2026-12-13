# Linux package baseline

Use the Linux packages workflow for native amd64/arm64 artifacts, or from the root of a trusted local checkout run:

```sh
bash .github/scripts/package-linux.sh path/to/remote-control desktop amd64 1.3.0 dist
```

Pick `headless` for a `--no-default-features` build. Use the version reported by the binary, not a Git tag with a `v` prefix. The script checks the Linux ELF interpreter, ELF architecture, version, command set and, on desktop, the system media ABIs before creating `.deb` and `.tar.gz`. Headless and desktop Debian packages conflict because they install the same executable name. An amd64 headless release is built on Ubuntu 22.04; desktop builds use Ubuntu 24.04. Files produced by the workflow are build artifacts, not published releases.

## System FFmpeg

The Ubuntu 24.04 verification sysroot used FFmpeg `6.1.1-3ubuntu5`, with `libavcodec` 60.31.102, `libavutil` 58.29.100 and `libswscale` 7.5.100. The libraries report `GPL version 2 or later`; the distro configuration includes `--enable-gpl`, `--enable-libx264`, and `--enable-shared`. Re-check versions, configuration and encoder availability against the release image for each build; the fixed SONAME check prevents accidentally building the package against a different FFmpeg major.

Packages depend on the distribution's shared libraries and do not bundle them. The project is `AGPL-3.0-only`; dynamic linking by itself does not decide redistribution obligations or H.264 patent coverage. Do not label this build LGPL-only or publish it without reviewing the exact system-library build and applicable distribution obligations. See [FFmpeg's licensing checklist](https://ffmpeg.org/legal.html) and [Ubuntu Noble libavcodec60](https://packages.ubuntu.com/noble/libavcodec60).

## Graphics in virtual machines

The Vulkan loader alone does not provide a device. The desktop package recommends `mesa-vulkan-drivers` for the software Vulkan fallback on Ubuntu VMs without a working native adapter. Installing the desktop package without recommended packages requires a compatible system graphics driver already present. Software-rendered startup is not a performance qualification.

## Updater

The Linux updater stays disabled. Local SHA-256 checksums detect corruption but do not establish update authenticity or bind an update to an OS, architecture or package flavor. The package metadata is not `latest-linux.json` and must not be served as an updater manifest. Do not enable self-updates until signed metadata binds the intended Linux artifact fields, the installer rejects mismatches, and installation, rollback, and service behavior have been verified. Debian packages should be upgraded by their package manager.
