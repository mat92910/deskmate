# Deskmate

Medea lives on your KDE Plasma desktop. She drops in from the top of the screen, stands and walks along
the taskbar and the top edges of your windows, and idles. Put her down on an edge and she sits there,
with her own set of sitting idles, until you pick her up again. Pick her up by any part of her body and
she hangs from that point and swings with her hair and coat flying. Let go to drop her onto a window or
throw her.

Written in Rust. Runs natively on Wayland, and on Windows 10 and 11.

## Just want to use it?

Get the ready-made package from the [download page](https://github.com/mat92910/deskmate/releases/latest):
one for SteamOS, CachyOS and other Linux with KDE Plasma, one for Windows. Unpack it and open `READ ME FIRST.txt`. Nothing else is needed.

## Branches

- `main`: the finished versions, the same as on the download page.
- `beta`: where new work happens. When it's ready it's merged into `main`.

## Requirements

- KDE Plasma 6 on Wayland (CachyOS default). Plasma 5 should work too.
- A Vulkan driver: `vulkan-radeon` (AMD), `vulkan-intel` (Intel) or `nvidia-utils` (NVIDIA).
- Rust and build tools:

  ```
  sudo pacman -S --needed rustup base-devel
  rustup default stable
  ```

## Install

From this folder:

```
./install.sh              # builds and installs to ~/.local
./install.sh --autostart  # same, and starts her when you log in
```

This puts the program in `~/.local/bin/deskmate`, your model in
`~/.local/share/deskmate/Medea.vrm`, and adds **Deskmate** to the app launcher. Right-click
the launcher entry (in the app menu, or pinned to the taskbar) to change avatar, hide her or quit.

**Updating:** `git pull`, then run `./install.sh` here.
If she's running, the installer restarts her as the new version. `deskmate --version` tells you
which one you have.

## Run without installing

```
cargo run --release -- Medea.vrm
```

## Controls

| Action | What happens |
| --- | --- |
| Left-drag her head or hair | She hangs from the top of her head, legs kicking |
| Left-drag a hand or arm | She hangs from that hand, arm stretched up |
| Left-drag a foot or leg | She swings over and hangs upside down |
| Left-drag her body or coat | She folds over the cursor like a ragdoll |
| Move fast while holding her | She swings like a pendulum |
| Let go with a window edge between her hips and feet | She sits on the edge, legs over the side |
| Let go upside down with an edge between her feet (above) and hips (below) | She grabs the edge and climbs up to sit on it: on a window, sometimes from behind it (hidden below its edge until she's up) and sometimes up its front with her back to you, turning round once she's on top |
| Let go below the bottom of the desktop (or she falls past it) | She jumps back up, catches the top of the taskbar from behind, pulls herself up and sits on it |
| Let go anywhere else | She tumbles upright, falls and lands on the next edge below, or gets thrown |
| Right-click | Pet her on the head |

Clicks anywhere else go straight through to whatever is underneath.

## Tray icon

While she's running, Medea has an icon in the system tray (your taskbar's status area).

| On the icon | What happens |
| --- | --- |
| Left-click | Hide her, or bring her back |
| Middle-click | Usage stats |
| Hover | Frame rate, CPU and memory at a glance (renewed every minute; middle-click for the numbers right now) |
| Right-click | Menu: **Hide Medea** / **Bring Medea back**, **Avatar**, **App icon**, **Size**, **FPS target**, **Usage stats**, **Check for updates**, **Quit** |

- **Update now** appears at the top of the menu when a newer version is out (see [Updates](#updates)).
- **Hide:** she gets up if she's sitting or lying, runs off the nearest side of your desktop
  (monitors side by side count as one desktop), and the app stops drawing until you call her back.
- **Bring back:** she hangs upside down from the top of the monitor your mouse is on, right above
  the pointer, looks around, then lets go, flips upright and lands on whatever is below.
- **App icon:** whose face is on the tray icon and in the app menu: any installed avatar, or **Same as avatar** to have it
  follow whoever is on screen. (On Windows it's called **Icon** and changes the taskbar's notification icon only.)
- **Size:** Small, Medium, Large or Huge, or a step **Bigger** / **Smaller**. She changes size right
  where she is, whatever she's doing, and keeps that size next time (it's saved in
  `~/.config/deskmate/settings.json`). `deskmate --size 400` (or `--size bigger`,
  `--size smaller`) does the same from a terminal or a keyboard shortcut.
- **FPS target:** 30, 60, 120, 165 or 240 frames a second. More is smoother and works the computer harder;
  30 saves the most battery. It changes at once and is kept for next time. More than your screen's own
  refresh rate can't be seen.
  With **30 fps during full-screen games** ticked (it is, to begin with), she eases off by herself
  whenever a window fills the screen, and goes back to your target afterwards.
- Any screen will do: any resolution, any scaling (125 %, 150 %, 175 %...), upright ones, several with
  different scaling. Until you choose a size she's about a third as tall as the screen.
- She's drawn at exactly your screen's own pixels, with only as many triangles as show at her size. While
  she's hidden, or on another monitor, nothing of hers is on the screen at all.
- If the graphics card is reset (a driver fault, say), she's back a few seconds later.
- **Usage stats** opens a notification: how long she's been running, frame rate and time per frame,
  CPU and memory use, which GPU she renders on, plus how many times you've picked her up and how far
  she's walked, this session and all time (kept in `~/.local/state/deskmate/stats.json`).
- Hide/show also works from a terminal (`deskmate --toggle`) and from the launcher entry's
  right-click menu, so you can bind it to a keyboard shortcut in System Settings.

If Plasma's tray restarts, the icon comes back by itself.

## What she does

Whether she stands or sits only changes when you move her. She never sits down or gets up on her own
(if the window she sits on closes, she drops to the next edge below and stays sitting).

- **Standing:** breathes and blinks, her weight on one leg (she changes legs now and then); walks along the edge she's on
  (on a window she stays on that window; on the taskbar she can walk between side-by-side
  monitors); stretches (both arms overhead, one arm behind her head
  held by the other, one arm pulled across her chest); waves now and then and always when your cursor
  comes close; points at your cursor; looks around; bows; yawns; jumps for joy; thinks something over; crouches
  for a look at what's below; shakes herself like a wet wolf.
- **Sitting:** hands on her knees by default; swings her legs; sits cross-legged; lies on her side with
  her head propped on her hand; lies on her stomach with her chin on one arm, the other hanging over the
  edge and her feet kicking; dozes off and wakes with a start; hugs
  her knees; leans back on her hands to watch the sky; has a good stretch; crosses one leg over the other;
  scratches behind her ear. When lying, she lies towards whichever side of the edge has more room.
- **Being petted (right-click):** a soft white glove pops up, comes down onto her head and strokes it, its fingers following
  the shape of her head and her hair lying flat under the palm, then lifts away wrist first (right-click
  again to keep it going). She keeps whatever pose she's in and reacts in its own way: standing, she
  bounces on her toes with her fists together under her chin; sitting, she tips her head up into the hand and
  kicks both feet; swinging her legs, she swings them faster; cross-legged, she rocks with the
  strokes; lying on her side, she nuzzles into the hand and kicks her top leg; lying on her stomach,
  her feet go kicking.

**Changing avatar:** right-click the tray icon and pick one under **Avatar**. Whoever is on
screen runs off the nearest side; the new one leans in from that same side for a look round, then walks
on and waves. She keeps the same size, and it's remembered for next time. (If she's hidden, she changes
out of sight and stays hidden.) The list is every `.vrm` file in
`~/.local/share/deskmate`; the installer puts Medea, Sora, Joeph and Erune there, and any other VRM 0.x
model you drop in shows up by itself, named after its file. From a terminal: `deskmate --avatar`
lists them, `deskmate --avatar Sora` switches. Her launcher's right-click menu lists the avatars
that were there when the installer last ran, so run it again after adding one.

**Whose they are:** Medea, Sora, Joeph and Erune are mat92910's own. They come with the app for your own use: please don't pass
them on or sell them.

**Materials:** the avatars are lit as real metal, cloth, leather, hair and skin, with reflections and
shadows that follow her pose; any other VRM keeps its usual toon shading. An avatar opts in per
material with `_DeskMateSurface` (1 solid, 2 skin, 3 hair, 4 eye, 5 cloth) among its MToon float properties,
plus `_DeskMateNormal` and `_DeskMateOrm` textures. Elsewhere she shows as an ordinary toon-shaded VRM.

**Held:** her arms and legs have a weight of their own. They trail behind when she's swung, go on a little when she stops
and come back to how they hang. The further out a joint or the swing goes, the more it's held back, so nothing stops
dead (`Limp` and `soft` in `src/anim.rs`). In the air, her clothes ease into a sudden change of shape in the same way.

**Loose clothes:** Medea's tailcoat and Sora's skirt hang under gravity, fall over her legs, and are
swept back along the seat when she sits down (`src/cloth.rs`). Cloth never goes through itself or lies in
a heap: strips of it can't cross, and if a sudden move would still fold it through itself, it's smoothed
out before it's drawn. Separate pieces (Sora's banner, side panels and back) are kept out of each
other by "divide and truncate" (`src/contact.rs`, from Newton Physics by way of NeDO; Apache License 2.0,
see `licenses/`). The avatar describes them in a `deskMateCloth` object inside its VRM data: grids of
bones for the cloth (`null` where there's none), vents, hinged plates, and the limbs they must stay out of.
A grid marked `stiff` is armour instead: rows of metal plates, each hinged to the one above, that keep their
whole length off her legs (`thick`: how far each reaches in towards them).
A skirt that goes all the way round is sewn shut where its two ends meet.
A grid marked `open` is a robe that's open in front: when she sits, all of it is swept back along the seat.
`swept` lists single columns that do so, such as the long tails of a coat that's short in front.
`hold` makes long clothes go back to the shape they were made in once she's upright and calm; as soon as she moves
they let go and flow. Spring bones can do the same (`deskMateHold`, and `deskMateHang` for which way each one points).
Held upside down, loose clothes fall the other way.
While any avatar sits, the part of her inside the window is never drawn over it.

**Hair:** every lock is a strand with weight (`src/hair.rs`): stiff at the scalp, limp at the tip. It swings
and trails when she moves, slides over her shoulders and back, and lies on what she's lying on. A swing dies away after one
move instead of bouncing on. Works with the hair spring bones of any VRM. (Hair that stands on end has bones
named `Spike`: it goes with the head.) A heavy braid bends right from the nape: `deskMateRoot` on its
group of spring bones says how firmly it's held there. It lies on the hair it
hangs from, which is given as that group's colliders.

**Hat:** one with bones of its own sits loose on the head (`src/hat.rs`): it hops a little and leans when she moves, its brim flaps and its
tip sways, and the brim folds up out of the way of her hands and of whatever she's lying on. Petted, she's petted on the
hat. She isn't counted any taller for it, and leaves out the stretch that would put an arm through it. For avatars with a
bone named `Hat` on the head, with `HatBrim_0`, `HatBrim_1`.. round it and `HatTip_1`, `HatTip_2`.. up it.

**Chest:** Medea's moves with her (Sora's is steel): a bounce when they walk or hop, soon at rest, and never far
however she's thrown about (`BOUNCE` in `src/rig.rs`). For avatars with bones that have `Bust` in their name.

**Ears:** now and then one of them flicks. They fold down flat while you pet her, and get a quick shake
afterwards (`src/ears.rs`; for avatars with bones named `EarL_1`, `EarL_2`, `EarR_1`, `EarR_2`).

**Sword and shield:** Joeph carries his on his back and takes them in his hands for moves of his own
(`src/knight.rs`): a salute, on guard, sword practice, standing watch, a challenge, a kneeling vow, scraping
the ground like a boar, a chest pound and roar, checking the blade, and standing at ease. His arms keep clear of
his armour whatever he does (`Body::clear` in `src/anatomy.rs`), and he leaves out what armour doesn't allow,
such as crossing his legs. For avatars with bones named `Sword` and `Shield`.

**Tail:** Sora's has weight and a mind of its own (`src/tail.rs`). It rests on one side of her or the
other, sways slowly from side to side, and when she's sitting or lying down also pats the ground with its
tip. It trails when she walks, and wags when she's petted or pleased. For avatars with a chain of bones named
`Tail_1`, `Tail_2`.. on the hips.

**Where she looks:** whenever your cursor is moving she watches it, however far away it is. When it
stops, she keeps watching it if it's within 2 m of her head, in her own scale (she's 1.8 m tall
including her ears, so 2 m is a little more than her height: roughly 350 px at the default size); otherwise she looks away again after a moment.

**Lost your cursor?** Shake the mouse (as you would to make Plasma enlarge it) and she points
straight at it, standing or sitting, for as long as you keep shaking.

**Walking.** Her feet are planted: each one lands heel first, stays exactly where it landed while she
travels over it, rolls onto the ball and pushes off. The legs are worked out from that, so they never
slide. Timing, stride, knee bend, hip and shoulder rotation follow recorded gait of young women
(Winiarski et al. 2019). Setting off, slowing down, gathering her feet, turning on the spot and
speeding up into a run are steps too, and a foot goes round the one she's standing on.

**Moves a body can make.** Every pose and every blend between poses goes through a final step that
keeps each joint within human range (knees and elbows only bend like hinges; hips, shoulders,
wrists, ankles, spine and neck stay in their normal ranges). Contact points such as hands on her
knees, her elbow on the edge and a hand holding her other arm are placed using limb thickness
measured from the model's mesh. Arms and legs move along natural arcs between poses: she crosses
and uncrosses her legs one at a time, and her hands lift off her knees before travelling.

Every action blends in from, and back out to, her live pose, so her head and body never snap.

## Multiple monitors

She gets an overlay on every monitor.

- **Side by side:** the monitors share one floor, and she walks across from one to the other. A small
  height difference between them (for example, a taskbar on only one monitor) is a step she walks up or
  down.
- **Stacked above and below:** each monitor is its own floor with a ceiling, so she never falls or gets
  thrown from one into the other. Drag her across and let go to move her.
- A monitor edge with nothing beside it is a wall.

Floors come from KDE's usable area for each screen, so she stands on top of each panel.

## Checking the animations

`cargo test --release` plays every animation and transition: each standing and sitting idle on
both sides with the cursor in different places, being petted, pointing and waving, picked up by
each part, thrown, climbing, hiding and coming back, plus several minutes of free behaviour,
repeated with five random seeds (about two hours of animation). Every frame is checked for joints
outside human range and for body parts passing through each other (the body is modelled as
capsules sized from the mesh). Walking and running are also checked at 30, 60 and 144 frames a second for
feet that slide, shoes in the floor and legs that move faster than a person's, and the petting glove for
jumps, gaps and hair poking through it. Tests that use the model look for it at `/home/claude/work/Medea.vrm`
unless `MEDEA_TEST_MODEL` points elsewhere; without it they're skipped.

## Options

```
deskmate [OPTIONS] [MODEL.vrm]
  --height PX     on-screen height in pixels (default 320)
  --fps N         frames per second, for this run (default: the FPS target last chosen, or 60)
  --opacity F     0.2 – 1.0
  --start X       where she drops in, 0 – 1 across the first monitor
  --toggle        hide the running copy, or bring her back
  --quit          stop the running copy
  --preview MODEL.vrm OUT.png   render a sheet of all her poses (no desktop needed)
```

Any VRM 0.x model works (VRoid Studio exports included), not just Medea.

## How it works

- **Overlay:** a full-screen, transparent surface on the Wayland *overlay* layer (wlr-layer-shell). Its input
  region is updated every frame to cover only her silhouette, so it never blocks clicks elsewhere.
- **Windows and taskbar:** Wayland apps can't see other windows, so the app loads a small KWin script
  through D-Bus. The script sends window positions, stacking order, every screen's geometry and usable area
  (everything above its panel) and the cursor position back to the app whenever they change. Edges covered by other windows
  are skipped. The script is unloaded when she quits.
- **Rendering:** the graphics card moves the model's points (blend shapes for blinking and expressions included), and it's drawn
  with wgpu using MToon-style toon shading and outlines, 4× anti-aliased, only in the area around her.
- **Animation:** all poses are procedural (no animation files): idle variants, walk and run (`src/gait.rs`), sit, fall, land, pat,
  and one hanging pose per grabbed body part. Hair and loose clothes have solvers of their own; other VRM spring bones work as usual.

## Troubleshooting

Run from a terminal with debug output:

```
MEDEA_DEBUG=1 deskmate
```

- **"kwin: loading the KWin script … failed"**: window tracking is off and she stays on the taskbar. Check
  that `qdbus org.kde.KWin /Scripting` works in a terminal.
- **Black box instead of transparency**: your driver didn't offer premultiplied alpha. Try
  `WGPU_BACKEND=gl deskmate`.
- **"another copy … seems to be running"**: run `deskmate --quit` first.
- **She's too big or small**: use `--height`.

## Known limitations

- She is always drawn on top; a window in front of her doesn't hide her.
- With fractional scaling (125%, 150%) she renders at the next whole scale, so she may look slightly soft.
- Built and tested in a Wayland compositor (Sway), with one monitor and with two monitors side by side
  and stacked, driven by a virtual mouse; the KWin script was tested against a
  mock of KWin's scripting API. If anything misbehaves on your Plasma setup, the debug output above shows
  what she sees.

## Gaming Mode (SteamOS)

Opened from the Steam library in Gaming Mode she walks about on top of whatever game is running; opened again, she goes.
`bash install.sh --steam` adds her to the library. Press and hold both sticks for a second and the controller is hers: a
card shows the buttons, and the game doesn't get what you press until you go back with B (or after 45 seconds). Otherwise
she never takes a click or a button from the game. She's drawn at 30 frames a second there, and her size is kept as a part
of the screen, separately from the desktop's.

How: Gaming Mode's compositor, gamescope, shows wlr-layer-shell overlays over the game, so it's the same overlay as on the
desktop (`src/gaming.rs`, `src/sprite.rs`). systemd runs her, apart from Steam, or Steam would take her for the running game.
The controller is read from `/dev/input` and kept from the game (EVIOCGRAB) only while it's hers. Older versions of gamescope
show one overlay at a time, so there she's hidden while Steam's performance overlay is on.

## Updates

Shortly after she starts, and every six hours, she looks on the
[download page](https://github.com/mat92910/deskmate/releases) whether there's a newer version. If there is, she says so once,
and **Update now** is at the top of the tray icon's menu. One click fetches it, installs it and starts her again as the new
version; `deskmate --update` does the same. Nothing is sent but the request for the list. Not in Gaming Mode, and only for the
installed copy.

How (`src/update.rs`): `update.json` on that page lists the program and the avatars with the SHA-256 of each file. Only what isn't here yet
is fetched, and a file that isn't exactly what the list says is thrown away. An avatar you've changed or thrown out yourself
stays that way. On Linux the new version's own `install.sh --update` puts it in place; on Windows the files change places, and change
back if anything goes wrong.

To bring out a new version: raise `version` in `Cargo.toml`, run `bash share/make.sh`, then
`python3 share/publish.py "What's new"`, and commit `share/avatars.json`.

## Sending it to other people

`bash share/make.sh` makes two packages in the folder `To send to friends`: one for SteamOS (3.8 or later, desktop
mode and Gaming Mode), CachyOS and other Linux with KDE Plasma on Wayland, and one for Windows 10 and 11. Neither needs anything
installed first; each has a `READ ME FIRST.txt`. The Linux one is built inside an older Debian (Docker), so that it also
runs on systems older than this one. The copies of the avatars in them say that whoever they're given to may use them.

On Windows (`src/win_desktop.rs`, `src/win_link.rs`, `src/win_tray.rs`) she has a small see-through window of her own
that goes where she goes; everything else is the same code. Her settings are in `%APPDATA%\deskmate`.

## Files

- `src/model.rs`: VRM loader (meshes, skins, blend shapes, MToon materials, spring bones)
- `src/rig.rs`: skeleton, spring-bone physics, skinning on the CPU where that's needed (petting, clicks, tests)
- `src/hair.rs`, `src/cloth.rs`, `src/ears.rs`: hair, loose clothes, ears
- `src/tail.rs`, `src/moves.rs`: the tail; bowing, yawning, dozing off and the like
- `src/contact.rs`: cloth that can't go through other cloth
- `src/anim.rs`: procedural poses and placement
- `src/gait.rs`: walking, running, stopping and turning on planted feet
- `src/pethand.rs`, `assets/glove.bin`: the petting glove
- `src/brain.rs`: behaviour: surfaces, walking, sitting, falling, grabbing, throwing
- `src/render.rs`: wgpu toon renderer
- `src/desktop.rs`: Wayland overlay, input region, mouse
- `src/gaming.rs`, `src/sprite.rs`, `assets/pad-*.png`: Gaming Mode: starting, the controller, the pictures shown there
  (made by `share/pad-pictures.py`)
- `src/kwin.rs`: KWin script and D-Bus bridge
- `src/update.rs`: looking for, fetching and installing newer versions; `share/publish.py` brings one out
- `src/preview.rs`: offscreen pose sheet, and films of the real behaviour (`FILM=walk deskmate --preview MODEL.vrm DIR`)
- `examples/vpointer.rs`: test helper (virtual mouse for wlroots compositors)
