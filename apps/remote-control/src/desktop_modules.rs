// Desktop-only modules are declared at crate root alongside the shared node.
#[cfg(feature = "desktop")]
#[cfg_attr(target_os = "macos", path = "mac/agent_gui.rs")]
#[cfg_attr(target_os = "linux", path = "linux/agent_gui.rs")]
mod agent_gui;
mod audio;
#[cfg(windows)]
mod capture;
#[cfg(win_mac_desktop)]
mod cli;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/consent.rs")]
mod consent;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/ctlbar.rs")]
mod ctlbar;
#[cfg_attr(target_os = "macos", path = "mac/clipboard.rs")]
#[cfg_attr(target_os = "linux", path = "linux/clipboard.rs")]
mod clipboard;
mod clipfiles;
mod clipsync;
#[cfg(windows)]
mod ccd;
#[cfg_attr(target_os = "macos", path = "mac/cursor.rs")]
#[cfg_attr(target_os = "linux", path = "linux/cursor.rs")]
mod cursor;
#[cfg(windows)]
mod decode;
#[cfg(win_mac_desktop)]
mod deploy;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/desktop.rs")]
mod desktop;
#[cfg(windows)]
mod desktop_icons;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/encode.rs")]
mod encode;
#[cfg_attr(target_os = "macos", path = "mac/gamepad.rs")]
#[cfg_attr(target_os = "linux", path = "linux/gamepad.rs")]
mod gamepad;
#[cfg(any(windows, target_os = "macos"))]
mod gamepad_viewer;
#[cfg(windows)]
mod gdi;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/enctest.rs")]
mod enctest;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod hdr;
#[cfg_attr(target_os = "linux", path = "linux/host.rs")]
mod host;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "mac/ime_target.rs")]
pub(crate) mod ime_target;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/inject.rs")]
mod inject;
mod input_guard;
#[cfg_attr(target_os = "macos", path = "mac/install.rs")]
#[cfg_attr(target_os = "linux", path = "linux/install.rs")]
mod install;
mod keys;
pub(crate) use crate::store::hotkeys;
mod mac_keys;
mod lobby;
mod lossim;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/mf.rs")]
mod mf;
#[cfg_attr(target_os = "macos", path = "mac/monitors.rs")]
#[cfg_attr(target_os = "linux", path = "linux/monitors.rs")]
mod monitors;
#[cfg(windows)]
mod nv12;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/pipeline.rs")]
mod pipeline;
#[cfg(win_mac_desktop)]
mod pipeline_core;
#[cfg_attr(target_os = "macos", path = "mac/power.rs")]
#[cfg_attr(target_os = "linux", path = "linux/power.rs")]
mod power;
#[cfg(windows)]
mod present;
mod popout_link;
#[cfg_attr(target_os = "macos", path = "mac/privacy.rs")]
#[cfg_attr(target_os = "linux", path = "linux/privacy.rs")]
mod privacy;
#[cfg(windows)]
mod qsv;
mod quality;
#[cfg(windows)]
mod snapshot;
#[cfg_attr(target_os = "macos", path = "mac/toolbar.rs")]
#[cfg_attr(target_os = "linux", path = "linux/toolbar.rs")]
mod toolbar;
#[cfg(windows)]
mod torgb;
mod trace;
mod uni_demux;
mod update;
#[cfg_attr(target_os = "macos", path = "mac/vdisplay.rs")]
#[cfg_attr(target_os = "linux", path = "linux/vdisplay.rs")]
mod vdisplay;
#[cfg_attr(target_os = "macos", path = "mac/vdisplay_driver.rs")]
#[cfg_attr(target_os = "linux", path = "linux/vdisplay_driver.rs")]
mod vdisplay_driver;
mod video_rx;
mod video_tx;
mod view;
#[cfg(windows)]
mod vp;
#[cfg(all(test, windows))]
mod display_matrix_tests;
#[cfg(all(test, windows, has_local_stress))]
#[path = "../../../tools/stress/fullstack_stress_tests.rs"]
mod fullstack_stress_tests;
#[cfg(all(test, windows, has_local_weak_net))]
#[path = "../../../tools/stress/weak_net_tests.rs"]
mod weak_net_tests;
#[cfg(windows)]
mod wgc;
#[cfg_attr(target_os = "macos", path = "mac/window.rs")]
#[cfg_attr(target_os = "linux", path = "linux/window.rs")]
mod window;
#[cfg(win_mac_desktop)]
#[cfg_attr(target_os = "macos", path = "mac/winlist.rs")]
mod winlist;
#[cfg_attr(target_os = "macos", path = "mac/wlan.rs")]
#[cfg_attr(target_os = "linux", path = "linux/wlan.rs")]
mod wlan;
#[cfg(target_os = "linux")]
#[path = "linux/codec.rs"]
mod codec;
#[cfg(target_os = "linux")]
#[path = "linux/input.rs"]
mod input;
#[cfg(target_os = "linux")]
#[path = "linux/keys.rs"]
mod linux_keys;
#[cfg(target_os = "linux")]
#[path = "linux/sound.rs"]
mod sound;
#[cfg(target_os = "linux")]
#[path = "linux/unlock.rs"]
mod unlock;
#[cfg(target_os = "linux")]
#[path = "linux/wayland.rs"]
mod wayland;
#[cfg(target_os = "linux")]
#[path = "linux/winit_util.rs"]
mod winit_util;
#[cfg(target_os = "linux")]
#[path = "linux/x11.rs"]
mod x11;
#[cfg(windows)]
mod yuv444;
/// macOS plumbing shared by the `mac/` modules (Objective-C, CoreFoundation, CoreGraphics helpers).
#[cfg(target_os = "macos")]
#[path = "mac/sys.rs"]
mod macsys;
/// CoreMedia / CoreVideo / VideoToolbox declarations (encoder and viewer).
#[cfg(target_os = "macos")]
#[path = "mac/media.rs"]
mod macmedia;
/// ScreenCaptureKit: the host's picture and sound.
#[cfg(target_os = "macos")]
#[path = "mac/sck.rs"]
mod macsck;
/// Core Audio Process Tap (macOS 14.2+): pre-volume, pre-mute system sound capture.
#[cfg(target_os = "macos")]
#[path = "mac/tap.rs"]
mod mactap;
/// VideoToolbox decoding for the viewer.
#[cfg(target_os = "macos")]
#[path = "mac/decode.rs"]
mod macdecode;
/// The viewer's AppKit window.
#[cfg(target_os = "macos")]
#[path = "mac/viewer.rs"]
mod macviewer;
/// macOS lock-screen auto-unlock executor and per-peer rate limiter.
#[cfg(target_os = "macos")]
#[path = "mac/unlock.rs"]
mod mac_unlock;
