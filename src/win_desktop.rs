//! Windows: she has one small see-through window of her own, just large enough for her, that's always in
//! front and goes wherever she goes. She's drawn on the graphics card and handed to Windows as a picture
//! with transparency (a "layered window"), so clicks beside her go to whatever is behind.
//! All monitors share one world, as on Linux: metres, x right, y up.

use crate::anim::{self, Part};
use crate::brain::{Brain, Placement, Region, Surface};
use crate::kwin::{self, wide};
use crate::link::{Msg, Resize, Snapshot};
use crate::model::Model;
use crate::render::Renderer;
use crate::rig::Rig;
use crate::stage::{debug, lay_out, map_parts, set_identity, Y_REF};
use crate::status::Shared;
use crate::Options;
use anyhow::{anyhow, Result};
use glam::{Quat, Vec2};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What the mouse did to her window.
enum Mouse {
    Press,
    Release,
    Pet,
}

thread_local! {
    static MOUSE: RefCell<Vec<Mouse>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn on_message(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let say = |e: Mouse| MOUSE.with(|q| q.borrow_mut().push(e));
    match m {
        WM_LBUTTONDOWN => {
            // (she's told about the mouse from now on, wherever it goes)
            SetCapture(w);
            say(Mouse::Press);
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            say(Mouse::Release);
        }
        // something took the mouse away: she's let go of
        WM_CAPTURECHANGED => say(Mouse::Release),
        WM_RBUTTONDOWN => say(Mouse::Pet),
        // whoever is being typed in stays in front
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_CLOSE => {}
        _ => return DefWindowProcW(w, m, wp, lp),
    }
    0
}

/// Her window, and the picture Windows shows in it.
struct Pane {
    window: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    size: (u32, u32),
    shown: bool,
    raised: Instant,
}

impl Pane {
    fn new() -> Result<Pane> {
        // SAFETY: an ordinary window; the names outlive the calls
        unsafe {
            let (name, me) = (wide("Deskmate"), GetModuleHandleW(std::ptr::null()));
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me, lpszClassName: name.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), ..Default::default() });
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let window = CreateWindowExW(ex, name.as_ptr(), wide("Deskmate").as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), me, std::ptr::null());
            if window.is_null() {
                return Err(anyhow!("Windows didn't give her a window ({})", std::io::Error::last_os_error()));
            }
            Ok(Pane { window, dc: CreateCompatibleDC(null_mut()), bitmap: null_mut(), bits: null_mut(), size: (0, 0), shown: false, raised: Instant::now() })
        }
    }

    /// Room for a picture of at least this size.
    fn grow(&mut self, w: u32, h: u32) -> Result<()> {
        if w <= self.size.0 && h <= self.size.1 {
            return Ok(());
        }
        let (w, h) = (w.max(self.size.0).div_ceil(128) * 128, h.max(self.size.1).div_ceil(128) * 128);
        // (a negative height: the top row first)
        let head = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..Default::default() };
        let info = BITMAPINFO { bmiHeader: head, ..Default::default() };
        let mut bits = null_mut();
        // SAFETY: the old picture is let go of only once the new one has taken its place
        unsafe {
            let b = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if b.is_null() || bits.is_null() {
                return Err(anyhow!("no memory for a picture of {w} x {h}"));
            }
            SelectObject(self.dc, b);
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            (self.bitmap, self.bits, self.size) = (b, bits as *mut u8, (w, h));
        }
        Ok(())
    }

    /// Take over a freshly drawn picture (`stride` bytes from one row to the next).
    fn fill(&mut self, w: u32, h: u32, from: &[u8], stride: usize) {
        let row = w as usize * 4;
        for y in 0..h as usize {
            // SAFETY: `grow` made room for at least w x h
            let to = unsafe { std::slice::from_raw_parts_mut(self.bits.add(y * self.size.0 as usize * 4), row) };
            to.copy_from_slice(&from[y * stride..y * stride + row]);
        }
    }

    /// Show the picture, its top left corner at (x, y) on the desktop.
    fn show(&mut self, x: i32, y: i32, w: u32, h: u32) {
        let (at, size, from) = (POINT { x, y }, SIZE { cx: w as i32, cy: h as i32 }, POINT { x: 0, y: 0 });
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        // SAFETY: everything pointed to is there until the call is done
        unsafe {
            GdiFlush();
            UpdateLayeredWindow(self.window, null_mut(), &at, &size, self.dc, &from, 0, &blend, ULW_ALPHA);
            if !self.shown {
                ShowWindow(self.window, SW_SHOWNOACTIVATE);
                self.shown = true;
            }
            // (others put themselves in front, too)
            if self.raised.elapsed().as_secs_f32() > 1.0 {
                self.raised = Instant::now();
                SetWindowPos(self.window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    fn hide(&mut self) {
        if std::mem::take(&mut self.shown) {
            // SAFETY: our own window
            unsafe { ShowWindow(self.window, SW_HIDE) };
        }
    }
}

struct App {
    pane: Pane,
    renderer: Option<Renderer>,
    model: Model,
    rig: Rig,
    met: anim::Metrics,
    brain: Option<Brain>,
    part_of_node: Vec<Option<Part>>,
    expr_ids: Vec<Option<usize>>,
    ppm: f32,
    snapshot: Snapshot,
    looked: Instant,
    /// the monitors: x, y, width, height
    rects: Vec<(f64, f64, f64, f64)>,
    surfaces: Vec<Surface>,
    regions: Vec<Region>,
    last: Instant,
    pressed: bool,
    body_rot: Quat,
    pet_hand: crate::pethand::PetHand,
    ears: crate::ears::Ears,
    exit: bool,
    shared: Shared,
    totals: crate::stats::Totals,
    cpu: crate::stats::Cpu,
    started: Instant,
    stats_t: Instant,
    save_t: Instant,
    frames: u32,
    work: f32,
    gpu_name: String,
    pending_toggle: bool,
    /// draw her less often while a game fills the screen
    ease: bool,
    tx: Sender<Msg>,
    /// counts the times the graphics card was set up, so a loss is only seen to once
    gpu_seq: u32,
    /// avatars and pictures loaded in the background arrive here
    loaded: Sender<Loaded>,
    arrivals: Receiver<Loaded>,
    /// counts avatar requests, so that only the latest one is used
    avatar_seq: u32,
    sharpening: bool,
    change: Option<Change>,
    opts: Options,
}

/// One avatar on her way off, another on her way in.
struct Change {
    ready: Option<(PathBuf, Model, Option<Renderer>)>,
    /// she was hidden (or got hidden meanwhile): change, but stay hidden
    stay_hidden: bool,
}

enum Loaded {
    Avatar(u32, PathBuf, Result<(Model, Option<Renderer>)>),
    /// the same avatar with sharper pictures, for the card with this number
    Sharper(u32, PathBuf, Result<Renderer>),
    /// after the card was lost: a new one, set up
    Again(u32, Result<(Renderer, String)>),
}

/// Four bytes a pixel in the order Windows has them.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

fn load(path: &Path) -> Result<Model> {
    let mut m = crate::model::load(&path.to_string_lossy())?;
    crate::pethand::add_to_model(&mut m);
    Ok(m)
}

/// Find a graphics card and get her ready on it: by way of Vulkan if the computer has it, else DirectX, and
/// if need be without a card at all, slowly. Whichever it is has to show that it can draw her first.
fn set_up_gpu(model: &Model, px_per_m: f32, tx: Sender<Msg>, seq: u32) -> Result<(Renderer, String)> {
    let ways = match wgpu::Backends::from_env() {
        Some(b) => vec![(b, false), (b, true)],
        None => vec![(wgpu::Backends::VULKAN, false), (wgpu::Backends::DX12, false), (wgpu::Backends::DX12, true)],
    };
    let mut why = anyhow!("no graphics card she can be drawn on. Updating the graphics card's driver may help");
    for (backends, slow) in ways {
        match try_gpu(backends, slow, model, px_per_m, &tx, seq) {
            Ok(Some(r)) => {
                eprintln!("gpu: {}", r.1);
                return Ok(r);
            }
            Ok(None) => {}
            Err(e) => {
                eprintln!("gpu: not by way of {backends:?}: {e:#}");
                why = e.context("she couldn't be drawn on this computer's graphics card. Updating its driver may help");
            }
        }
    }
    Err(why)
}

/// One way of drawing her. None: this computer doesn't have it.
fn try_gpu(backends: wgpu::Backends, slow: bool, model: &Model, px_per_m: f32, tx: &Sender<Msg>, seq: u32) -> Result<Option<(Renderer, String)>> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    let wish = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::LowPower, force_fallback_adapter: slow, compatible_surface: None, apply_limit_buckets: false };
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wish)) else { return Ok(None) };
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu && !slow {
        return Ok(None);
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&crate::render::device_wants(&adapter)))?;
    let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::Internal, wgpu::ErrorFilter::OutOfMemory].map(|f| device.push_error_scope(f));
    // a first picture, as she was modelled: there has to be something on it
    let made = Renderer::new(device.clone(), queue, FORMAT, model, px_per_m).and_then(|mut r| {
        let mut rig = Rig::new(model);
        rig.update_world(model);
        rig.prepare(model, false);
        let (lo, hi) = rig.bounds();
        let (w, h) = (((hi.x - lo.x) * px_per_m) as u32 + 1, ((hi.y - lo.y) * px_per_m) as u32 + 1);
        let mut seen = 0usize;
        r.read_back((w, h), lo.x, hi.y, &rig, model, px_per_m, 1.0, |b, _| seen = b.chunks_exact(4).filter(|p| p[3] > 200 && p[..3].iter().any(|c| *c > 20)).count())?;
        if seen < 200 { Err(anyhow!("the picture stayed empty")) } else { Ok(r) }
    });
    for s in scopes.into_iter().rev() {
        if let Some(e) = pollster::block_on(s.pop()) {
            return Err(anyhow!("{e}"));
        }
    }
    let r = made?;
    let tx = tx.clone();
    device.set_device_lost_callback(move |why, text| {
        eprintln!("gpu: {why:?} {text}");
        let _ = tx.send(Msg::GpuLost(seq));
    });
    device.on_uncaptured_error(std::sync::Arc::new(|e| eprintln!("gpu: {e}")));
    // test aid, as on Linux: MEDEA_LOSE_GPU=8 loses the card after 8 seconds
    if let (Some(s), 0) = (std::env::var("MEDEA_LOSE_GPU").ok().and_then(|v| v.parse().ok()), seq) {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(s));
            device.destroy();
        });
    }
    Ok(Some((r, format!("{} ({:?})", info.name, info.backend))))
}

pub fn run(mut opts: Options) -> Result<()> {
    if kwin::is_running() {
        return Err(anyhow!("She's already running: look for her icon at the right end of the taskbar (it may be behind the little arrow)."));
    }
    // SAFETY: said before there's any window. Without it Windows would blur her on large monitors
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut model = match load(Path::new(&opts.model)) {
        Ok(m) => m,
        Err(e) => {
            let medea = crate::avatars::medea();
            if medea == Path::new(&opts.model) {
                return Err(e);
            }
            eprintln!("couldn't load {}: {e:#} — starting as Medea instead", opts.model);
            opts.model = medea.to_string_lossy().into_owned();
            load(&medea)?
        }
    };
    let snapshot = kwin::look();
    suit_screen(&mut opts, &snapshot);
    let ppm = opts.height_px / model.height;
    let rig = Rig::new(&model);
    let met = anim::metrics(&model, &rig);
    let (tx, rx) = channel::<Msg>();
    let (renderer, gpu_name) = set_up_gpu(&model, ppm, tx.clone(), 0)?;
    model.free_textures();
    let shared: Shared = Default::default();
    set_identity(&shared, Path::new(&opts.model), &model);
    crate::stage::restore_icon(&shared);
    crate::update::start(tx.clone(), shared.clone());
    crate::tray::start(tx.clone(), shared.clone());
    let (loaded, arrivals) = channel();
    let now = Instant::now();
    let mut app = App {
        pane: Pane::new()?,
        renderer: Some(renderer),
        part_of_node: map_parts(&model),
        expr_ids: anim::EXPRS.iter().map(|e| model.blendshape(e)).collect(),
        pet_hand: crate::pethand::PetHand::new(&model),
        model,
        rig,
        met,
        brain: None,
        ppm,
        snapshot,
        looked: now,
        rects: Vec::new(),
        surfaces: Vec::new(),
        regions: Vec::new(),
        last: now,
        pressed: false,
        body_rot: Quat::IDENTITY,
        ears: crate::ears::Ears::new(),
        exit: false,
        shared,
        totals: crate::stats::Totals::load(),
        cpu: crate::stats::Cpu::new(),
        started: now,
        stats_t: now,
        save_t: now,
        frames: 0,
        work: 0.0,
        gpu_name,
        pending_toggle: false,
        ease: crate::stats::Settings::load().ease_in_games.unwrap_or(true),
        tx,
        gpu_seq: 0,
        loaded,
        arrivals,
        avatar_seq: 0,
        sharpening: false,
        change: None,
        opts,
    };
    app.totals.launches += 1;
    app.rebuild_world();
    let mut due = Instant::now();
    while !app.exit {
        // SAFETY: the ordinary way of listening to Windows
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                app.exit |= m.message == WM_QUIT;
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        for e in MOUSE.with(|q| std::mem::take(&mut *q.borrow_mut())) {
            app.mouse(e);
        }
        while let Ok(m) = rx.try_recv() {
            app.told(m);
        }
        while let Ok(l) = app.arrivals.try_recv() {
            app.arrived(l);
        }
        app.tick();
        // counted from when this one was due, not from when it was done, so she keeps an even pace.
        // (Nothing to draw while she's hidden: tick slowly)
        let hidden = app.brain.as_ref().is_some_and(|b| b.is_hidden());
        let step = if hidden { 0.1 } else { 1.0 / app.fps() as f64 };
        due = (due + Duration::from_secs_f64(step)).max(Instant::now());
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    app.pane.hide();
    crate::tray::stop();
    app.session_totals().save();
    Ok(())
}

/// A size that suits this computer's screens (as on Linux).
fn suit_screen(opts: &mut Options, s: &Snapshot) {
    let Some(h) = s.screens.iter().map(|m| m.w.min(m.h) as f32).filter(|h| *h > 0.0).reduce(f32::min) else { return };
    let want = if opts.height_chosen { opts.height_px } else { (h * 0.30).max(200.0) };
    opts.height_px = want.clamp(100.0, tallest(s)).round();
}

/// No taller than fits on the shortest monitor.
fn tallest(s: &Snapshot) -> f32 {
    s.screens.iter().map(|m| m.h as f32).filter(|h| *h > 0.0).reduce(f32::min).map_or(1400.0, |h| (h * 0.9).max(160.0))
}

impl App {
    fn to_world(&self, (x, y): (f64, f64)) -> Vec2 {
        let ppm = self.ppm as f64;
        Vec2::new((x / ppm) as f32, ((Y_REF - y) / ppm) as f32)
    }

    fn clock(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn rebuild_world(&mut self) {
        self.rects = self.snapshot.screens.iter().map(|s| (s.x, s.y, s.w, s.h)).filter(|r| r.2 > 0.0 && r.3 > 0.0).collect();
        // (while the screen is locked there may be none at all: she stays where she is)
        if self.rects.is_empty() {
            return;
        }
        (self.regions, self.surfaces) = lay_out(&self.snapshot, &self.rects, self.ppm, self.model.height);
        if let Some(b) = self.brain.as_mut() {
            b.regions = self.regions.clone();
        }
    }

    fn told(&mut self, m: Msg) {
        match m {
            Msg::Snapshot(_) => {}
            Msg::Quit | Msg::Leave => self.exit = true,
            Msg::Toggle => self.toggle(),
            // (Linux only: here a second copy asks by itself, see `win_link`)
            Msg::Show | Msg::Replaced => {}
            Msg::Resize(r) => self.resize(r),
            Msg::Fps(n) => {
                self.opts.fps = n;
                crate::stats::Settings { fps: Some(n), ..crate::stats::Settings::load() }.save();
            }
            Msg::Icon(p) => crate::stage::choose_icon(&self.shared, p),
            Msg::Ease(on) => {
                self.ease = on;
                crate::stats::Settings { ease_in_games: Some(on), ..crate::stats::Settings::load() }.save();
            }
            Msg::GpuLost(seq) if seq == self.gpu_seq => self.gpu_lost(),
            Msg::GpuLost(_) => {}
            Msg::Avatar(p) => self.load_avatar(p),
        }
        self.publish_stats();
    }

    fn mouse(&mut self, e: Mouse) {
        let Some(at) = kwin::mouse() else { return };
        let (p, t) = (self.to_world(at), self.clock());
        match e {
            Mouse::Press if self.brain.is_some() => {
                if let Some(part) = crate::stage::pick(&mut self.rig, &self.model, &self.part_of_node, self.ppm, p) {
                    self.pressed = true;
                    let hips = self.rig.pos(self.model.humanoid["hips"]);
                    self.brain.as_mut().unwrap().grab(part, p, hips.x, t);
                }
            }
            Mouse::Release if self.pressed => {
                self.pressed = false;
                let hips = self.rig.pos(self.model.humanoid["hips"]);
                let feet = Vec2::new(hips.x, hips.y - self.met.hips_h);
                // where her feet really are (above her hips when she's upside down)
                let low = ["leftFoot", "rightFoot"].iter().filter_map(|b| self.model.humanoid.get(*b)).map(|&n| self.rig.pos(n).y).reduce(f32::max).unwrap_or(feet.y);
                if let Some(b) = self.brain.as_mut() {
                    b.cursor_moved(p, Some(t));
                    b.release(feet, hips.y, self.body_rot, low, &self.surfaces);
                }
            }
            Mouse::Pet => {
                if let Some(b) = self.brain.as_mut() {
                    b.pet();
                }
            }
            _ => {}
        }
    }

    fn toggle(&mut self) {
        if let Some(c) = self.change.as_mut() {
            // in the middle of changing: decides whether the new one shows herself
            c.stay_hidden = !c.stay_hidden;
            return;
        }
        match self.brain.as_mut() {
            Some(b) if b.is_away() => b.show(),
            Some(b) => b.hide(&self.surfaces),
            None => self.pending_toggle = !self.pending_toggle,
        }
    }

    /// Make her bigger or smaller, right where she is.
    fn resize(&mut self, r: Resize) {
        let cur = self.ppm * self.model.height;
        let want = match r {
            Resize::To(px) => px,
            Resize::Bigger => cur * 1.15,
            Resize::Smaller => cur / 1.15,
        };
        let px = want.clamp(140.0, tallest(&self.snapshot)).round();
        if (px - cur).abs() < 0.5 {
            return;
        }
        let old = self.ppm;
        self.ppm = px / self.model.height;
        (self.opts.height_chosen, self.opts.height_px) = (true, px);
        self.rebuild_world();
        if let Some(b) = self.brain.as_mut() {
            b.rescale(old / self.ppm);
        }
        crate::stats::Settings { height_px: Some(px), ..crate::stats::Settings::load() }.save();
        self.sharpen();
    }

    fn fps(&self) -> u32 {
        let most = if self.ease && self.snapshot.fullscreen() { 30 } else { 1000 };
        self.opts.fps.min(most).clamp(10, 1000)
    }

    /// Her pictures are only as sharp as her size needs. If she's bigger now, load sharper ones in the
    /// background; she carries on with the ones she has until they're there.
    fn sharpen(&mut self) {
        let Some(r) = self.renderer.as_ref().filter(|r| self.ppm > r.sharp_to) else { return };
        if std::mem::replace(&mut self.sharpening, true) {
            return;
        }
        let (d, q, want) = (r.device.clone(), r.queue.clone(), self.ppm * 1.2);
        let (path, tx, seq) = (PathBuf::from(&self.opts.model), self.loaded.clone(), self.gpu_seq);
        std::thread::spawn(move || {
            let r = load(&path).and_then(|m| Renderer::new(d, q, FORMAT, &m, want));
            let _ = tx.send(Loaded::Sharper(seq, path, r));
        });
    }

    /// The graphics card was reset, or its driver updated: everything she had on it is gone. Start afresh.
    fn gpu_lost(&mut self) {
        eprintln!("gpu: lost it — setting it up again");
        self.gpu_seq += 1;
        (self.renderer, self.sharpening) = (None, false);
        self.avatar_seq += 1;
        if let Some(c) = &mut self.change {
            c.ready = None;
        }
        self.gpu_again(1);
    }

    fn gpu_again(&self, wait: u64) {
        let (path, px, tx, back, seq) = (PathBuf::from(&self.opts.model), self.ppm, self.tx.clone(), self.loaded.clone(), self.gpu_seq);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(wait));
            let r = load(&path).and_then(|m| set_up_gpu(&m, px, tx, seq));
            let _ = back.send(Loaded::Again(seq, r));
        });
    }

    /// Change into another avatar: who's here now runs off the side of the screen while the new one loads
    /// in the background; she then comes in from that same side.
    fn load_avatar(&mut self, path: PathBuf) {
        self.avatar_seq += 1;
        let seq = self.avatar_seq;
        if path == Path::new(&self.opts.model) {
            set_identity(&self.shared, &path, &self.model);
            return self.call_off_change();
        }
        // the menu shows the new choice straight away
        self.shared.lock().unwrap().avatar = path.clone();
        if let Some(b) = self.brain.as_mut() {
            match self.change.as_mut() {
                Some(c) => c.ready = None,
                None => self.change = Some(Change { ready: None, stay_hidden: b.is_away() }),
            }
            b.hide(&self.surfaces);
        }
        let gpu = self.renderer.as_ref().map(|r| (r.device.clone(), r.queue.clone()));
        let (tx, px) = (self.loaded.clone(), self.ppm * self.model.height);
        std::thread::spawn(move || {
            let r = load(&path).and_then(|mut m| {
                let r = gpu.map(|(d, q)| Renderer::new(d, q, FORMAT, &m, px / m.height)).transpose()?;
                m.free_textures();
                Ok((m, r))
            });
            let _ = tx.send(Loaded::Avatar(seq, path, r));
        });
    }

    /// No change after all: whoever was here comes back.
    fn call_off_change(&mut self) {
        let Some(c) = self.change.take() else { return };
        if let (Some(b), false) = (self.brain.as_mut(), c.stay_hidden) {
            if b.is_hidden() {
                b.enter_from_side(&self.surfaces);
            } else {
                b.show();
            }
        }
    }

    fn arrived(&mut self, l: Loaded) {
        match l {
            Loaded::Avatar(seq, _, _) if seq != self.avatar_seq => {}
            Loaded::Avatar(_, path, Err(e)) => {
                let name = crate::avatars::name(&path);
                eprintln!("couldn't load {}: {e:#}", path.display());
                {
                    let mut s = self.shared.lock().unwrap();
                    s.avatar = PathBuf::from(&self.opts.model);
                    s.notice = Some(format!("Couldn't change into {name}: {e:#}"));
                }
                self.call_off_change();
            }
            Loaded::Avatar(_, path, Ok((m, r))) => match self.change.as_mut() {
                Some(c) => c.ready = Some((path, m, r)),
                None => self.change_avatar(path, m, r),
            },
            Loaded::Sharper(seq, path, r) => {
                if seq != self.gpu_seq {
                    return;
                }
                self.sharpening = false;
                if path == Path::new(&self.opts.model) {
                    match r {
                        Ok(r) => self.renderer = Some(r),
                        Err(e) => return eprintln!("couldn't load sharper pictures: {e:#}"),
                    }
                }
                self.sharpen();
            }
            Loaded::Again(seq, _) if seq != self.gpu_seq || self.renderer.is_some() => {}
            Loaded::Again(_, Err(e)) => {
                eprintln!("gpu: not back yet: {e:#}");
                self.gpu_again(3);
            }
            Loaded::Again(_, Ok((r, name))) => {
                eprintln!("gpu: back");
                (self.renderer, self.gpu_name) = (Some(r), name);
                // someone who was on her way in was loaded onto the card as it was
                let coming = self.shared.lock().unwrap().avatar.clone();
                if self.change.is_some() && coming != Path::new(&self.opts.model) {
                    self.load_avatar(coming);
                }
            }
        }
        self.publish_stats();
    }

    /// Once the old avatar is off screen and the new one is ready, swap them and bring her in.
    fn finish_change(&mut self) {
        let off = self.brain.as_ref().is_some_and(|b| b.is_hidden());
        if !off || self.change.as_ref().is_none_or(|c| c.ready.is_none()) {
            return;
        }
        let Some(Change { ready: Some((path, m, r)), stay_hidden }) = self.change.take() else { return };
        self.change_avatar(path, m, r);
        if let (Some(b), false) = (self.brain.as_mut(), stay_hidden) {
            b.enter_from_side(&self.surfaces);
        }
        self.publish_stats();
    }

    /// Step in as the loaded avatar, at the same size on screen.
    fn change_avatar(&mut self, path: PathBuf, model: Model, renderer: Option<Renderer>) {
        if renderer.is_none() {
            // the card came back while it was loading: load it again, for the card this time
            return self.load_avatar(path);
        }
        let old = self.ppm;
        let px = self.ppm * self.model.height;
        self.rig = Rig::new(&model);
        self.met = anim::metrics(&model, &self.rig);
        self.part_of_node = map_parts(&model);
        self.expr_ids = anim::EXPRS.iter().map(|e| model.blendshape(e)).collect();
        self.pet_hand = crate::pethand::PetHand::new(&model);
        (self.renderer, self.model) = (renderer, model);
        self.ppm = px / self.model.height;
        self.opts.model = path.to_string_lossy().into_owned();
        self.rebuild_world();
        if let Some(b) = self.brain.as_mut() {
            b.rescale(old / self.ppm);
        }
        set_identity(&self.shared, &path, &self.model);
        crate::stats::Settings { avatar: Some(self.opts.model.clone()), ..crate::stats::Settings::load() }.save();
        eprintln!("changed into {}", crate::avatars::name(&path));
        self.sharpen();
    }

    /// All-time totals including this session.
    fn session_totals(&self) -> crate::stats::Totals {
        let mut t = self.totals;
        let b = self.brain.as_ref().map(|b| b.stats).unwrap_or_default();
        t.seconds += self.started.elapsed().as_secs_f64();
        t.picked_up += b.picked_up as u64;
        t.walked_m += b.walked as f64;
        t.sat_down += b.sat_down as u64;
        t
    }

    fn publish_stats(&mut self) {
        let el = self.stats_t.elapsed().as_secs_f32();
        let tot = self.session_totals();
        let bs = self.brain.as_ref().map(|b| b.stats).unwrap_or_default();
        let mut s = self.shared.lock().unwrap();
        if el > 0.5 {
            s.fps = self.frames as f32 / el;
            s.frame_ms = if self.frames > 0 { self.work / self.frames as f32 * 1000.0 } else { 0.0 };
            s.cpu = self.cpu.sample();
            s.rss_mb = crate::stats::rss_mb();
            (self.frames, self.work, self.stats_t) = (0, 0.0, Instant::now());
        }
        s.gpu = self.gpu_name.clone();
        s.uptime = self.started.elapsed().as_secs_f64();
        s.hidden = self.brain.as_ref().is_some_and(|b| b.is_hidden());
        s.leaving = self.brain.as_ref().is_some_and(|b| b.is_away() && !b.is_hidden());
        if let Some(c) = &self.change {
            (s.hidden, s.leaving) = (c.stay_hidden, false);
        }
        s.monitors = self.rects.len();
        s.height_px = self.ppm * self.model.height;
        s.fps_target = self.opts.fps;
        s.ease = self.ease;
        s.windows = self.snapshot.windows.len();
        (s.picked_up, s.walked, s.sat_down) = (bs.picked_up, bs.walked, bs.sat_down);
        (s.total_time, s.total_picked_up, s.total_walked, s.total_sat_down, s.launches) = (tot.seconds, tot.picked_up, tot.walked_m, tot.sat_down, tot.launches);
        if debug() && el > 0.5 {
            eprintln!("debug: {:.1} fps, {:.2} ms, {:.0} MB, {} windows, {} monitors, {:?}", s.fps, s.frame_ms, s.rss_mb, s.windows, s.monitors, self.brain.as_ref().map(|b| (b.position() * self.ppm, b.doing())));
        }
    }

    fn tick(&mut self) {
        // where the windows are: often enough that she keeps up with one that's being moved
        if self.looked.elapsed().as_secs_f32() > 0.04 {
            self.looked = Instant::now();
            self.snapshot = kwin::look();
            self.rebuild_world();
        }
        if self.stats_t.elapsed().as_secs_f32() >= 1.0 {
            self.publish_stats();
        }
        if self.save_t.elapsed().as_secs() >= 60 {
            self.save_t = Instant::now();
            self.session_totals().save();
        }
        if self.renderer.is_none() || self.regions.is_empty() {
            return;
        }
        self.finish_change();
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().clamp(1.0 / 1000.0, 0.1);
        self.last = now;
        let met = self.met;
        if self.brain.is_none() {
            // drop in from the top of the main monitor
            let r = self.regions[0];
            let x = r.x0 + (r.x1 - r.x0) * self.opts.start_x.unwrap_or(0.8);
            self.brain = Some(Brain::new(self.regions.clone(), Vec2::new(x, r.y1 - met.height - 0.05)));
            if std::mem::take(&mut self.pending_toggle) {
                self.toggle();
            }
        }
        let cursor = kwin::mouse().map(|p| self.to_world(p));
        let (t, held) = (self.clock(), self.pressed);
        let brain = self.brain.as_mut().unwrap();
        if let Some(p) = cursor {
            brain.cursor_moved(p, held.then_some(t));
        }
        let was_hidden = brain.is_hidden();
        let (pose, placement) = brain.update(dt, &self.surfaces, &met);
        if was_hidden != brain.is_hidden() {
            self.publish_stats();
        }
        let brain = self.brain.as_mut().unwrap();
        if brain.is_hidden() {
            return self.pane.hide();
        }

        // pose → skeleton → placement → physics → skin
        let m = &self.model;
        let hips_before = self.rig.pos(m.humanoid["hips"]);
        self.rig.reset_pose(m);
        anim::apply(m, &mut self.rig, &pose);
        self.rig.root = match placement {
            Placement::Standing { pos, yaw, tilt, body } => {
                self.body_rot = tilt * Quat::from_rotation_y(yaw.to_radians()) * body;
                anim::place_standing(m, pos, yaw, tilt, body, met.hips_h)
            }
            Placement::Hanging { part, cursor, swing, flip, side, start } => {
                let (root, rot) = anim::place_hanging(m, &mut self.rig, part, cursor, swing, flip, side, start);
                self.body_rot = rot;
                root
            }
        };
        self.rig.update_world(m);
        let moved = self.rig.pos(m.humanoid["hips"]) - hips_before;
        if brain.teleported || moved.length() > 1.5 {
            self.rig.reset_springs();
            brain.teleported = false;
        }
        self.rig.carry_springs(moved, if brain.is_grabbed() { 0.3 } else { 0.6 }, dt);
        let touch = brain.pet_hand().map_or(0.0, |(t, len)| anim::pet_hand(t, len).1);
        self.rig.set_ears(self.ears.update(dt, touch));
        self.rig.ground = brain.ground();
        self.rig.simulate_springs(m, dt);
        let ex: Vec<(usize, f32)> = self.expr_ids.iter().zip(&pose.expr).filter_map(|(id, w)| id.map(|i| (i, *w))).collect();
        self.rig.set_expressions(m, &ex);
        self.rig.prepare(m, brain.pet_hand().is_some());
        self.pet_hand.update(m, &mut self.rig, brain.pet_hand(), dt);

        // her window: as large as she is, and a little room around her
        let (lo, hi) = self.rig.bounds();
        let ppm = self.ppm as f64;
        const PAD: f64 = 24.0;
        let mut x0 = (lo.x as f64 * ppm - PAD).floor();
        let mut x1 = (hi.x as f64 * ppm + PAD).ceil();
        let mut y0 = (Y_REF - hi.y as f64 * ppm - PAD).floor();
        let mut y1 = (Y_REF - lo.y as f64 * ppm + PAD).ceil();
        // while she climbs in from the top, she only shows on the monitor she's entering; and never beyond
        // all of them
        let only = brain.enter_clip.map(|c| ((c.x * self.ppm) as f64, Y_REF - (c.y * self.ppm) as f64));
        let on = self.rects.iter().filter(|r| only.is_none_or(|(x, y)| x >= r.0 - 1.0 && x <= r.0 + r.2 + 1.0 && y >= r.1 - 1.0 && y <= r.1 + r.3 + 1.0));
        let all = on.map(|r| (r.0, r.1, r.0 + r.2, r.1 + r.3)).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
        let Some(a) = all else { return self.pane.hide() };
        (x0, y0, x1, y1) = (x0.max(a.0), y0.max(a.1), x1.min(a.2), y1.min(a.3));
        if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
            return self.pane.hide();
        }
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let clip = brain.clip_below;
        if let Err(e) = self.pane.grow(w, h) {
            return eprintln!("{e:#}");
        }
        let r = self.renderer.as_mut().unwrap();
        r.clip = clip;
        let pane = &mut self.pane;
        let drawn = r.read_back((w, h), (x0 / ppm) as f32, ((Y_REF - y0) / ppm) as f32, &self.rig, &self.model, self.ppm, self.opts.opacity, |from, stride| pane.fill(w, h, from, stride));
        match drawn {
            Ok(()) => self.pane.show(x0 as i32, y0 as i32, w, h),
            Err(e) => {
                eprintln!("gpu: {e:#}");
                let _ = self.tx.send(Msg::GpuLost(self.gpu_seq));
            }
        }
        self.frames += 1;
        self.work += now.elapsed().as_secs_f32();
    }
}
