// (no black console window on Windows)
#![cfg_attr(windows, windows_subsystem = "windows")]

mod anim;
mod avatars;
#[allow(dead_code)]
mod anatomy;
mod brain;
mod cloth;
mod contact;
mod cover;
#[cfg_attr(windows, path = "win_desktop.rs")]
mod desktop;
mod ears;
mod gait;
#[cfg(not(windows))]
mod gaming;
mod hair;
mod hat;
mod knight;
#[cfg_attr(windows, path = "win_link.rs")]
mod kwin;
mod link;
mod lod;
mod model;
mod pethand;
mod moves;
mod preview;
mod tail;
mod render;
mod rig;
#[cfg(not(windows))]
mod sprite;
mod stage;
mod stats;
mod status;
#[cfg_attr(windows, path = "win_tray.rs")]
mod tray;
mod update;

#[derive(Clone)]
pub struct Options {
    pub model: String,
    pub height_px: f32,
    /// she was told how tall to be, now or before: otherwise it goes by the screen
    pub height_chosen: bool,
    pub fps: u32,
    pub opacity: f32,
    pub start_x: Option<f32>,
}

const HELP: &str = "Deskmate — a VRM desktop companion for KDE Plasma (Wayland) and Windows

USAGE:
    deskmate [OPTIONS] [MODEL.vrm]
    deskmate --toggle | --quit
    deskmate --preview MODEL.vrm OUT.png

OPTIONS:
    --height PX      on-screen height of the character in pixels (default: the size last chosen
                     from the tray menu, or about 0.3 of the screen)
    --size PX        make a running copy that tall (also: --size bigger, --size smaller)
    --fps N          frames per second, for this run (default: the FPS target last chosen from the
                     tray menu, or 60)
    --opacity F      0.2 – 1.0 (default 1.0)
    --start X        horizontal start position, 0 – 1 across the screen (default 0.8)
    --toggle         hide a running instance (she runs off) or bring her back
    --quit           stop a running instance
    --avatar NAME    switch to an installed avatar, or to a .vrm file; on its own, lists them
    --as NAME        the same, but starts her if she isn't running
    --running        exit with 0 if a copy is running, 1 if not
    --update         have a running copy fetch and install a newer version, if there is one
    --version        print the version
    --preview        render a sheet of poses to a PNG and exit (no desktop needed)

MOUSE:
    left-drag        pick her up by whatever you grab: head, arms, legs or body; let go to drop or throw
    right-click      pat her

GAMING MODE (SteamOS):
    opened from the Steam library she walks about on top of whatever game is running; opened again,
    she goes. Press and hold both sticks to pick her up, pat her and so on; B goes back to the game.

TRAY ICON:
    left-click       hide her / bring her back
    middle-click     usage stats
    right-click      menu: hide or bring back, avatar, size, usage stats, update, quit
";

fn main() {
    // started from a command line, she answers there
    #[cfg(windows)]
    // SAFETY: it only fails if there's no command line, and then there's nothing to answer to
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
    if let Err(e) = start() {
        eprintln!("Error: {e:#}");
        tray::complain(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn start() -> anyhow::Result<()> {
    // (before anything else is running: it changes the environment)
    #[cfg(not(windows))]
    let gaming = gaming::display();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{HELP}");
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Deskmate {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--running") {
        std::process::exit(if kwin::is_running() { 0 } else { 1 });
    }
    if args.iter().any(|a| a == "--quit") {
        if kwin::send_quit() {
            eprintln!("asked the running copy to quit");
        } else {
            eprintln!("no running copy found");
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--update") {
        if kwin::send_update() {
            eprintln!("asked the running copy to update");
        } else {
            eprintln!("no running copy found that can update");
        }
        return Ok(());
    }
    // (just put in the place of an older copy, which is on its way out)
    if let Some(i) = args.iter().position(|a| a == "--updated") {
        args.remove(i);
        for _ in 0..150 {
            if !kwin::is_running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--size") {
        let px = match args.get(i + 1).map(|s| s.as_str()) {
            Some("bigger") => 0,
            Some("smaller") => -1,
            Some(n) => n.parse::<i32>().ok().filter(|n| *n > 50).unwrap_or(0),
            None => 0,
        };
        if kwin::send_size(px) {
            eprintln!("asked the running copy to change size");
        } else {
            eprintln!("no running copy found");
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--toggle") {
        if kwin::send_toggle() {
            eprintln!("asked the running copy to hide or come back");
        } else {
            eprintln!("no running copy found");
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--avatar") {
        return choose_avatar(args.get(i + 1).map(|s| s.as_str()));
    }
    if let Some(i) = args.iter().position(|a| a == "--as") {
        let running = kwin::is_running();
        choose_avatar(Some(args.get(i + 1).map(|s| s.as_str()).unwrap_or("Medea")))?;
        if running {
            return Ok(());
        }
        args.drain(i..args.len().min(i + 2));
    }
    if let Some(i) = args.iter().position(|a| a == "--preview") {
        let model = args.get(i + 1).cloned().unwrap_or_else(|| default_model());
        let out = args.get(i + 2).cloned().unwrap_or_else(|| "preview.png".into());
        return preview::run(&model, &out);
    }
    let settings = stats::Settings::load();
    let saved = settings.height_px.filter(|h| (100.0..=2000.0).contains(h));
    let mut opts = Options { model: default_model(), height_px: saved.unwrap_or(320.0), height_chosen: saved.is_some(), fps: settings.fps.unwrap_or(60), opacity: 1.0, start_x: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--height" => {
                if let Some(h) = it.next().and_then(|v| v.parse().ok()) {
                    (opts.height_px, opts.height_chosen) = (h, true);
                }
            }
            "--fps" => opts.fps = it.next().and_then(|v| v.parse().ok()).unwrap_or(opts.fps),
            "--opacity" => opts.opacity = it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0).clamp(0.2, 1.0),
            "--start" => opts.start_x = it.next().and_then(|v| v.parse::<f32>().ok()).map(|v| v.clamp(0.05, 0.95)),
            s if !s.starts_with("--") => opts.model = s.to_string(),
            other => eprintln!("ignoring unknown option {other}"),
        }
    }
    if !std::path::Path::new(&opts.model).exists() {
        anyhow::bail!("model not found: {} (pass the path to your .vrm file)", opts.model);
    }
    #[cfg(not(windows))]
    if let Some(d) = gaming {
        if gaming::hand_over(&d) {
            return Ok(());
        }
        std::env::set_var("WAYLAND_DISPLAY", d);
        return desktop::run(opts, true);
    }
    // she's here already: no second one, but she comes back if she was hidden
    #[cfg(not(windows))]
    if kwin::send_show() {
        eprintln!("she's running already");
        return Ok(());
    }
    #[cfg(not(windows))]
    return desktop::run(opts, false);
    #[cfg(windows)]
    desktop::run(opts)
}

/// `--avatar NAME` (an installed one) or `--avatar FILE.vrm`: she changes on the spot if she's running,
/// and it's remembered for next time. With nothing after it, lists what's installed.
fn choose_avatar(which: Option<&str>) -> anyhow::Result<()> {
    let names: Vec<String> = avatars::list().iter().map(|p| avatars::name(p)).collect();
    let Some(which) = which else {
        println!("installed avatars:");
        for n in &names {
            println!("  {n}");
        }
        println!("choose one with --avatar NAME, or --avatar path/to/file.vrm");
        return Ok(());
    };
    let Some(path) = avatars::find(which) else {
        anyhow::bail!("no avatar called \"{which}\" (installed: {})", names.join(", "));
    };
    let p = path.to_string_lossy().into_owned();
    if kwin::send_avatar(&p) {
        println!("asked her to change into {}", avatars::name(&path));
    } else {
        // make sure it loads before settling on it
        model::load(&p)?;
        stats::Settings { avatar: Some(p), ..stats::Settings::load() }.save();
        println!("she'll be {} from the next start", avatars::name(&path));
    }
    Ok(())
}

/// The avatar chosen last, otherwise Medea.
fn default_model() -> String {
    stats::Settings::load().avatar.and_then(|a| avatars::saved(&a)).unwrap_or_else(avatars::medea).to_string_lossy().into_owned()
}
