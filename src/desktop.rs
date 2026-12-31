//! The desktop overlay: one full-screen, transparent wlr-layer-shell surface per monitor on the
//! Overlay layer. Only pixels covered by the character accept input; everything else clicks through.
//! All monitors share one world: metres, x right, y up, with y measured from a fixed reference line
//! below every monitor.

use crate::anim::{self, Part};
use crate::brain::{Brain, Placement, Region, Surface};
use crate::gaming::{self, Pad};
use crate::kwin;
use crate::link::{Msg, Resize, Snapshot};
use crate::stage::{debug, map_parts, set_identity, Y_REF};
use crate::model::Model;
use crate::render::{region_projection, Renderer};
use crate::rig::Rig;
use crate::sprite::{Sprites, Which};
use crate::Options;
use anyhow::{anyhow, Context, Result};
use glam::{Quat, Vec2};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region as WlRegion},
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::calloop::{channel, timer::{TimeoutAction, Timer}, EventLoop},
    reexports::calloop_wayland_source::WaylandSource,
    reexports::client::{
        globals::registry_queue_init,
        protocol::{wl_output, wl_pointer, wl_seat, wl_surface},
        Connection, Dispatch, Proxy, QueueHandle,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, wp_fractional_scale_v1::{self, WpFractionalScaleV1}},
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
/// One monitor's overlay.
struct Out {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    /// global logical rectangle (x, y, w, h)
    rect: (f64, f64, f64, f64),
    size: (u32, u32),
    /// in Gaming Mode: what the screen was last set to
    mode: (u32, u32),
    /// real pixels for each of the desktop's (1.25 at 125 %)
    scale: f64,
    /// says so to the desktop, where it can: the overlay is drawn at the screen's own pixels, not at the
    /// next whole number of times the size and shrunk
    exact: Option<(WpFractionalScaleV1, WpViewport)>,
    /// where she was drawn last (x, y, w, h in real pixels)
    drawn: Option<(u32, u32, u32, u32)>,
    surface: Option<wgpu::Surface<'static>>,
    config: Option<wgpu::SurfaceConfiguration>,
    can_copy: bool,
    blank: bool,
    /// since when there's been nothing of her on it, and whether it's been taken off the screen for that
    idle: Option<Instant>,
    away: bool,
    last_region: Vec<(i32, i32, i32, i32)>,
}

struct App {
    conn: Connection,
    qh: QueueHandle<App>,
    registry: RegistryState,
    outputs: OutputState,
    seats: SeatState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    scaling: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    outs: Vec<Out>,
    pointer: Option<wl_pointer::WlPointer>,
    instance: wgpu::Instance,
    renderer: Option<Renderer>,
    adapter: Option<wgpu::Adapter>,
    model: Model,
    rig: Rig,
    met: anim::Metrics,
    brain: Option<Brain>,
    part_of_node: Vec<Option<Part>>,
    expr_ids: Vec<Option<usize>>,
    ppm: f32,
    snapshot: Snapshot,
    surfaces: Vec<Surface>,
    regions: Vec<Region>,
    last: Instant,
    hover: Option<Vec2>,
    pressed: bool,
    /// which overlay received the button press (pointer coordinates stay relative to it during a drag)
    press_out: Option<usize>,
    body_rot: Quat,
    /// the hand that pets her head
    pet_hand: crate::pethand::PetHand,
    ears: crate::ears::Ears,
    frames: u32,
    /// the same, for the debug log
    shown: u32,
    fps_t: Instant,
    exit: bool,
    /// another copy has taken over
    replaced: bool,
    shared: crate::status::Shared,
    totals: crate::stats::Totals,
    cpu: crate::stats::Cpu,
    started: Instant,
    stats_t: Instant,
    save_t: Instant,
    /// time spent in tick() since the last stats update
    work: f32,
    work_n: u32,
    gpu_name: String,
    /// hide/show asked for before she exists yet
    pending_toggle: bool,
    /// avatars being loaded in the background arrive here
    avatar_tx: channel::Sender<LoadedAvatar>,
    /// counts avatar requests, so that only the latest one is used
    avatar_seq: u32,
    /// sharper pictures being loaded because she has grown: for how many pixels a metre
    sharpening: Option<f32>,
    /// draw her less often while a game fills the screen
    ease: bool,
    msg_tx: channel::Sender<Msg>,
    /// counts the times the graphics card was set up, so a loss is only seen to once
    gpu_seq: u32,
    /// the card was lost: her pictures, loaded once more, arrive here
    again_tx: channel::Sender<Result<Model>>,
    /// how often in a row there was nothing to draw on
    misses: u32,
    sharp_tx: channel::Sender<(u32, std::path::PathBuf, Result<Renderer>)>,
    /// one avatar on her way off, another on her way in
    change: Option<Change>,
    /// in Gaming Mode: on top of a game, with a controller and without a tray
    gaming: bool,
    /// the controller has been turned to her
    hand: Option<Hand>,
    sprites: Option<Sprites>,
    /// how to reach her is shown for a moment, from when she first appears
    hint: Option<Instant>,
    /// she quits once she's out of sight
    leaving: bool,
    opts: Options,
}

/// The hand that the controller moves.
struct Hand {
    /// in the desktop's pixels
    at: (f64, f64),
    stick: (f32, f32),
    holding: bool,
}

/// How long the hint about the controller stays (seconds).
const HINT: f32 = 8.0;

struct Change {
    /// loaded and waiting for the old one to be out of sight
    ready: Option<LoadedAvatar>,
    /// she was hidden (or got hidden meanwhile): change, but stay hidden
    stay_hidden: bool,
}

/// An avatar loaded in the background, ready to step in.
struct LoadedAvatar {
    seq: u32,
    path: std::path::PathBuf,
    result: Result<(Model, Option<Renderer>)>,
}

/// `gaming`: in SteamOS's Gaming Mode, on top of the game.
pub fn run(opts: Options, gaming: bool) -> Result<()> {
    let mut opts = opts;
    let mut model = match crate::model::load(&opts.model) {
        Ok(m) => m,
        Err(e) => {
            // a chosen avatar that no longer loads shouldn't keep her from starting
            let medea = crate::avatars::medea().to_string_lossy().into_owned();
            if medea == opts.model {
                return Err(e);
            }
            eprintln!("couldn't load {}: {e:#} — starting as Medea instead", opts.model);
            opts.model = medea;
            crate::model::load(&opts.model)?
        }
    };
    crate::pethand::add_to_model(&mut model);
    let pet_hand = crate::pethand::PetHand::new(&model);
    let conn = Connection::connect_to_env().context("not running under Wayland (no WAYLAND_DISPLAY)")?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<App> = event_queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(conn.clone(), event_queue).insert(event_loop.handle()).map_err(|e| anyhow!("{e}"))?;

    let compositor = CompositorState::bind(&globals, &qh).context("wl_compositor missing")?;
    let layer_shell = LayerShell::bind(&globals, &qh).context("this compositor has no wlr-layer-shell (KDE Plasma, Sway and Hyprland have it; GNOME does not)")?;
    // (test aid: MEDEA_WHOLE_SCALE=1 does without, as on desktops that only know whole numbers)
    let scaling = globals.bind(&qh, 1..=1, ()).ok().zip(globals.bind(&qh, 1..=1, ()).ok()).filter(|_| !gaming && std::env::var_os("MEDEA_WHOLE_SCALE").is_none());
    let outputs = OutputState::new(&globals, &qh);
    let seats = SeatState::new(&globals, &qh);

    let rig = Rig::new(&model);
    let met = anim::metrics(&model, &rig);
    let part_of_node = map_parts(&model);
    let expr_ids = anim::EXPRS.iter().map(|e| model.blendshape(e)).collect();
    // (OpenGL, for computers without Vulkan, has to know from the start which desktop it draws on)
    let mut desc = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(Desktop(conn.clone())));
    desc.backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::VULKAN | wgpu::Backends::GL);
    let instance = wgpu::Instance::new(desc);

    let (tx, rx) = channel::channel::<Msg>();
    let totals = crate::stats::Totals::load();
    let shared: crate::status::Shared = Default::default();
    set_identity(&shared, std::path::Path::new(&opts.model), &model);
    crate::stage::restore_icon(&shared);
    if !gaming {
        crate::update::start(tx.clone(), shared.clone());
        crate::tray::start(tx.clone(), shared.clone());
    }
    let msg_tx = tx.clone();
    match kwin::start(tx) {
        Ok(()) => eprintln!("d-bus: listening as {}", kwin::SERVICE),
        // (two started at the same moment: the other one was first)
        Err(e) if kwin::taken(&e) => {
            eprintln!("she's running already");
            return Ok(());
        }
        Err(e) => eprintln!("d-bus: {e:#} — she will only use the bottom of each screen"),
    }
    event_loop
        .handle()
        .insert_source(rx, |ev, _, app: &mut App| match ev {
            channel::Event::Msg(Msg::Snapshot(s)) => {
                if debug() {
                    eprintln!("debug: kwin snapshot: {} windows, {} screens{}", s.windows.len(), s.screens.len(), if s.fullscreen() { ", a full-screen one in front" } else { "" });
                }
                app.snapshot = s;
                app.rebuild_world();
            }
            channel::Event::Msg(Msg::Leave) => app.leave(),
            channel::Event::Msg(Msg::Toggle) => app.toggle(),
            channel::Event::Msg(Msg::Show) => app.come_back(),
            channel::Event::Msg(Msg::Replaced) => (app.replaced, app.exit) = (true, true),
            channel::Event::Msg(Msg::Resize(r)) => app.resize(r),
            channel::Event::Msg(Msg::Icon(p)) => crate::stage::choose_icon(&app.shared, p),
            channel::Event::Msg(Msg::Fps(n)) => app.set_fps(n),
            channel::Event::Msg(Msg::Ease(on)) => app.set_ease(on),
            channel::Event::Msg(Msg::GpuLost(seq)) if seq == app.gpu_seq => app.gpu_lost(),
            channel::Event::Msg(Msg::GpuLost(_)) => {}
            channel::Event::Msg(Msg::Avatar(p)) => app.load_avatar(p),
            channel::Event::Msg(Msg::Quit) | channel::Event::Closed => app.exit = true,
        })
        .map_err(|e| anyhow!("{e}"))?;

    let (avatar_tx, avatar_rx) = channel::channel::<LoadedAvatar>();
    event_loop
        .handle()
        .insert_source(avatar_rx, |ev, _, app: &mut App| {
            if let channel::Event::Msg(l) = ev {
                app.avatar_loaded(l);
            }
        })
        .map_err(|e| anyhow!("{e}"))?;

    let (sharp_tx, sharp_rx) = channel::channel::<(u32, std::path::PathBuf, Result<Renderer>)>();
    event_loop
        .handle()
        .insert_source(sharp_rx, |ev, _, app: &mut App| {
            if let channel::Event::Msg((seq, path, r)) = ev {
                // (not what was made for a card that's been lost since)
                if seq == app.gpu_seq {
                    app.sharpened(path, r);
                }
            }
        })
        .map_err(|e| anyhow!("{e}"))?;

    let (again_tx, again_rx) = channel::channel::<Result<Model>>();
    event_loop
        .handle()
        .insert_source(again_rx, |ev, _, app: &mut App| {
            if let channel::Event::Msg(m) = ev {
                app.gpu_again(m);
            }
        })
        .map_err(|e| anyhow!("{e}"))?;

    if gaming {
        let (pad_tx, pad_rx) = channel::channel::<Pad>();
        gaming::listen(pad_tx);
        event_loop
            .handle()
            .insert_source(pad_rx, |ev, _, app: &mut App| {
                if let channel::Event::Msg(p) = ev {
                    app.pad(p);
                }
            })
            .map_err(|e| anyhow!("{e}"))?;
    }

    let mut due = Instant::now();
    event_loop
        .handle()
        .insert_source(Timer::immediate(), move |_, _, app: &mut App| {
            app.tick();
            // nothing to draw while she's hidden: tick slowly
            let hidden = app.brain.as_ref().map(|b| b.is_hidden()).unwrap_or(false);
            if hidden && app.hand.is_none() {
                return TimeoutAction::ToDuration(Duration::from_millis(200));
            }
            // counted from when this one was due, not from when it was done, so she keeps an even pace
            due = (due + Duration::from_secs_f64(1.0 / app.fps() as f64)).max(Instant::now());
            TimeoutAction::ToInstant(due)
        })
        .map_err(|e| anyhow!("{e}"))?;

    let ppm = opts.height_px / model.height;
    let mut app = App {
        conn,
        qh: qh.clone(),
        registry: RegistryState::new(&globals),
        outputs,
        seats,
        compositor,
        layer_shell,
        scaling,
        outs: Vec::new(),
        pointer: None,
        instance,
        renderer: None,
        adapter: None,
        model,
        rig,
        met,
        brain: None,
        part_of_node,
        expr_ids,
        ppm,
        snapshot: Snapshot::default(),
        surfaces: Vec::new(),
        regions: Vec::new(),
        last: Instant::now(),
        hover: None,
        pressed: false,
        press_out: None,
        body_rot: Quat::IDENTITY,
        pet_hand,
        ears: crate::ears::Ears::new(),
        frames: 0,
        shown: 0,
        fps_t: Instant::now(),
        exit: false,
        replaced: false,
        opts,
        shared,
        totals,
        cpu: crate::stats::Cpu::new(),
        started: Instant::now(),
        stats_t: Instant::now(),
        save_t: Instant::now(),
        work: 0.0,
        work_n: 0,
        gpu_name: String::new(),
        pending_toggle: false,
        avatar_tx,
        avatar_seq: 0,
        sharpening: None,
        ease: crate::stats::Settings::load().ease_in_games.unwrap_or(true),
        msg_tx,
        gpu_seq: 0,
        again_tx,
        misses: 0,
        sharp_tx,
        change: None,
        gaming,
        hand: None,
        sprites: None,
        hint: None,
        leaving: false,
    };
    app.totals.launches += 1;

    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let stop = stop.clone();
        on_signal(move || stop.store(true, std::sync::atomic::Ordering::SeqCst));
    }
    while !app.exit && !stop.load(std::sync::atomic::Ordering::SeqCst) {
        if let Err(e) = event_loop.dispatch(Duration::from_millis(16), &mut app) {
            // (Gaming Mode was left, for the desktop or for the night: nothing to complain about)
            if gaming {
                app.save_totals();
                std::process::exit(0);
            }
            return Err(e.into());
        }
    }
    // drop GPU surfaces before their Wayland surfaces
    for o in &mut app.outs {
        o.surface = None;
    }
    if !app.replaced {
        kwin::unload();
        app.save_totals();
    }
    Ok(())
}

/// SIGINT/SIGTERM hook without extra crates.
fn on_signal<F: Fn() + Send + 'static>(f: F) {
    static mut HOOK: Option<Box<dyn Fn() + Send>> = None;
    extern "C" fn handler(_: i32) {
        #[allow(static_mut_refs)]
        unsafe {
            if let Some(h) = HOOK.as_ref() {
                h();
            }
        }
    }
    extern "C" {
        fn signal(sig: i32, h: extern "C" fn(i32)) -> usize;
    }
    unsafe {
        HOOK = Some(Box::new(f));
        signal(2, handler);
        signal(15, handler);
    }
}

/// The desktop she's on, for the graphics card's sake.
#[derive(Debug)]
struct Desktop(Connection);

impl raw_window_handle::HasDisplayHandle for Desktop {
    fn display_handle(&self) -> std::result::Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        let p = NonNull::new(self.0.backend().display_ptr() as *mut std::ffi::c_void).ok_or(raw_window_handle::HandleError::Unavailable)?;
        // SAFETY: the connection, and with it the display, lives as long as this does
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(RawDisplayHandle::Wayland(WaylandDisplayHandle::new(p))) })
    }
}

/// How an overlay lies on its monitor: over all of it, and in nobody's way.
fn dress(layer: &LayerSurface) {
    // (said again each time it's put back: taking it off the screen makes the desktop forget everything,
    // and it would come back underneath the windows)
    layer.set_layer(Layer::Overlay);
    layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer.set_size(0, 0);
}

impl App {
    fn gx_to_world(&self, gx: f64) -> f32 {
        (gx / self.ppm as f64) as f32
    }
    fn gy_to_world(&self, gy: f64) -> f32 {
        ((Y_REF - gy) / self.ppm as f64) as f32
    }
    fn global_to_world(&self, gx: f64, gy: f64) -> Vec2 {
        Vec2::new(self.gx_to_world(gx), self.gy_to_world(gy))
    }

    fn out_index(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.outs.iter().position(|o| o.layer.wl_surface() == surface)
    }

    fn update_rect(&mut self, i: usize) {
        let o = &mut self.outs[i];
        if let Some(info) = self.outputs.info(&o.output) {
            let (x, y) = info.logical_position.unwrap_or((0, 0));
            let (w, h) = info.logical_size.map(|(w, h)| (w as u32, h as u32)).unwrap_or(o.size);
            let (w, h) = if o.size.0 > 0 { o.size } else { (w, h) };
            o.rect = (x as f64, y as f64, w as f64, h as f64);
        }
    }

    /// Recompute monitors, floors and window edges in world coordinates.
    fn rebuild_world(&mut self) {
        let rects: Vec<_> = self.outs.iter().map(|o| o.rect).collect();
        let (regions, out) = crate::stage::lay_out(&self.snapshot, &rects, self.ppm, self.model.height);
        self.surfaces = out;
        self.regions = regions.clone();
        if let Some(b) = self.brain.as_mut() {
            b.regions = regions;
        }
        if let (Some(c), false) = (self.snapshot.cursor.clone(), self.pressed || self.hover.is_some()) {
            let p = self.global_to_world(c.x, c.y);
            if let Some(b) = self.brain.as_mut() {
                b.cursor_moved(p, None);
            }
        }
    }

    fn init_gpu(&mut self, i: usize) -> Result<()> {
        let display = NonNull::new(self.conn.backend().display_ptr() as *mut std::ffi::c_void).ok_or_else(|| anyhow!("null display"))?;
        let surf = NonNull::new(self.outs[i].layer.wl_surface().id().as_ptr() as *mut std::ffi::c_void).ok_or_else(|| anyhow!("null surface"))?;
        let surface = unsafe {
            self.instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display))),
                raw_window_handle: RawWindowHandle::Wayland(WaylandWindowHandle::new(surf)),
            })?
        };
        if self.adapter.is_none() {
            let adapter = pollster::block_on(self.instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            }))
            .map_err(|e| anyhow!("no GPU adapter for this surface: {e}"))?;
            eprintln!("gpu: {}", adapter.get_info().name);
            let info = adapter.get_info();
            self.gpu_name = format!("{} ({:?})", info.name, info.backend);
            let (device, queue) = pollster::block_on(adapter.request_device(&crate::render::device_wants(&adapter)))?;
            let (tx, seq) = (self.msg_tx.clone(), self.gpu_seq);
            device.set_device_lost_callback(move |why, text| {
                eprintln!("gpu: {why:?} {text}");
                let _ = tx.send(Msg::GpuLost(seq));
            });
            // (a fault on the card is no reason to give up)
            device.on_uncaptured_error(std::sync::Arc::new(|e| eprintln!("gpu: {e}")));
            // test aid: MEDEA_LOSE_GPU=8 loses the card after 8 seconds
            if let (Some(s), 0) = (std::env::var("MEDEA_LOSE_GPU").ok().and_then(|v| v.parse().ok()), seq) {
                let device = device.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(s));
                    device.destroy();
                });
            }
            let caps = surface.get_capabilities(&adapter);
            let format = caps.formats.iter().copied().find(|f| f.remove_srgb_suffix() != *f).unwrap_or(caps.formats[0]);
            self.renderer = Some(Renderer::new(device, queue, format, &self.model, self.px_per_m())?);
            self.model.free_textures();
            crate::model::give_back_memory();
            self.adapter = Some(adapter);
        }
        let adapter = self.adapter.as_ref().unwrap();
        let r = self.renderer.as_ref().unwrap();
        let caps = surface.get_capabilities(adapter);
        if !caps.formats.contains(&r.format) {
            return Err(anyhow!("this monitor's surface doesn't support {:?}", r.format));
        }
        let alpha = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else {
            // (OpenGL says so whatever the case, and is see-through all the same)
            if adapter.get_info().backend != wgpu::Backend::Gl {
                eprintln!("warning: no premultiplied alpha ({:?}); transparency may look wrong", caps.alpha_modes);
            }
            caps.alpha_modes[0]
        };
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) { wgpu::PresentMode::Mailbox } else { wgpu::PresentMode::Fifo };
        let can_copy = caps.usages.contains(wgpu::TextureUsages::COPY_DST);
        let o = &mut self.outs[i];
        let config = wgpu::SurfaceConfiguration {
            usage: if can_copy { wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST } else { wgpu::TextureUsages::RENDER_ATTACHMENT },
            format: r.format,
            width: o.pixels().0,
            height: o.pixels().1,
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode: alpha,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&r.device, &config);
        if let Some((_, v)) = &o.exact {
            v.set_destination(o.size.0.max(1) as i32, o.size.1.max(1) as i32);
        }
        o.drawn = None;
        if debug() {
            eprintln!("debug: overlay {i}: {} x {} at {:.4} makes {} x {} pixels", o.size.0, o.size.1, o.scale, config.width, config.height);
        }
        o.surface = Some(surface);
        o.config = Some(config);
        o.can_copy = can_copy;
        o.blank = false;
        Ok(())
    }

    fn reconfigure(&mut self, i: usize) {
        let Some(r) = self.renderer.as_ref() else { return };
        let o = &mut self.outs[i];
        let px = o.pixels();
        if let (Some(s), Some(c)) = (&o.surface, &mut o.config) {
            (c.width, c.height) = px;
            if let Some((_, v)) = &o.exact {
                v.set_destination(o.size.0.max(1) as i32, o.size.1.max(1) as i32);
            }
            o.drawn = None;
            s.configure(&r.device, c);
            if debug() {
                eprintln!("debug: overlay {i}: {} x {} at {:.4} makes {} x {} pixels", o.size.0, o.size.1, o.scale, c.width, c.height);
            }
            o.blank = false;
        }
    }

    fn toggle(&mut self) {
        if let Some(c) = self.change.as_mut() {
            // in the middle of changing: decides whether the new one shows herself
            c.stay_hidden = !c.stay_hidden;
            self.publish_stats();
            return;
        }
        match self.brain.as_mut() {
            Some(b) => {
                if b.is_away() {
                    b.show();
                } else {
                    b.hide(&self.surfaces);
                }
            }
            None => self.pending_toggle = !self.pending_toggle,
        }
        self.publish_stats();
    }

    /// Come back, if she's hidden or on her way off.
    fn come_back(&mut self) {
        let away = match (&self.change, &self.brain) {
            (Some(c), _) => c.stay_hidden,
            (None, Some(b)) => b.is_away(),
            (None, None) => self.pending_toggle,
        };
        if away && !self.leaving {
            self.toggle();
        }
    }

    /// Run off, and quit once out of sight.
    fn leave(&mut self) {
        self.leaving = true;
        self.hand = None;
        match self.brain.as_mut() {
            Some(b) if !b.is_away() => b.hide(&self.surfaces),
            Some(_) => {}
            None => self.exit = true,
        }
    }

    /// Something was done with the controller while it's turned to her (or it was turned to her just now).
    fn pad(&mut self, p: Pad) {
        if debug() && !matches!(p, Pad::Stick(..)) {
            eprintln!("debug: controller: {p:?}");
        }
        let t = self.started.elapsed().as_secs_f64();
        match p {
            Pad::Open => {
                self.hint = None;
                if self.leaving {
                    return;
                }
                if let Some(b) = self.brain.as_mut().filter(|b| b.is_away() && self.change.is_none()) {
                    b.show();
                }
                // the hand starts out on her
                let hips = self.rig.pos(self.model.humanoid["hips"]);
                let at = (hips.x as f64 * self.ppm as f64, Y_REF - hips.y as f64 * self.ppm as f64);
                self.hand = Some(Hand { at, stick: (0.0, 0.0), holding: false });
                self.move_hand(0.0);
            }
            Pad::Close => {
                self.let_go(t);
                self.hand = None;
                self.hover = None;
            }
            Pad::Stick(x, y) => {
                if let Some(h) = self.hand.as_mut() {
                    h.stick = (x, y);
                }
            }
            Pad::Grab => {
                let Some(at) = self.hand.as_ref().map(|h| h.at) else { return };
                let p = self.global_to_world(at.0, at.1);
                if let Some(part) = self.pick_near(p) {
                    self.pressed = true;
                    let hips = self.rig.pos(self.model.humanoid["hips"]);
                    if let Some(b) = self.brain.as_mut() {
                        b.grab(part, p, hips.x, t);
                    }
                }
                if let Some(h) = self.hand.as_mut() {
                    h.holding = true;
                }
            }
            Pad::LetGo => self.let_go(t),
            Pad::Pat => {
                if let Some(b) = self.brain.as_mut() {
                    b.pet();
                }
            }
            Pad::Bigger => self.resize(Resize::Bigger),
            Pad::Smaller => self.resize(Resize::Smaller),
            Pad::Next | Pad::Previous => {
                let all = crate::avatars::list();
                let now = self.shared.lock().unwrap().avatar.clone();
                if all.len() > 1 {
                    let i = all.iter().position(|a| crate::status::same_file(a, &now)).unwrap_or(0);
                    let step = if p == Pad::Next { 1 } else { all.len() - 1 };
                    self.load_avatar(all[(i + step) % all.len()].clone());
                }
            }
            Pad::Leave => {
                self.let_go(t);
                self.leave();
            }
        }
    }

    fn let_go(&mut self, t: f64) {
        if let Some(h) = self.hand.as_mut() {
            h.holding = false;
        }
        if std::mem::take(&mut self.pressed) {
            self.press_out = None;
            let at = self.hand.as_ref().map(|h| h.at).map(|a| self.global_to_world(a.0, a.1));
            self.drop_her(at, Some(t));
        }
    }

    /// Move the hand on by as much as the stick says.
    fn move_hand(&mut self, dt: f32) {
        let Some((x0, y0, w, h)) = self.outs.first().map(|o| o.rect) else { return };
        let t = self.started.elapsed().as_secs_f64();
        let Some(hand) = self.hand.as_mut() else { return };
        let fast = h * 1.15 * dt as f64;
        hand.at.0 = (hand.at.0 + hand.stick.0 as f64 * fast).clamp(x0, x0 + w);
        hand.at.1 = (hand.at.1 + hand.stick.1 as f64 * fast).clamp(y0, y0 + h);
        let at = hand.at;
        let p = self.global_to_world(at.0, at.1);
        self.hover = Some(p);
        if let Some(b) = self.brain.as_mut() {
            b.cursor_moved(p, Some(t));
        }
    }

    /// The part of her at a point, or close by: a stick isn't as exact as a mouse.
    fn pick_near(&mut self, p: Vec2) -> Option<Part> {
        if let Some(part) = self.pick(p) {
            return Some(part);
        }
        [0.03, 0.06, 0.09].iter().flat_map(|r| (0..8).map(move |i| Vec2::from_angle(i as f32 * std::f32::consts::FRAC_PI_4) * *r * 1.6)).find_map(|d| self.pick(p + d))
    }

    /// What lies over the overlay right now, in real pixels of a screen `w` x `h`.
    fn over(&self, i: usize) -> Vec<(Which, f32, f32, f32)> {
        let mut v = Vec::new();
        if !self.gaming || i > 0 {
            return v;
        }
        let o = &self.outs[i];
        let (w, h) = (o.pixels().0 as f32, o.pixels().1 as f32);
        if let Some(hand) = &self.hand {
            v.push((Which::Card, w / 2.0, h * 0.135, 1.0));
            let s = o.scale;
            let which = if hand.holding { Which::Holding } else { Which::Hand };
            v.push((which, ((hand.at.0 - o.rect.0) * s) as f32, ((hand.at.1 - o.rect.1) * s) as f32, 1.0));
        } else if let Some(t) = self.hint.map(|t| t.elapsed().as_secs_f32()).filter(|t| *t < HINT) {
            v.push((Which::Hint, w / 2.0, h * 0.06, (t / 0.4).min((HINT - t) / 0.6).clamp(0.0, 1.0)));
        }
        v
    }

    /// Aim for this many frames a second from now on, and next time too.
    fn set_fps(&mut self, n: u32) {
        self.opts.fps = n;
        crate::stats::Settings { fps: Some(n), ..crate::stats::Settings::load() }.save();
        if debug() {
            eprintln!("debug: aiming for {n} fps");
        }
        self.publish_stats();
    }

    /// The shortest monitor's height, in the desktop's pixels.
    fn shortest(&self) -> Option<f32> {
        self.outs.iter().map(|o| o.rect.3 as f32).filter(|h| *h > 0.0).reduce(f32::min)
    }

    /// No taller than fits on the shortest monitor.
    fn tallest(&self) -> f32 {
        self.shortest().map_or(1400.0, |h| (h * 0.9).max(160.0))
    }

    /// Before she steps out: a size that suits this computer's screens. Until one's been chosen it's the
    /// same part of the screen everywhere; a chosen one stays, unless it wouldn't fit.
    fn suit_screen(&mut self) {
        // (of an upright monitor, its width)
        let Some(h) = self.outs.iter().map(|o| o.rect.2.min(o.rect.3) as f32).filter(|h| *h > 0.0).reduce(f32::min) else { return };
        let share = crate::stats::Settings::load().share_in_games.filter(|s| (0.05..=1.0).contains(s)).unwrap_or(0.30);
        let want = match self.opts.height_chosen {
            _ if self.gaming => h * share,
            true => self.opts.height_px,
            false => (h * 0.30).max(200.0),
        };
        self.opts.height_px = want.clamp(100.0, self.tallest()).round();
        self.ppm = self.opts.height_px / self.model.height;
    }

    fn set_ease(&mut self, on: bool) {
        self.ease = on;
        crate::stats::Settings { ease_in_games: Some(on), ..crate::stats::Settings::load() }.save();
        self.publish_stats();
    }

    /// How many frames a second to draw right now.
    fn fps(&self) -> u32 {
        let game = if self.gaming { self.hand.is_none() } else { self.snapshot.fullscreen() };
        let most = if self.ease && game { 30 } else { 1000 };
        self.opts.fps.min(most).clamp(10, 1000)
    }

    /// The graphics card was reset (a driver fault, a game crashing it): everything she had on it is gone.
    /// Load her pictures again and start afresh on it.
    fn gpu_lost(&mut self) {
        eprintln!("gpu: lost it — setting it up again");
        self.gpu_seq += 1;
        for o in &mut self.outs {
            (o.surface, o.config, o.drawn) = (None, None, None);
        }
        (self.renderer, self.adapter, self.sharpening, self.misses) = (None, None, None, 0);
        self.avatar_seq += 1;
        if let Some(c) = &mut self.change {
            c.ready = None;
        }
        self.load_again(1);
    }

    fn load_again(&self, wait: u64) {
        let (path, tx) = (self.opts.model.clone(), self.again_tx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(wait));
            let _ = tx.send(crate::model::load(&path).map(|mut m| {
                crate::pethand::add_to_model(&mut m);
                m
            }));
        });
    }

    fn gpu_again(&mut self, m: Result<Model>) {
        if self.renderer.is_some() {
            return;
        }
        let set_up = m.and_then(|m| {
            if m.textures.len() != self.model.textures.len() {
                return Err(anyhow!("her file has changed"));
            }
            self.model.textures = m.textures;
            (0..self.outs.len()).filter(|&i| self.outs[i].size.0 > 0 && !self.outs[i].away).collect::<Vec<_>>().into_iter().try_for_each(|i| self.init_gpu(i))
        });
        if let Err(e) = set_up {
            eprintln!("gpu: not back yet: {e:#}");
            for o in &mut self.outs {
                (o.surface, o.config) = (None, None);
            }
            (self.renderer, self.adapter) = (None, None);
            return self.load_again(3);
        }
        if self.renderer.is_none() {
            // (she's hidden, with no overlay to set it up for: put them back for a moment)
            (0..self.outs.len()).for_each(|i| self.remap(i));
        }
        eprintln!("gpu: back");
        // someone who was on her way in was loaded onto the card as it was
        let coming = self.shared.lock().unwrap().avatar.clone();
        if self.change.is_some() && coming != std::path::Path::new(&self.opts.model) {
            self.load_avatar(coming);
        }
    }

    /// Take an empty overlay off its monitor: even a wholly see-through one keeps a game from having the
    /// screen to itself.
    fn unmap(&mut self, i: usize) {
        let o = &mut self.outs[i];
        if o.away || self.renderer.is_none() {
            return;
        }
        (o.surface, o.config, o.drawn, o.away) = (None, None, None, true);
        o.last_region = Vec::new();
        o.layer.wl_surface().attach(None, 0, 0);
        o.layer.wl_surface().commit();
        if self.gaming {
            self.renew(i);
        }
        if debug() {
            eprintln!("debug: overlay {i} is off");
        }
    }

    /// A new overlay in place of the old one, not on the screen yet. (Older versions of Gaming Mode tell an
    /// overlay its size only once, so one that's been taken off can't be put back.)
    fn renew(&mut self, i: usize) {
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("deskmate"), Some(&self.outs[i].output));
        if let Ok(empty) = WlRegion::new(&self.compositor) {
            layer.wl_surface().set_input_region(Some(empty.wl_region()));
        }
        self.outs[i].layer = layer;
    }

    /// ...and put it back. (The desktop answers with its size, and then it's drawn on: see `configure`)
    fn remap(&mut self, i: usize) {
        let o = &mut self.outs[i];
        if !std::mem::take(&mut o.away) {
            return;
        }
        dress(&o.layer);
        o.layer.commit();
        if debug() {
            eprintln!("debug: overlay {i} is on");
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
        let px = want.clamp(140.0, self.tallest()).round();
        if (px - cur).abs() < 0.5 {
            return;
        }
        self.opts.height_chosen = true;
        let old = self.ppm;
        self.ppm = px / self.model.height;
        self.opts.height_px = px;
        self.rebuild_world();
        if let Some(b) = self.brain.as_mut() {
            b.rescale(old / self.ppm);
        }
        let was = crate::stats::Settings::load();
        match self.shortest().filter(|_| self.gaming) {
            Some(h) => crate::stats::Settings { share_in_games: Some(px / h), ..was },
            None => crate::stats::Settings { height_px: Some(px), ..was },
        }
        .save();
        if std::env::var_os("MEDEA_DEBUG").is_some() {
            eprintln!("debug: size {cur:.0} px -> {px:.0} px");
        }
        self.sharpen();
        self.publish_stats();
    }

    /// How many real pixels she takes up for every metre, on the finest monitor.
    fn px_per_m(&self) -> f32 {
        self.ppm * self.outs.iter().map(|o| o.scale).fold(1.0, f64::max) as f32
    }

    /// Her pictures are only as sharp as her size needs. If she's bigger now, load sharper ones in the
    /// background; she carries on with the ones she has until they're there.
    fn sharpen(&mut self) {
        let need = self.px_per_m();
        let Some(r) = self.renderer.as_ref().filter(|r| need > r.sharp_to) else { return };
        if self.sharpening.is_some() {
            return;
        }
        // (with some room to grow, so the next step up doesn't need it again)
        let want = need * 1.2;
        self.sharpening = Some(want);
        let (d, q, f) = (r.device.clone(), r.queue.clone(), r.format);
        let (path, tx, seq) = (std::path::PathBuf::from(&self.opts.model), self.sharp_tx.clone(), self.gpu_seq);
        std::thread::spawn(move || {
            let r = crate::model::load(&path.to_string_lossy()).and_then(|mut m| {
                crate::pethand::add_to_model(&mut m);
                Renderer::new(d, q, f, &m, want)
            });
            let _ = tx.send((seq, path, r));
        });
    }

    fn sharpened(&mut self, path: std::path::PathBuf, r: Result<Renderer>) {
        self.sharpening = None;
        crate::model::give_back_memory();
        if path != std::path::Path::new(&self.opts.model) {
            // she's someone else by now
            return self.sharpen();
        }
        match r {
            Ok(r) => {
                if debug() {
                    eprintln!("debug: sharper pictures are in, good up to {:.0} pixels a metre", r.sharp_to);
                }
                self.renderer = Some(r);
                self.sharpen();
            }
            Err(e) => eprintln!("couldn't load sharper pictures: {e:#}"),
        }
    }

    /// Change into another avatar: who's here now runs off the side of the screen while the new one
    /// loads in the background; she then comes in from that same side.
    fn load_avatar(&mut self, path: std::path::PathBuf) {
        self.avatar_seq += 1;
        let seq = self.avatar_seq;
        if path == std::path::Path::new(&self.opts.model) {
            // back to who she already is: forget any other one still on the way
            set_identity(&self.shared, &path, &self.model);
            self.call_off_change();
            return;
        }
        // the menu shows the new choice straight away
        self.shared.lock().unwrap().avatar = path.clone();
        if let Some(b) = self.brain.as_mut() {
            match self.change.as_mut() {
                // one's already under way: just bring someone else on instead
                Some(c) => c.ready = None,
                None => self.change = Some(Change { ready: None, stay_hidden: b.is_away() }),
            }
            b.hide(&self.surfaces);
        }
        let gpu = self.renderer.as_ref().map(|r| (r.device.clone(), r.queue.clone(), r.format));
        let tx = self.avatar_tx.clone();
        let px = self.px_per_m() * self.model.height;
        std::thread::spawn(move || {
            let result = (|| {
                let mut m = crate::model::load(&path.to_string_lossy())?;
                crate::pethand::add_to_model(&mut m);
                let r = gpu.map(|(d, q, f)| Renderer::new(d, q, f, &m, px / m.height)).transpose()?;
                if r.is_some() {
                    m.free_textures();
                }
                Ok((m, r))
            })();
            let _ = tx.send(LoadedAvatar { seq, path, result });
        });
        self.publish_stats();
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
        self.publish_stats();
    }

    /// The new avatar has loaded; she waits for the old one to be out of sight.
    fn avatar_loaded(&mut self, l: LoadedAvatar) {
        if l.seq != self.avatar_seq {
            return;
        }
        if let Err(e) = &l.result {
            let name = crate::avatars::name(&l.path);
            eprintln!("couldn't load {}: {e:#}", l.path.display());
            {
                let mut s = self.shared.lock().unwrap();
                s.avatar = std::path::PathBuf::from(&self.opts.model);
                s.notice = Some(format!("Couldn't change into {name}: {e:#}"));
            }
            self.call_off_change();
            return;
        }
        match self.change.as_mut() {
            Some(c) => c.ready = Some(l),
            None => self.change_avatar(l),
        }
    }

    /// Once the old avatar is off screen and the new one is ready, swap them and bring her in.
    fn finish_change(&mut self) {
        let off = self.brain.as_ref().map(|b| b.is_hidden()).unwrap_or(false);
        if !off || self.change.as_ref().map(|c| c.ready.is_none()).unwrap_or(true) {
            return;
        }
        let Some(Change { ready: Some(l), stay_hidden }) = self.change.take() else { return };
        self.change_avatar(l);
        if !stay_hidden {
            if let Some(b) = self.brain.as_mut() {
                b.enter_from_side(&self.surfaces);
            }
        }
        self.publish_stats();
    }

    /// Step in as the loaded avatar, at the same size on screen.
    fn change_avatar(&mut self, l: LoadedAvatar) {
        let (model, renderer) = match l.result {
            Ok(x) => x,
            Err(_) => return,
        };
        if renderer.is_none() && self.renderer.is_some() {
            // the display came up while it was loading: load it again, for the GPU this time
            return self.load_avatar(l.path);
        }
        let old = self.ppm;
        let px = self.ppm * self.model.height;
        let before = self.brain.as_ref().map(|b| (b.position() * old, b.doing()));
        self.rig = Rig::new(&model);
        self.met = anim::metrics(&model, &self.rig);
        self.part_of_node = map_parts(&model);
        self.expr_ids = anim::EXPRS.iter().map(|e| model.blendshape(e)).collect();
        self.pet_hand = crate::pethand::PetHand::new(&model);
        self.renderer = renderer;
        self.model = model;
        self.ppm = px / self.model.height;
        self.opts.model = l.path.to_string_lossy().into_owned();
        self.rebuild_world();
        if let Some(b) = self.brain.as_mut() {
            b.rescale(old / self.ppm);
        }
        set_identity(&self.shared, &l.path, &self.model);
        crate::stats::Settings { avatar: Some(self.opts.model.clone()), ..crate::stats::Settings::load() }.save();
        if debug() {
            let after = self.brain.as_ref().map(|b| (b.position() * self.ppm, b.doing()));
            eprintln!("debug: changed into {} (feet px before {before:?}, after {after:?})", l.path.display());
        }
        crate::model::give_back_memory();
        self.sharpen();
        self.publish_stats();
    }

    fn save_totals(&mut self) {
        let t = self.session_totals();
        t.save();
    }

    /// All-time totals including this session.
    fn session_totals(&self) -> crate::stats::Totals {
        let mut t = self.totals;
        let bs = self.brain.as_ref().map(|b| b.stats).unwrap_or_default();
        t.seconds += self.started.elapsed().as_secs_f64();
        t.picked_up += bs.picked_up as u64;
        t.walked_m += bs.walked as f64;
        t.sat_down += bs.sat_down as u64;
        t
    }

    fn publish_stats(&mut self) {
        let el = self.stats_t.elapsed().as_secs_f32().max(1e-3);
        let tot = self.session_totals();
        let bs = self.brain.as_ref().map(|b| b.stats).unwrap_or_default();
        let mut s = self.shared.lock().unwrap();
        if el > 0.5 {
            s.fps = self.frames as f32 / el;
            s.frame_ms = if self.work_n > 0 { self.work / self.work_n as f32 * 1000.0 } else { 0.0 };
            s.cpu = self.cpu.sample();
            s.rss_mb = crate::stats::rss_mb();
            self.frames = 0;
            self.work = 0.0;
            self.work_n = 0;
            self.stats_t = Instant::now();
        }
        s.gpu = self.gpu_name.clone();
        s.uptime = self.started.elapsed().as_secs_f64();
        s.hidden = self.brain.as_ref().map(|b| b.is_hidden()).unwrap_or(false);
        s.leaving = self.brain.as_ref().map(|b| b.is_away() && !b.is_hidden()).unwrap_or(false);
        if let Some(c) = &self.change {
            (s.hidden, s.leaving) = (c.stay_hidden, false);
        }
        s.monitors = self.outs.len();
        s.height_px = self.ppm * self.model.height;
        s.fps_target = self.opts.fps;
        s.ease = self.ease;
        s.windows = self.snapshot.windows.iter().filter(|w| w.normal && !w.min).count();
        s.picked_up = bs.picked_up;
        s.walked = bs.walked;
        s.sat_down = bs.sat_down;
        s.total_time = tot.seconds;
        s.total_picked_up = tot.picked_up;
        s.total_walked = tot.walked_m;
        s.total_sat_down = tot.sat_down;
        s.launches = tot.launches;
    }

    fn tick(&mut self) {
        if self.stats_t.elapsed().as_secs_f32() >= 1.0 {
            self.publish_stats();
        }
        if self.save_t.elapsed().as_secs() >= 60 {
            self.save_t = Instant::now();
            self.save_totals();
        }
        if self.renderer.is_none() || self.regions.is_empty() {
            return;
        }
        self.finish_change();
        let work_start = Instant::now();
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().clamp(1.0 / 1000.0, 0.1);
        self.last = now;
        let met = self.met;
        if self.brain.is_none() {
            // drop in from the top of the first monitor
            let r = self.regions[0];
            let x = r.x0 + (r.x1 - r.x0) * self.opts.start_x.unwrap_or(0.8);
            let spawn = Vec2::new(x, r.y1 - met.height - 0.05);
            self.brain = Some(Brain::new(self.regions.clone(), spawn));
            if std::mem::take(&mut self.pending_toggle) {
                self.toggle();
            }
            self.hint = self.gaming.then(Instant::now);
        }
        self.move_hand(dt);
        let brain = self.brain.as_mut().unwrap();
        let was_hidden = brain.is_hidden();
        let (pose, placement) = brain.update(dt, &self.surfaces, &met);
        let now_hidden = brain.is_hidden();
        let clip = brain.enter_clip;
        let clip_below = brain.clip_below;
        if now_hidden {
            self.exit |= self.leaving;
            if !was_hidden {
                self.publish_stats();
            }
            // off screen: clear each monitor once, then do nothing
            for i in 0..self.outs.len() {
                self.draw_output(i, (-1e6, -1e6, -1e6 + 1.0, -1e6 + 1.0), false, None);
            }
            return;
        }
        if was_hidden {
            self.publish_stats();
        }
        let m = &self.model;
        let brain = self.brain.as_mut().unwrap();

        // pose → skeleton → placement → physics → skin
        let prev_hips = self.rig.pos(m.humanoid["hips"]);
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
        let hips = self.rig.pos(m.humanoid["hips"]);
        if brain.teleported || (hips - prev_hips).length() > 1.5 {
            self.rig.reset_springs();
            brain.teleported = false;
        }
        let follow = if brain.is_grabbed() { 0.3 } else { 0.6 };
        self.rig.carry_springs(hips - prev_hips, follow, dt);
        let touch = brain.pet_hand().map_or(0.0, |(t, len)| anim::pet_hand(t, len).1);
        self.rig.set_ears(self.ears.update(dt, touch));
        self.rig.ground = brain.ground();
        self.rig.simulate_springs(m, dt);
        let ex: Vec<(usize, f32)> = self.expr_ids.iter().zip(&pose.expr).filter_map(|(id, w)| id.map(|i| (i, *w))).collect();
        self.rig.set_expressions(m, &ex);
        self.rig.prepare(m, brain.pet_hand().is_some());
        self.pet_hand.update(m, &mut self.rig, brain.pet_hand(), dt);

        // character bounds in world metres
        let (lo, hi) = self.rig.bounds();
        let (x0, y0, x1, y1) = (lo.x, lo.y, hi.x, hi.y);

        for i in 0..self.outs.len() {
            // while she climbs in from the top, only show her on the monitor she's entering
            let allowed = match clip {
                Some(c) => {
                    let o = &self.outs[i];
                    let left = (o.rect.0 / self.ppm as f64) as f32;
                    let top = ((Y_REF - o.rect.1) / self.ppm as f64) as f32;
                    let right = left + (o.rect.2 / self.ppm as f64) as f32;
                    let bottom = top - (o.rect.3 / self.ppm as f64) as f32;
                    c.x >= left && c.x <= right && c.y <= top && c.y >= bottom
                }
                None => true,
            };
            self.draw_output(i, (x0, y0, x1, y1), allowed, clip_below);
        }
        self.frames += 1;
        self.shown += 1;
        self.work += work_start.elapsed().as_secs_f32();
        self.work_n += 1;
        if debug() && self.fps_t.elapsed().as_secs_f32() > 2.0 {
            eprintln!("debug: {:.1} fps", self.shown as f32 / self.fps_t.elapsed().as_secs_f32());
            self.shown = 0;
            self.fps_t = Instant::now();
        }
    }

    fn draw_output(&mut self, i: usize, bounds: (f32, f32, f32, f32), allowed: bool, clip_below: Option<crate::render::Clip>) {
        let ppm = self.ppm;
        let over = self.over(i);
        let touchable = !self.gaming || self.hand.is_some();
        let r = self.renderer.as_mut().unwrap();
        let o = &mut self.outs[i];
        let s = o.scale as f32;
        let ppm_px = ppm * s;
        let world_left = (o.rect.0 / ppm as f64) as f32;
        let world_top = ((Y_REF - o.rect.1) / ppm as f64) as f32;
        // her bounding box in this monitor's buffer pixels
        let pad = 24.0 * s;
        let bx0 = (bounds.0 - world_left) * ppm_px - pad;
        let bx1 = (bounds.2 - world_left) * ppm_px + pad;
        let by0 = (world_top - bounds.3) * ppm_px - pad;
        let by1 = (world_top - bounds.1) * ppm_px + pad;
        // behind the taskbar: nothing below the edge and behind it is drawn
        r.clip = clip_below;
        let (w, h) = (o.pixels().0 as f32, o.pixels().1 as f32);
        let visible = allowed && bx1 > 0.0 && by1 > 0.0 && bx0 < w && by0 < h && bx1 > bx0.max(0.0) + 1.0 && by1 > by0.max(0.0) + 1.0;
        // (it's back on a little before she gets there)
        let near = 200.0 * s;
        let close = !over.is_empty() || allowed && bx1 > -near && by1 > -near && bx0 < w + near && by0 < h + near;
        if close {
            o.idle = None;
            if o.away {
                return self.remap(i);
            }
        } else if o.idle.get_or_insert_with(Instant::now).elapsed().as_secs_f32() > 1.5 {
            return self.unmap(i);
        }
        let (Some(surface), Some(config)) = (&o.surface, &o.config) else { return };
        if !visible && o.blank && over.is_empty() {
            return;
        }
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            other => {
                if debug() {
                    eprintln!("surface {i}: {other:?}, reconfiguring");
                }
                surface.configure(&r.device, config);
                self.misses += 1;
                if self.misses == 45 {
                    // (it isn't coming right by itself)
                    let _ = self.msg_tx.send(Msg::GpuLost(self.gpu_seq));
                }
                return;
            }
        };
        self.misses = 0;
        // what changes on the screen: where she was and where she is now. The desktop needn't redo the rest
        let mut changed = None;
        if !visible {
            r.clear(&frame.texture.create_view(&Default::default()));
            o.blank = true;
            changed = None;
            o.drawn = None;
        } else if o.can_copy {
            let cx = bx0.max(0.0) as u32;
            let cy = by0.max(0.0) as u32;
            let cx1 = (bx1 as u32).min(config.width);
            let cy1 = (by1 as u32).min(config.height);
            let here = (cx, cy, cx1 - cx, cy1 - cy);
            if let Some((x, y, w, h)) = o.drawn.replace(here) {
                let (x0, y0) = (x.min(here.0), y.min(here.1));
                changed = Some(wgpu::Rect { x: x0, y: y0, w: (x + w).max(here.0 + here.2) - x0, h: (y + h).max(here.1 + here.3) - y0 });
            }
            r.render_cropped(&frame.texture, config.width, config.height, (cx, cy, cx1 - cx, cy1 - cy), world_left, world_top, &self.rig, &self.model, ppm_px, self.opts.opacity);
            o.blank = false;
        } else {
            let view = frame.texture.create_view(&Default::default());
            let vp = region_projection(world_left, world_top, w, h, ppm_px);
            r.render(&view, config.width, config.height, &self.rig, &self.model, vp, ppm_px, self.opts.opacity);
            o.blank = false;
        }
        if !over.is_empty() {
            let (format, key) = (config.format, (config.height, self.gpu_seq));
            if self.sprites.as_ref().is_none_or(|s| s.made_for != key) {
                match Sprites::new(&r.device, &r.queue, format, (config.width, config.height), self.gpu_seq) {
                    Ok(s) => self.sprites = Some(s),
                    Err(e) => eprintln!("pictures: {e:#}"),
                }
            }
            if let Some(s) = &self.sprites {
                s.draw(&r.device, &r.queue, &frame.texture.create_view(&Default::default()), (w, h), &over);
            }
            // (the whole overlay has changed, now and next time)
            (o.blank, o.drawn, changed) = (false, None, None);
        } else if self.sprites.is_some() && self.hint.is_none_or(|t| t.elapsed().as_secs_f32() > HINT) {
            self.sprites = None;
        }
        // input region: cells of this monitor covered by her (in Gaming Mode a game's clicks are never hers)
        const CELL: i32 = 12;
        let (lw, lh) = (o.size.0 as i32, o.size.1 as i32);
        let mut rects = Vec::new();
        if visible && touchable {
            let cols = (lw + CELL - 1) / CELL;
            let rows = (lh + CELL - 1) / CELL;
            let mut grid = vec![false; (cols.max(0) * rows.max(0)) as usize];
            for v in self.rig.spots.iter().filter(|v| !clip_below.is_some_and(|c| c.hides(v.to_array()))) {
                let sx = ((v.x - world_left) * ppm) as i32 / CELL;
                let sy = ((world_top - v.y) * ppm) as i32 / CELL;
                if sx >= 0 && sy >= 0 && sx < cols && sy < rows {
                    grid[(sy * cols + sx) as usize] = true;
                }
            }
            for y in 0..rows {
                let mut x = 0;
                while x < cols {
                    if grid[(y * cols + x) as usize] {
                        let s0 = x;
                        while x < cols && grid[(y * cols + x) as usize] {
                            x += 1;
                        }
                        rects.push((s0 * CELL - CELL / 2, y * CELL - CELL / 2, (x - s0) * CELL + CELL, CELL * 2));
                    } else {
                        x += 1;
                    }
                }
            }
        }
        r.queue.present_with_damage(frame, changed.as_slice());
        if rects != o.last_region {
            if let Ok(region) = WlRegion::new(&self.compositor) {
                for &(x, y, w, h) in &rects {
                    region.add(x, y, w, h);
                }
                o.layer.wl_surface().set_input_region(Some(region.wl_region()));
                o.layer.wl_surface().commit();
            }
            o.last_region = rects;
        }
    }

    /// She's let go of, with the mouse or hand at `at`.
    fn drop_her(&mut self, at: Option<Vec2>, t: Option<f64>) {
        let hips = self.rig.pos(self.model.humanoid["hips"]);
        let feet = Vec2::new(hips.x, hips.y - self.met.hips_h);
        // where her feet really are (above her hips when she's upside down)
        let fy = ["leftFoot", "rightFoot"].iter().filter_map(|b| self.model.humanoid.get(*b)).map(|&n| self.rig.pos(n).y).reduce(f32::max).unwrap_or(feet.y);
        let rot = self.body_rot;
        if let Some(b) = self.brain.as_mut() {
            if let Some(p) = at {
                b.cursor_moved(p, t);
            }
            b.release(feet, hips.y, rot, fy, &self.surfaces);
        }
    }

    /// Which body part is under a world point (front-most skinned vertex within a few pixels).
    fn pick(&mut self, p: Vec2) -> Option<Part> {
        crate::stage::pick(&mut self.rig, &self.model, &self.part_of_node, self.ppm, p)
    }

    fn add_output(&mut self, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if self.outs.iter().any(|o| o.output == output) {
            return;
        }
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(qh, surface, Layer::Overlay, Some("deskmate"), Some(&output));
        dress(&layer);
        if let Ok(empty) = WlRegion::new(&self.compositor) {
            layer.wl_surface().set_input_region(Some(empty.wl_region()));
        }
        let exact = self.scaling.as_ref().map(|(m, v)| (m.get_fractional_scale(layer.wl_surface(), qh, layer.wl_surface().clone()), v.get_viewport(layer.wl_surface(), qh, ())));
        layer.commit();
        self.outs.push(Out {
            output,
            layer,
            rect: (0.0, 0.0, 0.0, 0.0),
            size: (0, 0),
            mode: (0, 0),
            scale: 1.0,
            exact,
            drawn: None,
            surface: None,
            config: None,
            can_copy: false,
            blank: false,
            idle: None,
            away: false,
            last_region: Vec::new(),
        });
        let i = self.outs.len() - 1;
        self.update_rect(i);
        if debug() {
            eprintln!("debug: new monitor {:?}", self.outs[i].rect);
        }
    }
}

impl Out {
    /// The overlay's size in real pixels.
    fn pixels(&self) -> (u32, u32) {
        let n = |x: u32| ((x as f64 * self.scale).round() as u32).max(1);
        (n(self.size.0), n(self.size.1))
    }
}

/// The desktop says how large things are on the monitor an overlay is on.
impl Dispatch<WpFractionalScaleV1, wl_surface::WlSurface> for App {
    fn event(app: &mut Self, _: &WpFractionalScaleV1, e: wp_fractional_scale_v1::Event, surface: &wl_surface::WlSurface, _: &Connection, _: &QueueHandle<Self>) {
        let wp_fractional_scale_v1::Event::PreferredScale { scale } = e else { return };
        if let Some(i) = app.out_index(surface) {
            app.outs[i].scale = scale as f64 / 120.0;
            if debug() {
                eprintln!("debug: monitor {i} is at {:.0} %", app.outs[i].scale * 100.0);
            }
            app.reconfigure(i);
            app.sharpen();
        }
    }
}
impl Dispatch<WpFractionalScaleManagerV1, ()> for App {
    fn event(_: &mut Self, _: &WpFractionalScaleManagerV1, _: <WpFractionalScaleManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WpViewporter, ()> for App {
    fn event(_: &mut Self, _: &WpViewporter, _: <WpViewporter as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WpViewport, ()> for App {
    fn event(_: &mut Self, _: &WpViewport, _: <WpViewport as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, factor: i32) {
        if let Some(i) = self.out_index(surface) {
            if self.outs[i].exact.is_some() {
                return;
            }
            self.outs[i].scale = factor.max(1) as f64;
            surface.set_buffer_scale(factor.max(1));
            self.reconfigure(i);
            self.sharpen();
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.add_output(qh, output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        // (older versions of Gaming Mode don't tell an overlay that the screen has changed, say to a television)
        let now = self.outputs.info(&output).and_then(|o| o.modes.iter().find(|m| m.current).map(|m| (m.dimensions.0.max(0) as u32, m.dimensions.1.max(0) as u32)));
        if let (true, Some(m)) = (self.gaming, now) {
            if let Some(i) = self.outs.iter_mut().position(|o| o.output == output && !o.away && o.size.0 > 0 && std::mem::replace(&mut o.mode, m) != m && o.size != m) {
                self.unmap(i);
                self.remap(i);
            }
        }
        if let Some(i) = self.outs.iter().position(|o| o.output == output) {
            self.update_rect(i);
            self.rebuild_world();
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if let Some(i) = self.outs.iter().position(|o| o.output == output) {
            let mut o = self.outs.remove(i);
            o.surface = None;
            drop(o);
            self.rebuild_world();
        }
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if let Some(i) = self.out_index(layer.wl_surface()) {
            let mut o = self.outs.remove(i);
            o.surface = None;
            self.rebuild_world();
        }
        if self.outs.is_empty() {
            self.exit = true;
        }
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        let (w, h) = configure.new_size;
        let Some(i) = self.out_index(layer.wl_surface()) else { return };
        if w == 0 || h == 0 {
            return;
        }
        let changed = (w, h) != self.outs[i].size;
        self.outs[i].size = (w, h);
        self.update_rect(i);
        if self.outs[i].away {
            return;
        }
        if self.brain.is_none() {
            self.suit_screen();
        }
        if self.outs[i].surface.is_none() {
            if let Err(e) = self.init_gpu(i) {
                eprintln!("error: {e:#}");
                if self.renderer.is_none() {
                    self.exit = true;
                }
                return;
            }
        } else if changed {
            self.reconfigure(i);
        }
        self.rebuild_world();
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if debug() {
            eprintln!("debug: seat capability {capability:?}");
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let Some(i) = self.out_index(&ev.surface) else { continue };
            // during a drag, positions stay relative to the monitor where it started (and may be outside it)
            let oi = if self.pressed { self.press_out.unwrap_or(i) } else { i };
            let (ox, oy, _, _) = self.outs[oi].rect;
            let (sx, sy) = ev.position;
            let wp = self.global_to_world(ox + sx, oy + sy);
            let et = match ev.kind {
                // (with the controller at work too, everything goes by one clock)
                _ if self.gaming => Some(self.started.elapsed().as_secs_f64()),
                PointerEventKind::Motion { time } | PointerEventKind::Press { time, .. } | PointerEventKind::Release { time, .. } => Some(time as f64 / 1000.0),
                _ => None,
            };
            if debug() && !matches!(ev.kind, PointerEventKind::Motion { .. }) {
                eprintln!("debug: pointer {:?} on monitor {i} at {:.0},{:.0} part={:?}", ev.kind, ox + sx, oy + sy, self.pick(wp));
            }
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.hover = Some(wp);
                    if let Some(b) = self.brain.as_mut() {
                        b.cursor_moved(wp, et);
                    }
                }
                PointerEventKind::Leave { .. } => {
                    if !self.pressed {
                        self.hover = None;
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    if button == BTN_LEFT {
                        if let Some(part) = self.pick(wp) {
                            self.pressed = true;
                            self.press_out = Some(i);
                            let hips = self.rig.pos(self.model.humanoid["hips"]);
                            if let Some(b) = self.brain.as_mut() {
                                b.grab(part, wp, hips.x, et.unwrap_or(0.0));
                            }
                        }
                    } else if button == BTN_RIGHT {
                        if let Some(b) = self.brain.as_mut() {
                            b.pet();
                        }
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    if button == BTN_LEFT && self.pressed {
                        self.pressed = false;
                        self.press_out = None;
                        self.drop_her(Some(wp), et);
                    }
                }
                _ => {}
            }
        }
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);
