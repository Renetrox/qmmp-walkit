// SPDX-License-Identifier: GPL-3.0-or-later

//! Adaptación del host de referencia de Walkit para Qt 6 y el reproductor de Qmmp.
//! Todas las llamadas se realizan en el hilo de la interfaz.

mod host;
mod render;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{c_char, CStr, CString};
use std::io::{Cursor, Read};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use walkit::files::{self, LayeredFiles, MemoryFiles, SkinFiles};
use walkit::host::{Clock, SkinSetup};
use walkit::player::{AlbumArt, Player, Status, Track};
use walkit::SkinRuntime;

use host::{Assets, Host};

/// The screen the skin's scripts see, in layout pixels.
const VIEWPORT: (i32, i32) = (1440, 900);

/// The largest file read out of an archive, and the most read in all.
const MAX_ENTRY: u64 = 32 * 1024 * 1024;
const MAX_TOTAL: u64 = 128 * 1024 * 1024;

/// A loaded skin: the engine, what it shares with the renderer, and the last frame drawn.
pub struct WalkitSkin {
    runtime: SkinRuntime,
    last_theme: Option<String>,
    assets: Rc<RefCell<Assets>>,
    redraw: Rc<Cell<bool>>,
    frame: Vec<u32>,
    retained: std::collections::HashMap<walkit::host::WindowId, render::Retained>,
    verify: bool,
    ticks: u64,
    audit: bool,
    /// The size of the skin's windows as one stack when it opened, in layout pixels.
    natural: (i32, i32),
    /// Set when the engine panicked: the skin does nothing more.
    broken: bool,
}

impl WalkitSkin {
    fn open(
        bytes: Vec<u8>,
        file_name: &str,
        base: Option<Vec<u8>>,
        wasabi: Option<Vec<u8>>,
        fonts: MemoryFiles,
    ) -> Result<WalkitSkin, String> {
        let archive = unzip(bytes)?;
        // a classic skin lies over the classic base skin, a modern one over the wasabi base
        let under = if walkit::classic::is_classic(&archive) {
            base
        } else {
            wasabi
        };
        let under = under.map(unzip).transpose()?;
        // the engine and the host each read the files, so the host decodes wasabi-base/...
        // pictures and the stand-in fonts from under the skin too; the bytes are shared
        let layered = || -> Box<dyn SkinFiles> {
            let skin: Box<dyn SkinFiles> = match &under {
                Some(base) => Box::new(LayeredFiles::new(
                    Box::new(archive.clone()),
                    Box::new(base.clone()),
                )),
                None => Box::new(archive.clone()),
            };
            Box::new(WithFonts {
                skin,
                fonts: fonts.clone(),
            })
        };
        let assets = Rc::new(RefCell::new(Assets::new(layered())));
        let redraw = Rc::new(Cell::new(true));
        let host = Host {
            assets: assets.clone(),
            redraw: redraw.clone(),
        };
        let start = Instant::now();
        let clock: Clock = Rc::new(move || start.elapsed().as_millis() as i64);
        let player = Qmmp::default();
        // the folder name scripts know the skin by
        let name = Path::new(file_name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut runtime = SkinRuntime::new(
            layered(),
            Box::new(host),
            Box::new(player),
            SkinSetup {
                skin_name: name,
                host_actions: true,
                ..SkinSetup::default()
            },
            clock,
        );
        runtime.set_viewport(VIEWPORT.0, VIEWPORT.1);
        runtime.load();
        runtime.tick();
        let (w, h) = runtime.drawn_size();
        let natural = if w > 0 && h > 0 { (w, h) } else { (275, 116) };
        // then the windows are set out apart, each moved on its own as on Winamp's desktop;
        // they keep the spots the stack gave them
        let mut presentation = runtime.presentation();
        presentation.free_windows = true;
        presentation.viewport = VIEWPORT;
        runtime.set_presentation(&presentation);
        runtime.tick();
        if runtime.main_window().is_none() || w <= 0 || h <= 0 {
            return Err("Sin ventana principal".into());
        }
        eprintln!(
            "Walkit: {w}×{h}, {} scripts MAKI",
            runtime.inspect_scripts().len()
        );
        for sc in runtime.inspect_scripts() {
            eprintln!(
                "{}: {} ops, {} bindings, disabled={}",
                sc.id,
                sc.program.code.len(),
                sc.bindings.len(),
                sc.disabled
            );
            if std::env::var_os("WAL_TRACE").is_some() {
                for b in &sc.program.bindings {
                    if let (Some(m), Some(op)) = (
                        sc.program.methods.get(b.method),
                        sc.program.code.get(b.code_index),
                    ) {
                        eprintln!("{} 0x{:x} {}", sc.id, op.offset, m.name);
                    }
                }
            }
        }
        Ok(WalkitSkin {
            last_theme: None,
            runtime,
            assets,
            redraw,
            frame: Vec::new(),
            retained: Default::default(),
            ticks: 0,
            verify: std::env::var_os("WAL_VERIFY_FRAMES").is_some(),
            audit: std::env::var_os("WAL_AUDIO_AUDIT").is_some(),
            natural,
            broken: false,
        })
    }

    /// Sets the space the windows move in, in layout pixels.
    fn set_view(&mut self, w: i32, h: i32) {
        let mut presentation = self.runtime.presentation();
        if presentation.viewport != (w, h) {
            presentation.viewport = (w, h);
            self.runtime.set_presentation(&presentation);
            self.redraw.set(true);
        }
    }

    /// Draws a frame of `w` x `h` device pixels at `scale` into [`WalkitSkin::frame`].
    fn draw(&mut self, w: i32, h: i32, scale: i32) {
        let windows = self.runtime.draw_windows();
        self.frame.clear();
        self.frame.resize(w as usize * h as usize, 0);
        let mut canvas = render::Canvas {
            w,
            h,
            pixels: &mut self.frame,
        };
        render::draw(&mut canvas, &mut self.assets.borrow_mut(), &windows, scale);
        self.redraw.set(false);
        self.retained.clear();
    }
}

/// A skin's files with the stand-in fonts where the engine looks for them, at `fonts/`. A
/// file of the skin's own by the same path comes first.
struct WithFonts {
    skin: Box<dyn SkinFiles>,
    fonts: MemoryFiles,
}

impl SkinFiles for WithFonts {
    fn read(&self, path: &str) -> Option<Rc<[u8]>> {
        self.skin.read(path).or_else(|| self.fonts.read(path))
    }

    fn names(&self) -> Vec<String> {
        let mut names = self.skin.names();
        names.extend(self.fonts.names());
        names
    }
}

/// The files of a zip archive in memory. A skin zipped inside a folder has that folder
/// stripped.
fn unzip(bytes: Vec<u8>) -> Result<MemoryFiles, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut all = MemoryFiles::new();
    let mut names = Vec::new();
    let mut total = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        // the sizes an archive claims can lie: count what comes out
        let mut bytes = Vec::new();
        let read = entry
            .by_ref()
            .take(MAX_ENTRY + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())? as u64;
        if read > MAX_ENTRY {
            continue;
        }
        total += read;
        if total > MAX_TOTAL {
            return Err("the archive is too large".into());
        }
        all.insert(entry.name(), bytes);
        names.push(entry.name().to_string());
    }
    let folder = files::skin_folder(names.iter().map(String::as_str)).unwrap_or_default();
    Ok(all.in_folder(&folder))
}

/// The `.ttf` files in `dir`, as `fonts/<name>`: where the engine looks for the free fonts
/// that stand in for Arial and Tahoma.
fn read_fonts(dir: &Path) -> MemoryFiles {
    let mut fonts = MemoryFiles::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return fonts;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ttf"))
        {
            if let (Some(name), Ok(bytes)) = (path.file_name(), std::fs::read(&path)) {
                fonts.insert(&format!("fonts/{}", name.to_string_lossy()), bytes);
            }
        }
    }
    fonts
}

/// The `len` bytes at `ptr`, or `None` for a null pointer.
unsafe fn bytes(ptr: *const u8, len: usize) -> Option<Vec<u8>> {
    (!ptr.is_null()).then(|| std::slice::from_raw_parts(ptr, len).to_vec())
}

/// The C string at `ptr`, or an empty one for a null pointer.
unsafe fn string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }
}

/// The text of a panic's payload.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "the engine stopped".into())
}

/// Runs `f` on the skin at `skin` unless it broke before; a panic breaks it and gives
/// `fallback`.
unsafe fn with_skin<T>(
    skin: *mut WalkitSkin,
    fallback: T,
    f: impl FnOnce(&mut WalkitSkin) -> T,
) -> T {
    let Some(skin) = skin.as_mut() else {
        return fallback;
    };
    if skin.broken {
        return fallback;
    }
    match catch_unwind(AssertUnwindSafe(|| f(&mut *skin))) {
        Ok(v) => v,
        Err(payload) => {
            eprintln!("walkit: {}", panic_text(payload.as_ref()));
            skin.broken = true;
            fallback
        }
    }
}

/// Opens the skin archive (`.wsz` or `.wal`) of `skin_len` bytes at `skin`, named `name` (its
/// file name). `base` is a classic skin laid under a classic skin, `wasabi` a zip of Winamp's
/// wasabi folder laid under a modern one; either may be null. `fonts_dir` is a folder of the
/// stand-in fonts, or null. On failure it gives null and, when `error` is not null, a message
/// in `*error` to free with [`walkit_string_free`].
///
/// # Safety
/// The pointers are null or point at that many bytes, or at C strings.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_open(
    skin: *const u8,
    skin_len: usize,
    name: *const c_char,
    base: *const u8,
    base_len: usize,
    wasabi: *const u8,
    wasabi_len: usize,
    fonts_dir: *const c_char,
    error: *mut *mut c_char,
) -> *mut WalkitSkin {
    let result = catch_unwind(|| {
        let skin = bytes(skin, skin_len).ok_or("no skin")?;
        let fonts = if fonts_dir.is_null() {
            MemoryFiles::new()
        } else {
            read_fonts(Path::new(&string(fonts_dir)))
        };
        WalkitSkin::open(
            skin,
            &string(name),
            bytes(base, base_len),
            bytes(wasabi, wasabi_len),
            fonts,
        )
    })
    .unwrap_or_else(|payload| Err(panic_text(payload.as_ref())));
    match result {
        Ok(skin) => Box::into_raw(Box::new(skin)),
        Err(message) => {
            if !error.is_null() {
                *error = CString::new(message.replace('\0', " "))
                    .unwrap_or_default()
                    .into_raw();
            }
            std::ptr::null_mut()
        }
    }
}

/// Frees a skin [`walkit_skin_open`] gave.
///
/// # Safety
/// `skin` is null or a skin not freed before.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_free(skin: *mut WalkitSkin) {
    if !skin.is_null() {
        let skin = Box::from_raw(skin);
        if skin.verify {
            let stats = skin.runtime.stats();
            eprintln!(
                "WAL elapsed_ms={} ticks={} maki_timers={} layouts={}",
                skin.runtime.now(),
                skin.ticks,
                stats.timer_fires,
                stats.layout_passes
            );
        }
        let _ = catch_unwind(AssertUnwindSafe(move || drop(skin)));
    }
}

/// Frees a message [`walkit_skin_open`] gave.
///
/// # Safety
/// `text` is null or a message not freed before.
#[no_mangle]
pub unsafe extern "C" fn walkit_string_free(text: *mut c_char) {
    if !text.is_null() {
        drop(CString::from_raw(text));
    }
}

/// Runs the engine's timers and animations; true when the skin wants a new frame.
///
/// # Safety
/// `skin` is null or a live skin.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_tick(skin: *mut WalkitSkin) -> bool {
    with_skin(skin, false, |s| {
        s.ticks += 1;
        s.runtime.tick() || s.redraw.get()
    })
}

/// Milliseconds until the next MAKI timer, slide, ticker, or visual change.
/// A short poll remains for player metadata without an explicit Qt signal.
#[no_mangle]
pub unsafe extern "C" fn walkit_delay(skin: *mut WalkitSkin) -> i32 {
    with_skin(skin, 10, |s| {
        let now = s.runtime.now();
        s.runtime
            .next_due_at()
            .map_or(100, |t| (t - now).clamp(10, 100) as i32)
    })
}

/// The size the skin's windows took as one stack when it opened, in layout pixels: the least
/// room the app gives them.
///
/// # Safety
/// `skin` is null or a live skin; `w` and `h` point at ints.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_size(skin: *mut WalkitSkin, w: *mut i32, h: *mut i32) {
    let (sw, sh) = with_skin(skin, (275, 116), |s| s.natural);
    *w = sw;
    *h = sh;
}

/// Sets the space the windows move in, `w` x `h` layout pixels: the app's view. A window drags
/// anywhere in it.
///
/// # Safety
/// `skin` is null or a live skin.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_set_view(skin: *mut WalkitSkin, w: i32, h: i32) {
    with_skin(skin, (), |s| s.set_view(w.max(1), h.max(1)));
}

/// Draws a frame of `w` x `h` device pixels, `scale` device pixels per layout pixel, and
/// gives its pixels: `w * h` of them, rows top first, each `0x00RRGGBB`. They stay valid
/// until the next draw or until the skin is freed; null when the skin broke.
///
/// # Safety
/// `skin` is null or a live skin.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_draw(
    skin: *mut WalkitSkin,
    w: i32,
    h: i32,
    scale: i32,
) -> *const u32 {
    with_skin(skin, std::ptr::null(), |s| {
        s.draw(w.max(1), h.max(1), scale.max(1));
        s.frame.as_ptr()
    })
}

/// The mouse went down at `x`, `y` (layout pixels); `touch` numbers the press.
///
/// # Safety
/// `skin` is null or a live skin.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_pointer_down(
    skin: *mut WalkitSkin,
    x: i32,
    y: i32,
    touch: i32,
) {
    with_skin(skin, (), |s| s.runtime.pointer_down(x, y, touch));
}

/// The mouse moved to `x`, `y` while down.
///
/// # Safety
/// `skin` is null or a live skin.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_pointer_move(skin: *mut WalkitSkin, x: i32, y: i32) {
    with_skin(skin, (), |s| s.runtime.pointer_move(x, y));
}

/// The mouse went up at `x`, `y`.
///
/// # Safety
/// `skin` is null or a live skin.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_pointer_up(skin: *mut WalkitSkin, x: i32, y: i32) {
    with_skin(skin, (), |s| s.runtime.pointer_up(x, y));
}

/// A double click at `x`, `y`; `touch` numbers its press.
///
/// # Safety
/// `skin` is null or a live skin.
#[no_mangle]
pub unsafe extern "C" fn walkit_skin_double_click(
    skin: *mut WalkitSkin,
    x: i32,
    y: i32,
    touch: i32,
) {
    with_skin(skin, (), |s| s.runtime.double_tap(x, y, touch));
}

extern "C" {
    fn audio_frame(kind: i32, dst: *mut f32, count: i32) -> i32;
    fn qm(k: i32, v: i32) -> i32;
    fn caption(i: i32) -> *const c_char;
    fn wal_cover_info(w: *mut i32, h: *mut i32) -> u64;
    fn wal_cover_copy(revision: u64, dst: *mut u32, count: usize) -> bool;
    fn wal_track_tag(key: i32) -> *const c_char;
    fn wal_track_path() -> *const c_char;
    fn place(id: u32, x: i32, y: i32, w: i32, h: i32, fallback: bool, notification: bool);
    fn surface_pixels(id: u32, w: i32, h: i32) -> *mut u32;
    fn present(id: u32, x: i32, y: i32, w: i32, h: i32);
}
fn get(k: i32) -> i32 {
    unsafe { qm(k, 0) }
}
fn send(k: i32, v: i32) {
    unsafe {
        qm(k, v);
    }
}
fn label(i: i32) -> String {
    unsafe { string(caption(i)) }
}
/// Keep the Rust image (and its Rc identity) until Qt publishes a new
/// snapshot. Skin ticks and drawing then return cheap clones.
#[derive(Default)]
struct CoverCache {
    revision: Option<u64>,
    art: Option<AlbumArt>,
}

impl CoverCache {
    fn update(
        &mut self,
        revision: u64,
        w: i32,
        h: i32,
        copy: impl FnOnce(&mut [u32]) -> bool,
    ) -> Option<AlbumArt> {
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.art = None;
            if (1..=512).contains(&w) && (1..=512).contains(&h) {
                let mut pixels = vec![0; w as usize * h as usize];
                if copy(&mut pixels) {
                    self.art = Some(AlbumArt {
                        w,
                        h,
                        argb: Rc::from(pixels),
                    });
                }
            }
        }
        self.art.clone()
    }
}

#[derive(Default)]
struct Qmmp {
    cover: RefCell<CoverCache>,
}

#[cfg(test)]
mod cover_tests {
    use super::*;

    #[test]
    fn unchanged_revision_reuses_pixels_and_missing_cover_clears_old_art() {
        let mut cache = CoverCache::default();
        let first = cache.update(1, 2, 1, |pixels| {
            pixels.copy_from_slice(&[0xff112233, 0xff445566]);
            true
        }).unwrap();
        let same = cache.update(1, 2, 1, |_| panic!("unchanged image copied")).unwrap();
        assert!(Rc::ptr_eq(&first.argb, &same.argb));
        let next = cache.update(2, 1, 1, |pixels| {
            pixels[0] = 0xffabcdef;
            true
        }).unwrap();
        assert_eq!(&*next.argb, &[0xffabcdef]);
        assert!(cache.update(3, 0, 0, |_| panic!("empty image copied")).is_none());
        assert!(cache.update(3, 0, 0, |_| panic!("missing image copied again")).is_none());
    }

    #[test]
    fn invalid_dimensions_or_failed_copy_do_not_reuse_stale_art() {
        let mut cache = CoverCache::default();
        assert!(cache.update(1, 1, 1, |_| true).is_some());
        assert!(cache.update(2, 513, 1, |_| panic!("oversized image copied")).is_none());
        assert!(cache.update(3, 1, 1, |_| false).is_none());
        assert!(cache.update(4, 1, -1, |_| panic!("negative image copied")).is_none());
    }
}
fn samples(kind: i32, count: usize) -> Vec<f32> {
    let mut data = vec![0.0; count];
    let n = unsafe { audio_frame(kind, data.as_mut_ptr(), count as i32) };
    data.truncate(n as usize);
    data
}
impl Player for Qmmp {
    fn status(&self) -> Status {
        match get(0) {
            0 => Status::Playing,
            1 => Status::Paused,
            _ => Status::Stopped,
        }
    }
    fn position_ms(&self) -> i32 {
        get(1)
    }
    fn length_ms(&self) -> i32 {
        get(2)
    }
    fn title(&self) -> String {
        label(-1)
    }
    fn track_path(&self) -> String {
        unsafe { string(wal_track_path()) }
    }
    fn tags(&self) -> BTreeMap<String, String> {
        let fields = [
            "title", "artist", "albumartist", "album", "comment",
            "genre", "composer", "year", "track", "discnumber",
        ];
        let mut tags = BTreeMap::new();
        for (key, field) in fields.iter().enumerate() {
            let value = unsafe { string(wal_track_tag(key as i32)) };
            if !value.is_empty() {
                tags.insert((*field).to_string(), value);
            }
        }
        for (alias, field) in [
            ("album artist", "albumartist"), ("tracknumber", "track"),
            ("disc", "discnumber"), ("date", "year"),
        ] {
            if let Some(value) = tags.get(field).cloned() {
                tags.insert(alias.to_string(), value);
            }
        }
        tags
    }
    fn album_art(&self) -> Option<AlbumArt> {
        let (mut w, mut h) = (0, 0);
        let revision = unsafe { wal_cover_info(&mut w, &mut h) };
        self.cover.borrow_mut().update(revision, w, h, |pixels| {
            unsafe { wal_cover_copy(revision, pixels.as_mut_ptr(), pixels.len()) }
        })
    }
    fn bitrate_kbps(&self) -> i32 {
        get(3)
    }
    fn sample_rate_khz(&self) -> i32 {
        get(4)
    }
    fn channels(&self) -> i32 {
        get(5)
    }
    fn volume(&self) -> i32 {
        get(6)
    }
    fn set_volume(&mut self, v: i32) {
        send(7, v)
    }
    fn shuffle(&self) -> bool {
        get(8) != 0
    }
    fn set_shuffle(&mut self, v: bool) {
        send(9, v.into())
    }
    fn repeat(&self) -> bool {
        get(10) != 0
    }
    fn set_repeat(&mut self, v: bool) {
        send(11, v.into())
    }
    fn crossfade(&self) -> bool {
        false
    }
    fn set_crossfade(&mut self, _: bool) {}
    fn eq_enabled(&self) -> bool {
        get(12) != 0
    }
    fn set_eq_enabled(&mut self, v: bool) {
        send(13, v.into())
    }
    fn eq_bands(&self) -> Vec<i32> {
        (40..50).map(get).collect()
    }
    fn eq_preamp(&self) -> i32 {
        get(14)
    }
    fn set_eq_preamp(&mut self, v: i32) {
        send(15, v)
    }
    fn pan(&self) -> i32 {
        get(16)
    }
    fn set_pan(&mut self, v: i32) {
        send(17, v)
    }
    fn play(&mut self) {
        send(18, 0)
    }
    fn pause(&mut self) {
        send(19, 0)
    }
    fn stop(&mut self) {
        send(20, 0)
    }
    fn next(&mut self) {
        send(21, 0)
    }
    fn previous(&mut self) {
        send(22, 0)
    }
    fn eject(&mut self) {
        send(23, 0)
    }
    fn seek_to(&mut self, v: i32) {
        send(24, v)
    }
    fn set_eq_band(&mut self, b: i32, v: i32) {
        if (0..10).contains(&b) {
            send(50 + b, v)
        }
    }
    fn tracks(&self) -> Vec<Track> {
        (0..get(25))
            .map(|i| Track {
                title: label(i),
                length_ms: unsafe { qm(26, i) },
            })
            .collect()
    }
    fn track_index(&self) -> i32 {
        get(27)
    }
    fn play_track(&mut self, i: i32) {
        send(28, i)
    }
    fn spectrum(&self) -> Vec<f32> {
        samples(0, 75)
    }
    fn waveform(&self) -> Vec<f32> {
        samples(1, 576)
    }
    fn vu(&self) -> (i32, i32) {
        let pair = unsafe { audio_frame(2, std::ptr::null_mut(), 0) };
        (pair & 255, (pair >> 8) & 255)
    }
}
#[no_mangle]
pub unsafe extern "C" fn paint_all(s: *mut WalkitSkin) {
    with_skin(s, (), |s| {
        let wins = s.runtime.draw_changed_windows();
        let ids = s.runtime.drawn_window_ids();
        if s.audit {
            let player = s.runtime.player();
            let bands = player.spectrum();
            let wave = player.waveform();
            let (l, r) = player.vu();
            let peak = bands.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
            let pixels = wins
                .iter()
                .flat_map(|(_, win)| win.cmds.iter())
                .filter_map(|cmd| match cmd {
                    walkit::draw::DrawCmd::Pixels {
                        argb,
                        stable: false,
                        ..
                    } => Some(argb.iter().fold(0u32, |h, p| h.rotate_left(3) ^ p)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            eprintln!(
                "AUDIO {} {} {} {} {} {} {:.5} {:.5} {:?}",
                player.position_ms(),
                bands.len(),
                wave.len(),
                l,
                r,
                peak.map_or(0, |p| p.0),
                peak.map_or(0., |p| *p.1),
                wave.iter().copied().map(f32::abs).fold(0., f32::max),
                pixels
            );
        }
        // changed_windows excludes unchanged panes. Keep those alive and
        // handle placement independently, even for a pure drag.
        s.retained.retain(|id, _| ids.contains(id));
        for id in ids {
            let r = s.runtime.window_rect(id);
            if (1..=4096).contains(&r.width) && (1..=4096).contains(&r.height) {
                let fallback = s.runtime.is_playlist_fallback(id);
                if std::env::var_os("WAL_PLAYLIST_AUDIT").is_some()
                    && s.runtime.playlist_window() == Some(id)
                    && !s.retained.contains_key(&id)
                {
                    let info = s.runtime.window_info(id);
                    eprintln!("Walkit playlist container={} layout={} fallback={}",
                        info.container, info.layout, fallback);
                }
                place(id.0, r.left, r.top, r.width, r.height,
                    fallback, s.runtime.is_notification_window(id));
            } else {
                s.retained.remove(&id);
            }
        }
        for (id, win) in wins {
            let r = win.rect;
            if !(1..=4096).contains(&r.width) || !(1..=4096).contains(&r.height) {
                continue;
            }
            let ptr = surface_pixels(id.0, r.width, r.height);
            if ptr.is_null() {
                s.retained.remove(&id);
                continue;
            }
            // Qt detaches its QImage before returning the writable rows. The
            // exclusive borrow ends before queuing any QWidget update.
            let dirty = {
                let pixels = std::slice::from_raw_parts_mut(ptr, (r.width * r.height) as usize);
                let mut canvas = render::Canvas {
                    w: r.width,
                    h: r.height,
                    pixels,
                };
                s.retained.entry(id).or_default().update(
                    &mut canvas,
                    &mut s.assets.borrow_mut(),
                    win.cmds,
                    s.verify,
                )
            };
            if dirty.width > 0 && dirty.height > 0 {
                present(id.0, dirty.left, dirty.top, dirty.width, dirty.height);
            }
        }
        s.redraw.set(false);
    })
}
#[no_mangle]
pub unsafe extern "C" fn event_in(s: *mut WalkitSkin, id: u32, k: i32, x: i32, y: i32, n: i32) {
    with_skin(s, (), |s| {
        let id = walkit::host::WindowId(id);
        let rt = &mut s.runtime;
        match k {
            8 => rt.set_pointer_modifiers(x != 0, y != 0),
            9 => rt.show_playlist_row(n),
            11 => {
                if !rt.activate_playlist_button() {
                    eprintln!("Walkit: no visible playlist button");
                }
            }
            10 => {
                if !rt.scroll_in(id, x, y, n) {
                    return;
                }
            }
            0 => rt.pointer_down_in(id, x, y, n),
            1 => rt.pointer_move_in(id, x, y),
            2 => rt.pointer_up_in(id, x, y),
            3 => rt.pointer_hover_in(id, x, y),
            4 => rt.pointer_leave(),
            5 => rt.double_tap_in(id, x, y, n),
            6 => {
                rt.toggle_playlist();
            }
            7 => {
                rt.close_window_by_id(id);
            }
            _ => (),
        }
        s.redraw.set(true);
    })
}

/// The linked player zoom in integer percent, zero until the user chooses it.
#[no_mangle]
pub unsafe extern "C" fn wal_linked_scale_percent(s: *mut WalkitSkin) -> i32 {
    with_skin(s, 0, |s| s.runtime.linked_window_scale()
        .map_or(0, |scale| (scale * 100.0).round() as i32))
}

#[no_mangle]
pub unsafe extern "C" fn wal_set_linked_scale_percent(s: *mut WalkitSkin, percent: i32) -> bool {
    if !(25..=300).contains(&percent) {
        return false;
    }
    with_skin(s, false, |s| {
        if !s.runtime.set_linked_window_scale(percent as f32 / 100.0) {
            return false;
        }
        // The retained renderer normally notices the changed surface size.
        // Invalidate cached draw lists once, also for very small windows whose
        // rounded pixel extent might happen to be unchanged.
        s.retained.clear();
        s.redraw.set(true);
        true
    })
}

#[no_mangle]
pub unsafe extern "C" fn wal_select_theme(s: *mut WalkitSkin, name: *const c_char) {
    with_skin(s, (), |s| {
        s.runtime.select_color_theme(&string(name));
        s.redraw.set(true);
    });
}

#[no_mangle]
pub unsafe extern "C" fn wal_changed_theme(s: *mut WalkitSkin) -> *mut c_char {
    with_skin(s, std::ptr::null_mut(), |s| {
        let name = s.runtime.color_theme();
        if name == s.last_theme.as_deref() {
            return std::ptr::null_mut();
        }
        s.last_theme = name.map(str::to_owned);
        CString::new(name.unwrap_or_default()).map_or(std::ptr::null_mut(), CString::into_raw)
    })
}

#[no_mangle]
pub unsafe extern "C" fn wal_desktop_state(s: *mut WalkitSkin, active: bool, minimized: bool) {
    with_skin(s, (), |s| {
        s.runtime.set_app_active(active);
        s.runtime.set_app_minimized(minimized);
    });
}

#[no_mangle]
pub unsafe extern "C" fn wal_notification_visible(s: *mut WalkitSkin) -> bool {
    with_skin(s, false, |s| s.runtime.notification_visible())
}

// Use the runtime's existing Config attributes rather than duplicating skin settings.
#[no_mangle]
pub unsafe extern "C" fn wal_has_skin_options(s: *mut WalkitSkin) -> bool {
    with_skin(s, false, |s| !s.runtime.skin_options().entries.is_empty())
}

#[no_mangle]
pub unsafe extern "C" fn wal_show_skin_options(s: *mut WalkitSkin) {
    use walkit::host::{MenuItem, OptionEntry, OptionKey, SkinMenu};
    fn menu(entries: Vec<OptionEntry>, keys: &mut Vec<OptionKey>) -> SkinMenu {
        SkinMenu {
            items: entries.into_iter().map(|entry| match entry {
                OptionEntry::Separator => MenuItem::Separator,
                OptionEntry::Submenu { text, entries } => MenuItem::Submenu {
                    text, menu: menu(entries, keys),
                },
                OptionEntry::Toggle { key, text, checked, .. } => {
                    keys.push(key);
                    MenuItem::Command { id: keys.len() as i32, text, checked, disabled: false }
                }
            }).collect(),
        }
    }
    with_skin(s, (), |s| {
        let mut keys = Vec::new();
        let popup = menu(s.runtime.skin_options().entries, &mut keys);
        if popup.items.is_empty() {
            return;
        }
        let selected = host::popup(&popup);
        if selected > 0 {
            if let Some(key) = keys.get(selected as usize - 1) {
                s.runtime.toggle_skin_option(key);
                s.redraw.set(true);
            }
        }
    });
}

#[no_mangle]
pub unsafe extern "C" fn wal_playlist_window(s: *mut WalkitSkin, id: u32) -> bool {
    with_skin(s, false, |s| {
        s.runtime.playlist_window() == Some(walkit::host::WindowId(id))
    })
}
#[no_mangle]
pub unsafe extern "C" fn wal_sync_rows(s: *mut WalkitSkin, rows: *const i32, n: usize) {
    with_skin(s, (), |s| {
        let selected = if n == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(rows, n)
        };
        s.runtime.set_classic_playlist_selection(selected);
        s.redraw.set(true);
    })
}

// Read only the requested member. Listing installed skins never executes MAKI.
#[no_mangle]
pub unsafe extern "C" fn wal_member(
    data: *const u8,
    len: usize,
    path: *const c_char,
    out: *mut std::ffi::c_void,
) -> bool {
    extern "C" {
        fn wal_copy_member(out: *mut std::ffi::c_void, p: *const u8, len: usize);
    }
    catch_unwind(AssertUnwindSafe(|| -> Option<()> {
        let mut zip =
            zip::ZipArchive::new(Cursor::new(std::slice::from_raw_parts(data, len))).ok()?;
        let folder = files::skin_folder(zip.file_names())?;
        let name = folder + &files::normalize(&string(path));
        let i = zip.file_names().position(|n| files::normalize(n) == name)?;
        let mut buf = Vec::new();
        let cap = 8 * 1024 * 1024;
        zip.by_index(i)
            .ok()?
            .take(cap + 1)
            .read_to_end(&mut buf)
            .ok()?;
        if buf.len() as u64 > cap {
            return None;
        }
        wal_copy_member(out, buf.as_ptr(), buf.len());
        Some(())
    }))
    .ok()
    .flatten()
    .is_some()
}
