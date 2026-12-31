//! Where the player's frames come from on Linux: mpv's software renderer
//! (`MPV_RENDER_API_TYPE_SW`) draws each frame as `bgr0` into a tightly packed CPU buffer, which
//! is handed to Rune's `NativeSurface` (`push_bytes`) as BGRA. Rune has no Linux zero-copy video
//! import (it imports shared D3D textures on Windows and IOSurfaces on macOS only), so this is
//! the portable path: one CPU copy per frame, with decoding, scaling, colour conversion and tone
//! mapping still done by mpv (hardware decoding via `hwdec` still applies; mpv downloads the
//! frame to system memory).
//!
//! The same seam as `video.rs` / `video_mac.rs`: the view only knows the surface, and the player
//! only starts a source, gives it a size and drops it. `Snapshot` draws preview frames the same
//! way, so seek-bar previews look like the video.

use crate::player::sym;
use rune::native_surface::{ByteFrame, ColorInfo, Format};
use rune::NativeSurface;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

// mpv_render_param_type values (render.h).
const PARAM_INVALID: c_int = 0;
const PARAM_API_TYPE: c_int = 1;
const PARAM_SW_SIZE: c_int = 17;
const PARAM_SW_FORMAT: c_int = 18;
const PARAM_SW_STRIDE: c_int = 19;
const PARAM_SW_POINTER: c_int = 20;
/// mpv_render_update_flag: a new frame should be rendered.
const UPDATE_FRAME: u64 = 1;

#[repr(C)]
struct Param { ty: c_int, data: *mut c_void }

/// Rendering counters, for measuring.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub frames: u64,
    /// CPU time on the render thread per frame, in total (mpv's scaling/conversion included).
    pub render_ms: f64,
    /// Frames skipped because Rune was still busy (always 0 here: CPU frames never block).
    pub starved: u64,
    pub size: (u32, u32),
}

struct Shared {
    /// Target size in device pixels, `w << 32 | h`; 0 until the app lays the video out.
    size: AtomicU64,
    quit: AtomicBool,
    stats: Mutex<Stats>,
    /// Why the renderer couldn't start, if it couldn't.
    error: Mutex<Option<String>>,
}

/// Frames from mpv into `surface`. Drop it before the mpv core it was started on.
pub struct FrameSource {
    kick: SyncSender<()>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// mpv's core handle, used only to create the render context on the render thread.
struct Core(*mut c_void);
unsafe impl Send for Core {}

unsafe extern "C" fn on_update(data: *mut c_void) {
    // Never render here (mpv's thread, render API rules): wake the render thread instead.
    let _ = unsafe { &*(data as *const SyncSender<()>) }.try_send(());
}

/// Create mpv's software render context for `mpv` (an initialized core with `vo=libmpv`).
unsafe fn sw_context(mpv: *mut c_void) -> Result<*mut c_void, String> {
    let create: unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *mut Param) -> c_int = sym(b"mpv_render_context_create\0")?;
    let mut params = [
        Param { ty: PARAM_API_TYPE, data: c"sw".as_ptr() as *mut c_void },
        Param { ty: PARAM_INVALID, data: std::ptr::null_mut() },
    ];
    let mut render = std::ptr::null_mut();
    if unsafe { create(&mut render, mpv, params.as_mut_ptr()) } < 0 || render.is_null() {
        return Err("mpv's software renderer didn't start".into());
    }
    Ok(render)
}

/// Render one frame into `buf` (`w`×`h` `bgr0`, tightly packed), then set its alpha bytes to
/// opaque so Rune's BGRA path shows it. False when no new frame is ready.
unsafe fn draw_sw(render: *mut c_void, w: u32, h: u32, buf: &mut [u8], force: bool) -> bool {
    let Ok(update) = sym::<unsafe extern "C" fn(*mut c_void) -> u64>(b"mpv_render_context_update\0") else { return false };
    let Ok(draw) = sym::<unsafe extern "C" fn(*mut c_void, *mut Param) -> c_int>(b"mpv_render_context_render\0") else { return false };
    if !force && unsafe { update(render) } & UPDATE_FRAME == 0 { return false }
    let mut size: [c_int; 2] = [w as c_int, h as c_int];
    let mut stride: usize = w as usize * 4;
    let mut params = [
        Param { ty: PARAM_SW_SIZE, data: size.as_mut_ptr().cast() },
        Param { ty: PARAM_SW_FORMAT, data: c"bgr0".as_ptr() as *mut c_void },
        Param { ty: PARAM_SW_STRIDE, data: (&raw mut stride).cast() },
        Param { ty: PARAM_SW_POINTER, data: buf.as_mut_ptr().cast() },
        Param { ty: PARAM_INVALID, data: std::ptr::null_mut() },
    ];
    let status = unsafe { draw(render, params.as_mut_ptr()) };
    if status < 0 { return false }
    // bgr0 leaves the fourth byte undefined; Rune's BGRA conversion multiplies by alpha.
    for px in buf.chunks_exact_mut(4) { px[3] = 255 }
    true
}

impl FrameSource {
    /// Attach mpv's software renderer to `mpv` (an initialized core with `vo=libmpv`, before
    /// any file is loaded) and start pushing frames into `surface`. Returns at once; `load`
    /// (loading the file) runs on the render thread once the renderer is up. If it can't be set
    /// up, `error` says why.
    pub fn start(mpv: *mut c_void, surface: NativeSurface, load: impl FnOnce() + Send + 'static) -> FrameSource {
        let (kick, wake) = sync_channel(1);
        let shared = Arc::new(Shared { size: AtomicU64::new(0), quit: AtomicBool::new(false), stats: Mutex::new(Stats::default()),
            error: Mutex::new(None) });
        let (core, sh, k) = (Core(mpv), shared.clone(), kick.clone());
        let thread = std::thread::Builder::new().name("mpv-render".into()).spawn(move || {
            let core = core;
            match Renderer::new(core.0, k) {
                Ok(mut r) => {
                    load();
                    r.run(wake, sh, surface);
                }
                Err(e) => *sh.error.lock().unwrap() = Some(e),
            }
        });
        if let Err(e) = &thread { *shared.error.lock().unwrap() = Some(e.to_string()) }
        FrameSource { kick, shared, thread: thread.ok() }
    }

    pub fn error(&self) -> Option<String> { self.shared.error.lock().unwrap().clone() }

    /// Render at this many device pixels from the next frame (and redraw the current one).
    pub fn set_size(&self, w: u32, h: u32) {
        let v = (w as u64) << 32 | h as u64;
        if self.shared.size.swap(v, Ordering::Relaxed) != v { let _ = self.kick.try_send(()); }
    }

    pub fn stats(&self) -> Stats { *self.shared.stats.lock().unwrap() }
}

impl Drop for FrameSource {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
        let _ = self.kick.try_send(());
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

/// What lives on the render thread.
struct Renderer {
    render: *mut c_void,
    kick: *mut SyncSender<()>,
    frame_id: u64,
    size: (u32, u32),
    buf: Vec<u8>,
}

impl Renderer {
    fn new(mpv: *mut c_void, kick: SyncSender<()>) -> Result<Renderer, String> {
        unsafe {
            let render = sw_context(mpv)?;
            let set_update: unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void), *mut c_void) =
                sym(b"mpv_render_context_set_update_callback\0")?;
            let kick = Box::into_raw(Box::new(kick));
            set_update(render, on_update, kick.cast());
            Ok(Renderer { render, kick, frame_id: 0, size: (0, 0), buf: Vec::new() })
        }
    }

    fn run(&mut self, wake: Receiver<()>, shared: Arc<Shared>, surface: NativeSurface) {
        let mut last: Option<(u32, u32)> = None;
        while wake.recv().is_ok() && !shared.quit.load(Ordering::Relaxed) {
            let v = shared.size.load(Ordering::Relaxed);
            let (w, h) = ((v >> 32) as u32, v as u32);
            if w == 0 || h == 0 || w > 16384 || h > 16384 { continue }
            let resized = (w, h) != self.size;
            if resized {
                self.size = (w, h);
                self.buf = vec![0u8; w as usize * h as usize * 4];
                last = None;
            }
            let t = Instant::now();
            let got = unsafe { draw_sw(self.render, w, h, &mut self.buf, last != Some((w, h))) };
            if !got { continue }
            // Rune takes ownership of the bytes; mpv renders the next frame into a fresh buffer.
            let pixels = std::mem::take(&mut self.buf);
            self.buf = vec![0u8; w as usize * h as usize * 4];
            let frame = ByteFrame { width: w, height: h, format: Format::Bgra, color: ColorInfo::default(), planes: [pixels, Vec::new()] };
            self.frame_id += 1;
            if let Err(e) = surface.push_bytes(frame, self.frame_id) {
                eprintln!("video: {e}");
            }
            if self.size == (w, h) && got { last = Some((w, h)) }
            let mut s = shared.stats.lock().unwrap();
            s.render_ms += t.elapsed().as_secs_f64() * 1000.0;
            (s.frames, s.size) = (self.frame_id, (w, h));
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            // mpv's renderer goes first, then no more callbacks.
            if let Ok(free) = sym::<unsafe extern "C" fn(*mut c_void)>(b"mpv_render_context_free\0") { free(self.render) }
            drop(Box::from_raw(self.kick));
        }
    }
}

/// mpv's frames drawn small and read back on the CPU: seek-bar previews (preview.rs). The same
/// software renderer as the player's, so they look the same.
pub struct Snapshot {
    render: *mut c_void,
    size: (u32, u32),
    buf: Vec<u8>,
    image: Option<image::RgbaImage>,
}

impl Snapshot {
    /// mpv's renderer for core `mpv` (before it loads a file), drawing at `w`×`h`.
    pub fn new(mpv: *mut c_void, w: u32, h: u32) -> Result<Snapshot, String> {
        let render = unsafe { sw_context(mpv)? };
        Ok(Snapshot { render, size: (w, h), buf: vec![0u8; w as usize * h as usize * 4], image: None })
    }

    /// Draw mpv's frame if it has a new one; true if it did.
    pub fn pump(&mut self) -> bool {
        let (w, h) = self.size;
        if !unsafe { draw_sw(self.render, w, h, &mut self.buf, false) } { return false }
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        for (dst, src) in rgba.chunks_exact_mut(4).zip(self.buf.chunks_exact(4)) {
            dst[0] = src[2]; dst[1] = src[1]; dst[2] = src[0]; dst[3] = 255;
        }
        self.image = image::RgbaImage::from_raw(w, h, rgba);
        true
    }

    /// The frame drawn last, as RGBA.
    pub fn grab(&self) -> Option<image::RgbaImage> { self.image.clone() }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        unsafe {
            if let Ok(free) = sym::<unsafe extern "C" fn(*mut c_void)>(b"mpv_render_context_free\0") { free(self.render) }
        }
    }
}
