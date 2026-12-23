//! Two alternating image slots in one local MIT-SHM segment per authorized root.
use std::os::fd::AsRawFd;

use anyhow::{Context, Result, ensure};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::{ConnectionExt as _, NotifyMask},
        shm::ConnectionExt as _,
        xproto::{ConnectionExt as _, ImageFormat, ImageOrder, Screen, VisualClass},
    },
    rust_connection::RustConnection,
};

use crate::host::Frame;

pub(super) struct Image<'a> {
    conn: &'a RustConnection,
    root: u32,
    segment: u32,
    mapping: *mut libc::c_void,
    bytes: u32,
    previous: Option<u32>,
    pub width: u16,
    pub height: u16,
}

impl<'a> Image<'a> {
    pub fn new(conn: &'a RustConnection, screen: &Screen) -> Result<Self> {
        let setup = conn.setup();
        let visual = screen.allowed_depths.iter().flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == screen.root_visual).context("missing X11 root visual")?;
        ensure!(setup.image_byte_order == ImageOrder::LSB_FIRST
            && visual.class == VisualClass::TRUE_COLOR
            && (visual.red_mask, visual.green_mask, visual.blue_mask) == (0xff0000, 0xff00, 0xff)
            && setup.pixmap_formats.iter().any(|f| f.depth == screen.root_depth && f.bits_per_pixel == 32),
            "X11 capture requires an 8-bit BGRX TrueColor root");

        let root = screen.root;
        conn.randr_select_input(root, NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE | NotifyMask::OUTPUT_CHANGE)?.check()?;
        let geometry = conn.get_geometry(root)?.reply()?;
        let (width, height) = (geometry.width, geometry.height);
        let monitors = conn.randr_get_monitors(root, true)?.reply()?;
        ensure!(!monitors.monitors.is_empty(), "no active RandR outputs");
        ensure!(width > 0 && height > 0 && width <= i16::MAX as u16 && height <= i16::MAX as u16,
            "unsupported X11 root size {width}x{height}");
        let bytes = u32::from(width) * u32::from(height) * 4;
        ensure!(bytes <= 256 * 1024 * 1024, "X11 frame exceeds capture buffer limit");

        let version = conn.shm_query_version()?.reply()?;
        ensure!((version.major_version, version.minor_version) >= (1, 2), "MIT-SHM 1.2 required");
        let segment = conn.generate_id()?;
        let reply = conn.shm_create_segment(segment, 2 * bytes, false)?.reply()
            .context("cannot allocate a local MIT-SHM segment")?;
        let file: std::fs::File = reply.shm_fd.into();
        ensure!(file.metadata()?.len() >= 2 * u64::from(bytes), "short X11 capture segment");
        // SAFETY: the fd covers both requested slots. Closing it after mmap
        // leaves this read-only mapping valid until Drop.
        let mapping = unsafe { libc::mmap(std::ptr::null_mut(), 2 * bytes as usize,
            libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        if mapping == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error()).context("map X11 capture segment");
        }
        Ok(Self { conn, root, width, height, segment, mapping, bytes, previous: None })
    }

    pub fn capture(&mut self, refresh: bool, buffer: impl FnOnce() -> Vec<u8>) -> Result<Option<Frame>> {
        let width = u32::from(self.width);
        let height = u32::from(self.height);
        let stride = width as usize * 4;
        let len = self.bytes as usize;
        let offset = self.previous.map_or(0, |last| self.bytes - last);
        let reply = self.conn.shm_get_image(self.root, 0, 0, self.width, self.height,
            u32::MAX, ImageFormat::Z_PIXMAP.into(), self.segment, offset)?.reply()?;
        ensure!(reply.size as usize == len, "unexpected MIT-SHM row layout");
        // SAFETY: the GetImage reply completes the sole write to this slot. The other
        // holds the last queued image. Neither can change until the next &mut capture.
        let slots = unsafe { std::slice::from_raw_parts(self.mapping.cast::<u8>(), 2 * len) };
        let pixels = &slots[offset as usize..offset as usize + len];
        if !refresh && self.previous.is_some_and(|p| pixels == &slots[p as usize..p as usize + len]) {
            return Ok(None);
        }
        let mut bgra = crate::host::CaptureSink::pixels(buffer(), len);
        bgra[..len].copy_from_slice(pixels);
        self.previous = Some(offset);
        Ok(Some(Frame { width, height, stride, bgra }))
    }
}

impl Drop for Image<'_> {
    fn drop(&mut self) {
        // SAFETY: this is the complete mapping returned by mmap in new().
        unsafe { libc::munmap(self.mapping, 2 * self.bytes as usize) };
        let _ = self.conn.shm_detach(self.segment);
        let _ = self.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::xproto::{ChangeGCAux, CreateGCAux, Rectangle};

    #[test]
    #[ignore = "requires a disposable Xvfb with RC_TEST_XVFB matching DISPLAY"]
    fn static_copy_refresh_and_last_pixel() -> Result<()> {
        ensure!(std::env::var("RC_TEST_XVFB")? == std::env::var("DISPLAY")?, "not a disposable display");
        let (conn, screen) = RustConnection::connect(None)?;
        let screen = &conn.setup().roots[screen];
        let mut image = Image::new(&conn, screen)?;
        let root = screen.root;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().foreground(0))?.check()?;
        let pixel = Rectangle { x: image.width as i16 - 1, y: image.height as i16 - 1, width: 1, height: 1 };
        conn.poly_fill_rectangle(root, gc, &[pixel])?.check()?;
        let first = image.capture(false, Vec::new)?.expect("first image");
        assert_eq!((first.width, first.height), (u32::from(image.width), u32::from(image.height)));
        let visible = first.stride * first.height as usize;
        assert_eq!(&first.bgra[visible..], &[0; 16]);
        for _ in 0..60 {
            assert!(image.capture(false, || panic!("static image copied"))?.is_none());
        }
        assert_eq!(image.capture(true, Vec::new)?.unwrap().bgra, first.bgra, "refresh without repaint");
        for (color, bgr) in [(0x123456, [0x56, 0x34, 0x12]), (0, [0, 0, 0])] {
            conn.change_gc(gc, &ChangeGCAux::new().foreground(color))?.check()?;
            conn.poly_fill_rectangle(root, gc, &[pixel])?.check()?;
            let changed = image.capture(false, Vec::new)?.expect("one changed pixel");
            assert_eq!(&changed.bgra[visible - 4..visible - 1], &bgr);
            assert!(image.capture(false, || panic!("duplicate copied"))?.is_none());
        }
        let mut fresh = Image::new(&conn, screen)?;
        assert!(fresh.capture(false, Vec::new)?.is_some(), "new grant has no previous image");
        Ok(())
    }
}
