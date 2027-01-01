#![allow(dead_code)]
//! Behaviour: where she is, what she's doing, and how she reacts to the desktop and the mouse.
//! Coordinates are metres in one global space covering every monitor: x to the right, y up.

use crate::moves::{self, Move, SitMove, KNIGHTS, MOVES, SITS};
use crate::anim::{self, Metrics, Part, Pose};
use glam::{Quat, Vec2, Vec3};
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceId {
    /// top of the taskbar / bottom of monitor N
    Floor(usize),
    Window(String),
}

#[derive(Clone, Debug)]
pub struct Surface {
    pub id: SurfaceId,
    pub y: f32,
    pub x0: f32,
    pub x1: f32,
    /// left edge of the whole window (to follow it when it moves)
    pub win_x: f32,
}

/// One monitor, in world metres.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
}

impl Region {
    fn contains(&self, p: Vec2) -> bool {
        p.x >= self.x0 && p.x <= self.x1 && p.y >= self.y0 - 0.02 && p.y <= self.y1 + 0.02
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    None,
    Stretch,
    Triceps,
    CrossBody,
    Wave,
    Point,
    LookAround,
    Move(Move),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SitAct {
    Rest,
    Swing,
    Cross,
    LieSide,
    LieBelly,
    Point,
    Doze,
    Move(SitMove),
}

#[derive(Clone, Debug)]
enum State {
    Idle { t: f32, dur: f32, action: Action, action_t: f32, action_dur: f32, side: f32 },
    Walk { target: f32, off_edge: bool },
    /// Sitting lasts until she's picked up; `act` cycles through the sitting idles.
    Sit { act: SitAct, at: f32, dur: f32, side: f32 },
    /// `sit`: land sitting (she was sitting when her surface went away)
    Fall { vel: Vec2, t: f32, tilt0: Quat, ceil: f32, sit: bool },
    /// running off the side of the desktop (hiding); `exit` is the x past which she's gone
    Run { dir: f32, t: f32, exit: f32 },
    /// off screen, not drawn
    Hidden,
    /// coming in from the side of the desktop: leaning in for a look, then walking on. `dir` is the
    /// side (-1 left, 1 right) and `wall` the x of that edge
    Enter { t: f32, dir: f32, wall: f32 },
    /// hanging by her hands from an edge and climbing up to sit on it. `behind`: she came up from
    /// below the bottom of the desktop, so she's behind the taskbar (drawn only above the edge).
    /// `front`: climbing up the front of a window with her back to you, turning round once she's up
    Climb { t: f32, surf: SurfaceId, off: f32, h0: f32, tilt0: Quat, behind: bool, front: bool },
    /// hanging upside down from the top of a monitor, head peeking in
    Peek { t: f32, x: f32, top: f32 },
    Land { t: f32 },
    Grabbed { part: Part, t: f32, swing: f32, swing_v: f32, side: f32, start: Quat, limp: anim::Limp },
    Pet { t: f32 },
}

pub enum Placement {
    Standing { pos: Vec3, yaw: f32, tilt: Quat, body: Quat },
    Hanging { part: Part, cursor: Vec3, swing: f32, flip: f32, side: f32, start: Quat },
}

pub struct Brain {
    state: State,
    pub pos: Vec2,
    surface: Option<SurfaceId>,
    surface_offset: f32,
    yaw: f32,
    /// how fast she's turning (degrees a second), while she's on her feet
    yaw_v: f32,
    /// her feet, while she's walking or still settling them
    gait: Option<crate::gait::Gait>,
    /// how fast she's walking (m/s, + to the right), and for how long she has been
    walk_v: f32,
    walk_t: f32,
    /// which way she was facing as she walked, until she turns away from it
    walk_yaw: Option<f32>,
    /// where her weight is (-1 right leg .. 1 left leg) and how fast it's moving; where to next, and when
    stance: (f32, f32),
    stance_to: f32,
    stance_t: f32,
    /// her arms hang free (1) or hold each other (0)
    room: (f32, f32),
    /// her head and shoulders turning ahead of the rest of her (degrees, and how fast)
    lead: (f32, f32),
    /// how far in from the side of the desktop she walks when she comes back
    enter_stop: f32,
    look: (f32, f32),
    look_v: (f32, f32),
    pub cursor: Option<Vec2>,
    cursor_hist: VecDeque<(f64, Vec2)>,
    cursor_v: Vec2,
    clock: f64,
    blink_t: f32,
    next_blink: f32,
    last_wave: f64,
    from: Option<(Pose, f32)>,
    last_pose: Pose,
    last_orient: Quat,
    pub teleported: bool,
    pub regions: Vec<Region>,
    release_y: Option<f32>,
    release_tilt: Quat,
    /// landed before she was upright again: how far over she still is (and how high off), and how fast
    /// that's coming right
    over: Option<(Vec3, Vec3, Vec3)>,
    epoch: std::time::Instant,
    last_sample: f64,
    fade_len: f32,
    fade_stage: anim::Stage,
    /// asked to hide: she keeps heading for the side until she's off screen
    leaving: bool,
    /// where she last ran off: (side, x of the edge, height)
    last_exit: Option<(f32, f32, f32)>,
    /// while she enters from the top, only draw her on this monitor (x, y inside it)
    pub enter_clip: Option<Vec2>,
    /// while she climbs up from behind the taskbar, only draw her above this height
    /// (edge y, plane z): don't draw what's below the edge and behind the plane. While she climbs
    /// from behind the taskbar nothing below it is drawn (plane at +inf); once she sits on it, only
    /// what's behind its front face stays hidden.
    pub clip_below: Option<crate::render::Clip>,
    /// the floor she climbed onto from behind, and its edge height
    clip_hold: Option<(SurfaceId, f32)>,
    /// while she gets her legs over an edge: how high her clothes have been drawn up towards it
    seat_rise: Option<f32>,
    pub stats: BrainStats,
    /// how often a window climb goes up the front (back to the screen) rather than from behind
    pub front_climb_chance: f32,
    /// recent cursor positions (brain time) for spotting a mouse shake
    shake_hist: VecDeque<(f64, Vec2)>,
    last_shake: f64,
    /// when the cursor last moved (brain time)
    last_cursor_move: f64,
    /// looking at the cursor right now
    watching: bool,
    /// being petted: (time, how long it lasts)
    pet: Option<(f32, f32)>,
}

/// Things worth counting for the usage stats.
#[derive(Clone, Copy, Default, Debug)]
pub struct BrainStats {
    pub picked_up: u32,
    pub walked: f32,
    pub sat_down: u32,
}

/// how far she turns to walk along: nearly side on, with a little of her still turned to you
const WALK_YAW: f32 = 82.0;
/// how long she keeps looking at a far-away cursor after it stops moving (seconds)
const WATCH_AFTER_MOVE: f64 = 1.2;
/// A cursor that isn't moving is watched only this close to her head (metres).
const WATCH_NEAR: f32 = 2.0;
/// ...and to run
const RUN_YAW: f32 = 86.0;
/// when she lets go and drops in after peeking
const PEEK_JUMP: f32 = 3.1;
// climbing up an edge: catch it, hang, pull up, get the legs over
const CLIMB_CATCH: f32 = 0.45;
const CLIMB_PULL: f32 = 1.3;
const CLIMB_MANTLE: f32 = 2.2;
const CLIMB_END: f32 = 2.9;
/// turning round on top after climbing up the front
const CLIMB_TURN: f32 = 1.0;
/// flipping upright onto the edge after being dropped upside down
const CLIMB_FLIP: f32 = 0.7;
/// hips above the edge when she's up, kneeling on her heels
const CLIMB_KNEEL_H: f32 = 0.27;
/// the taskbar's front face (world z); she sits just behind it
pub const TASKBAR_FRONT_Z: f32 = 0.08;

fn ry_deg(d: f32) -> Quat {
    Quat::from_rotation_y(d.to_radians())
}

fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
const GRAVITY: f32 = 9.0;
/// Held, she swings freely this far out (rad).
const SWING_FREE: f32 = 1.0;
const FADE: f32 = 0.28;
/// biggest height difference she'll step up or down while walking (e.g. between two taskbars)
const STEP: f32 = 0.35;
const FLIP_TIME: f32 = 0.38;
const TUMBLE_TIME: f32 = 0.5;

fn rnd(a: f32, b: f32) -> f32 {
    a + (b - a) * fastrand::f32()
}

fn idle_state(a: f32, b: f32) -> State {
    State::Idle { t: 0.0, dur: rnd(a, b), action: Action::None, action_t: 0.0, action_dur: 0.0, side: 1.0 }
}

/// Test aid: MEDEA_QUICK=1 makes idle and sitting phases short so a short run shows them all.
fn quick() -> f32 {
    static Q: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *Q.get_or_init(|| if std::env::var_os("MEDEA_QUICK").is_some() { 0.25 } else { 1.0 })
}

fn sit_state() -> State {
    State::Sit { act: SitAct::Rest, at: 0.0, dur: rnd(5.0, 9.0), side: 1.0 }
}

fn lying(a: SitAct) -> bool {
    matches!(a, SitAct::LieSide | SitAct::LieBelly)
}

impl Brain {
    pub fn new(regions: Vec<Region>, spawn: Vec2) -> Self {
        let mut b = Brain {
            state: State::Fall { vel: Vec2::ZERO, t: 0.0, tilt0: Quat::IDENTITY, ceil: f32::MAX, sit: false },
            pos: spawn,
            surface: None,
            surface_offset: 0.0,
            yaw: 0.0,
            yaw_v: 0.0,
            gait: None,
            walk_v: 0.0,
            walk_t: 0.0,
            walk_yaw: None,
            stance: (0.0, 0.0),
            stance_to: 0.0,
            stance_t: 4.0,
            room: (1.0, 0.0),
            lead: (0.0, 0.0),
            enter_stop: 0.0,
            look: (0.0, 0.0),
            look_v: (0.0, 0.0),
            cursor: None,
            cursor_hist: VecDeque::new(),
            cursor_v: Vec2::ZERO,
            clock: 0.0,
            blink_t: -1.0,
            next_blink: 2.0,
            last_wave: -100.0,
            from: None,
            last_pose: Pose::identity(),
            last_orient: Quat::IDENTITY,
            teleported: true,
            regions,
            release_y: None,
            release_tilt: Quat::IDENTITY,
            over: None,
            epoch: std::time::Instant::now(),
            last_sample: 0.0,
            fade_len: FADE,
            fade_stage: anim::Stage::Together,
            leaving: false,
            last_exit: None,
            enter_clip: None,
            clip_below: None,
            clip_hold: None,
            seat_rise: None,
            stats: BrainStats::default(),
            // test aid: MEDEA_CLIMB_FRONT=1 always climbs up the front, =0 always from behind
            front_climb_chance: std::env::var("MEDEA_CLIMB_FRONT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.5),
            shake_hist: VecDeque::new(),
            last_shake: -10.0,
            last_cursor_move: -100.0,
            watching: false,
            pet: None,
        };
        let ceil = b.ceiling_at(spawn);
        b.state = State::Fall { vel: Vec2::ZERO, t: 0.0, tilt0: Quat::IDENTITY, ceil, sit: false };
        b
    }

    fn set_state(&mut self, s: State) {
        self.set_state_fade(s, FADE);
    }

    fn set_state_fade(&mut self, s: State, fade: f32) {
        let was_sitting = matches!(self.state, State::Sit { .. });
        let sitting = matches!(s, State::Sit { .. });
        if sitting && !matches!(self.state, State::Sit { .. }) {
            self.stats.sat_down += 1;
        }
        // getting up: hands come off her knees before her legs move; sitting down: legs settle
        // before her hands come to rest
        self.fade_stage = match (was_sitting, sitting) {
            // picked up while sitting: her legs drop and come apart as she's lifted
            (true, false) if matches!(s, State::Grabbed { .. }) && matches!(self.state, State::Sit { act: SitAct::Cross | SitAct::Move(SitMove::LegOver), .. }) => anim::Stage::LegsFirst,
            (true, false) => anim::Stage::ArmsFirst,
            (false, true) => anim::Stage::LegsFirst,
            _ => anim::Stage::Together,
        };
        let fade = if self.fade_stage == anim::Stage::Together { fade } else { fade.max(0.5) };
        self.from = Some((self.last_pose.clone(), 0.0));
        self.fade_len = fade;
        self.state = s;
    }

    /// The screen-to-world scale changed by `r` (new metres per old metre), because she was made
    /// bigger or smaller: rescale everything kept in world metres so she stays where she is on
    /// screen. Her own body is unchanged; the desktop around her is what shrinks or grows.
    pub fn rescale(&mut self, r: f32) {
        self.pos *= r;
        self.surface_offset *= r;
        self.cursor = self.cursor.map(|c| c * r);
        for (_, p) in self.cursor_hist.iter_mut().chain(self.shake_hist.iter_mut()) {
            *p *= r;
        }
        self.release_y = self.release_y.map(|y| y * r);
        self.enter_clip = self.enter_clip.map(|c| c * r);
        self.clip_below = None;
        self.gait = None;
        match &mut self.state {
            State::Walk { target, .. } => *target *= r,
            State::Run { exit, .. } => *exit *= r,
            State::Fall { ceil, .. } => {
                if *ceil < f32::MAX {
                    *ceil *= r
                }
            }
            State::Peek { x, top, .. } => {
                *x *= r;
                *top *= r;
            }
            State::Climb { off, .. } => *off *= r,
            State::Enter { wall, .. } => *wall *= r,
            _ => {}
        }
        self.last_exit = self.last_exit.map(|(d, w, y)| (d, w * r, y * r));
        // hair and coat shouldn't fling about because her world position jumped
        self.teleported = true;
    }

    /// Where her feet are (metres).
    pub fn position(&self) -> Vec2 {
        self.pos
    }
    /// What she's doing, for debugging.
    pub fn doing(&self) -> String {
        let s = format!("{:?}", self.state);
        s.split([' ', '{']).next().unwrap_or("").to_string() + if s.contains("LieSide") { " LieSide" } else if s.contains("LieBelly") { " LieBelly" } else if s.contains("Cross") { " Cross" } else { "" }
    }

    pub fn is_hidden(&self) -> bool {
        matches!(self.state, State::Hidden)
    }

    /// Hidden, or on her way out.
    pub fn is_away(&self) -> bool {
        self.leaving || self.is_hidden()
    }

    /// Run off the nearest side of the desktop and hide.
    pub fn hide(&mut self, surfaces: &[Surface]) {
        if self.is_away() {
            return;
        }
        self.leaving = true;
        if let State::Sit { act: SitAct::Move(v), at, dur, .. } = &mut self.state {
            if v.legs_up() {
                // out of it the way she went in, then up
                *dur = dur.min(*at + at.min(v.ease()));
                return;
            }
        }
        if let State::Sit { act: SitAct::Cross, side, .. } = self.state {
            // put her legs down first, hands riding on her knees; she gets up once that's done
            self.set_state_fade(State::Sit { act: SitAct::Rest, at: 0.0, dur: 30.0, side }, 1.0);
            return;
        }
        match self.state {
            State::Idle { .. } | State::Walk { .. } | State::Sit { .. } | State::Land { .. } | State::Pet { .. } => {
                // getting up from sitting takes a moment, from lying down a bit longer
                let fade = match self.state {
                    State::Sit { act, .. } if lying(act) => 1.2,
                    State::Sit { .. } => 0.7,
                    _ => FADE,
                };
                let r = self.run_state(surfaces);
                self.set_state_fade(r, fade);
            }
            // only just coming in: back out the same way
            State::Enter { dir, wall, .. } => self.set_state(State::Run { dir, t: 0.0, exit: wall + dir * 1.0 }),
            // falling or held: she heads off once she's back on her feet
            _ => {}
        }
    }

    /// Come in from the side she last ran off: she leans in for a look round, ducks back, then walks
    /// on. (If that side of the desktop isn't there any more, she drops in from the top instead.)
    pub fn enter_from_side(&mut self, surfaces: &[Surface]) {
        if !self.is_hidden() {
            return;
        }
        let found = self.last_exit.and_then(|(dir, wall, y)| {
            // what she'll walk in on: the level she left by if it's still there, else the floor
            let x = wall - dir * 0.3;
            let near = |s: &&Surface| x >= s.x0 && x <= s.x1;
            let s = surfaces.iter().filter(near).find(|s| (s.y - y).abs() < STEP).or_else(|| surfaces.iter().filter(near).find(|s| matches!(s.id, SurfaceId::Floor(_))))?;
            // (the run-off only measures the edge to within a few centimetres)
            let r = self.region_index(Vec2::new(wall - dir * 0.15, s.y + 0.3)).map(|i| self.regions[i])?;
            let wall = if dir < 0.0 { r.x0 } else { r.x1 };
            let edge = |d: f32| self.open_at(Vec2::new(wall + d * dir, s.y + 0.3));
            (edge(-0.15) && !edge(0.15)).then(|| (dir, wall, s.clone()))
        });
        let Some((dir, wall, s)) = found else { return self.show() };
        self.leaving = false;
        self.teleported = true;
        self.from = None;
        self.yaw = 0.0;
        self.pos = Vec2::new(wall + dir * 1.0, s.y);
        self.surface = Some(s.id.clone());
        self.surface_offset = self.pos.x - s.win_x;
        self.state = State::Enter { t: 0.0, dir, wall };
    }

    /// Come back: peek in upside down from the top of the monitor under the cursor, then drop in.
    pub fn show(&mut self) {
        if !self.is_away() {
            return;
        }
        self.leaving = false;
        if matches!(self.state, State::Run { .. }) {
            self.set_state(idle_state(2.0, 5.0));
            return;
        }
        if !self.is_hidden() {
            return;
        }
        let c = self.cursor.unwrap_or_else(|| {
            let r = self.regions.first().copied().unwrap_or(Region { x0: 0.0, x1: 4.0, y0: 0.0, y1: 3.0 });
            Vec2::new((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
        });
        let r = self.region_index(c).map(|i| self.regions[i]).or_else(|| self.regions.first().copied());
        let Some(r) = r else { return };
        let x = c.x.clamp(r.x0 + 0.35, r.x1 - 0.35);
        self.enter_clip = Some(Vec2::new(x, r.y1 - 0.05));
        self.surface = None;
        self.teleported = true;
        self.from = None;
        self.yaw = 0.0;
        self.state = State::Peek { t: 0.0, x, top: r.y1 };
    }

    /// Point at the cursor (it's being shaken to find it). Keeps pointing while the shaking goes on.
    fn point_at_cursor(&mut self) {
        if self.cursor.is_none() || self.leaving {
            return;
        }
        match &mut self.state {
            State::Idle { action: Action::Point, action_t, action_dur, dur, t, .. } => {
                *action_dur = action_dur.max(*action_t + 1.6);
                *dur = dur.max(*t + *action_dur - *action_t + 0.5);
            }
            State::Sit { act: SitAct::Point, at, dur, .. } => {
                *dur = dur.max(*at + 1.6);
            }
            State::Idle { action, action_t, action_dur, dur, t, .. } if *action == Action::None => {
                *action = Action::Point;
                *action_t = 0.0;
                *action_dur = 2.4;
                *dur = dur.max(*t + 2.9);
            }
            State::Idle { .. } | State::Walk { .. } | State::Land { .. } | State::Pet { .. } => {
                self.set_state(State::Idle { t: 0.0, dur: 3.5, action: Action::Point, action_t: 0.0, action_dur: 2.4, side: 1.0 });
            }
            State::Sit { side, .. } => {
                let side = *side;
                self.set_state_fade(State::Sit { act: SitAct::Point, at: 0.0, dur: 2.4, side }, 0.5);
            }
            _ => {}
        }
    }

    /// Direction to point in her own (canonical) frame, from a screen-space offset.
    fn point_dir(&self, d: Vec2) -> Vec3 {
        let local = Quat::from_rotation_y(-self.yaw.to_radians()) * Vec3::new(d.x, d.y, 0.0);
        Vec3::new(local.x, local.y, local.z + 0.35 * d.length().min(1.5))
    }

    /// Head for the nearest outer edge of the desktop at her height.
    fn run_state(&self, _surfaces: &[Surface]) -> State {
        let y = self.pos.y + 0.3;
        let edge = |dir: f32| {
            let mut x = self.pos.x;
            let mut n = 0;
            while self.open_at(Vec2::new(x + dir * 0.05, y)) && n < 4000 {
                x += dir * 0.05;
                n += 1;
            }
            x
        };
        let (l, r) = (edge(-1.0), edge(1.0));
        let dir = if self.pos.x - l <= r - self.pos.x { -1.0 } else { 1.0 };
        let wall = if dir < 0.0 { l } else { r };
        State::Run { dir, t: 0.0, exit: wall + dir * 1.0 }
    }

    /// The height of what she's standing, sitting or lying on; None while she's in the air or climbing.
    pub fn ground(&self) -> Option<f32> {
        if matches!(self.state, State::Climb { .. }) {
            return self.seat_rise;
        }
        matches!(self.state, State::Idle { .. } | State::Walk { .. } | State::Sit { .. } | State::Land { .. } | State::Pet { .. }).then_some(self.pos.y)
    }

    pub fn is_grabbed(&self) -> bool {
        matches!(self.state, State::Grabbed { .. })
    }

    // ---------- monitors ----------
    fn region_index(&self, p: Vec2) -> Option<usize> {
        self.regions.iter().position(|r| r.contains(p))
    }

    /// Is there a monitor at this spot (so she can stand/move there)?
    fn open_at(&self, p: Vec2) -> bool {
        self.regions.iter().any(|r| r.contains(p))
    }

    /// Top edge of the monitor she is on; she can't be thrown past it.
    fn ceiling_at(&self, p: Vec2) -> f32 {
        self.region_index(p).map(|i| self.regions[i].y1).unwrap_or(f32::MAX)
    }

    // ---------- mouse ----------
    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    /// Cursor position from the mouse. `event_time` is the input event's own timestamp (seconds),
    /// used for drag/throw speed; positions reported without one (from KWin) only steer her gaze.
    pub fn cursor_moved(&mut self, p: Vec2, event_time: Option<f64>) {
        // a real move, not the same position reported again
        if self.cursor.map(|c| (c - p).length() > 0.004).unwrap_or(true) {
            self.last_cursor_move = self.clock;
        }
        self.cursor = Some(p);
        self.shake_hist.push_back((self.clock, p));
        while self.shake_hist.len() > 64 {
            self.shake_hist.pop_front();
        }
        if let Some(t) = event_time {
            if self.cursor_hist.back().map(|b| t < b.0).unwrap_or(false) {
                self.cursor_hist.clear();
            }
            self.cursor_hist.push_back((t, p));
            self.last_sample = self.clock;
            while self.cursor_hist.len() > 16 {
                self.cursor_hist.pop_front();
            }
        }
    }

    pub fn grab(&mut self, part: Part, p: Vec2, hips_x: f32, event_time: f64) {
        self.stats.picked_up += 1;
        self.cursor_hist.clear();
        self.cursor_moved(p, Some(event_time));
        self.surface = None;
        // held by a leg she flips over towards the side her body is on
        let side = if hips_x >= p.x { -1.0 } else { 1.0 };
        let start = self.last_orient;
        self.set_state(State::Grabbed { part, t: 0.0, swing: 0.0, swing_v: 0.0, side, start, limp: Default::default() });
    }

    /// Let go. `feet`/`hips_y` describe where her body is now, `tilt` its current rotation,
    /// so the fall starts exactly where she was hanging.
    pub fn release(&mut self, feet: Vec2, hips_y: f32, tilt: Quat, feet_y: f32, surfaces: &[Surface]) {
        if let State::Grabbed { .. } = self.state {
            // upside down with an edge between her hips (below) and her feet (above): she grabs the
            // edge and climbs up to sit on it
            if feet_y > hips_y + 0.25 {
                let edge = surfaces
                    .iter()
                    .filter(|s| feet.x >= s.x0 && feet.x <= s.x1 && s.y > hips_y && s.y < feet_y)
                    // over the bottom of the desktop she drops off it and climbs back up from behind
                    .filter(|_| self.open_at(Vec2::new(feet.x, hips_y)))
                    .min_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
                    .cloned();
                if let Some(s) = edge {
                    if std::env::var_os("MEDEA_DEBUG").is_some() {
                        eprintln!("debug: upside-down drop over {:?}: climbing up", s.id);
                    }
                    self.release_y = None;
                    let off = feet.x.clamp(s.x0 + 0.2, s.x1 - 0.2) - s.win_x;
                    // sometimes from behind the window, sometimes up its front with her back to you
                    let front = fastrand::f32() < self.front_climb_chance;
                    // facing the window means turned round: start from exactly how she was held
                    let tilt0 = if front { tilt * Quat::from_rotation_y(-std::f32::consts::PI) } else { tilt };
                    self.set_state_fade(State::Climb { t: 0.0, surf: s.id.clone(), off, h0: hips_y - s.y, tilt0, behind: !front, front }, 0.4);
                    return;
                }
            }
            self.pos = feet;
            self.release_y = Some(hips_y);
            self.release_tilt = tilt;
            let last_t = self.cursor_hist.back().map(|b| b.0).unwrap_or(0.0);
            let recent: Vec<&(f64, Vec2)> = self.cursor_hist.iter().filter(|(t, _)| last_t - t < 0.1).collect();
            let vel = if recent.len() >= 2 {
                let (t0, p0) = recent[0];
                let (t1, p1) = recent[recent.len() - 1];
                if t1 - t0 > 1e-3 { (*p1 - *p0) / (t1 - t0) as f32 } else { Vec2::ZERO }
            } else {
                Vec2::ZERO
            };
            let vel = vel.clamp_length_max(9.0);
            let ceil = self.ceiling_at(Vec2::new(feet.x, hips_y));
            if std::env::var_os("MEDEA_DEBUG").is_some() {
                eprintln!("debug: release feet {:?} hips_y {:.2} vel {:?} ceil {:.2} regions {:?}", feet, hips_y, vel, ceil, self.regions);
            }
            // the tilt is applied as a placement, so don't cross-fade the pose from the hang
            self.state = State::Fall { vel, t: 0.0, tilt0: tilt, ceil, sit: false };
            self.from = Some((self.last_pose.clone(), 0.0));
        }
    }

    /// Petted on the head. Standing, she stops what she's doing; sitting or lying, she stays as
    /// she is and reacts in her own way for that pose. Petting again keeps it going.
    pub fn pet(&mut self) {
        let ok = match self.state {
            State::Idle { .. } | State::Walk { .. } | State::Land { .. } => {
                self.set_state(State::Pet { t: 0.0 });
                true
            }
            State::Pet { .. } => true,
            State::Sit { act: SitAct::Point, side, .. } => {
                // put the pointing hand back on her knee first
                self.set_state_fade(State::Sit { act: SitAct::Rest, at: 0.0, dur: rnd(4.0, 8.0), side }, 0.5);
                true
            }
            State::Sit { .. } => !self.leaving,
            _ => false,
        };
        if !ok {
            return;
        }
        self.pet = Some(match self.pet {
            // still stroking: keep going
            Some((t, len)) if t < len - anim::PET_OUT => (t, len.max(t + anim::PET_DUR - anim::PET_IN)),
            // lifting off: come straight back down from where the hand is
            Some((t, len)) => {
                let back = anim::PET_IN * ((len - t) / anim::PET_OUT).clamp(0.0, 1.0);
                (back, anim::PET_DUR)
            }
            None => (0.0, anim::PET_DUR),
        });
    }

    /// Put her straight into an animation, on her feet at `x` (for filming; see preview.rs).
    pub fn stage(&mut self, what: &str, x: f32, surfaces: &[Surface]) {
        if let Some(s) = self.surface_under(surfaces, x, f32::MAX, f32::MIN) {
            self.pos = Vec2::new(x, s.y);
            self.land_on(&s);
        }
        let act = |a: Action, d: f32| State::Idle { t: 0.0, dur: d + 60.0, action: a, action_t: 0.0, action_dur: d, side: 1.0 };
        let sit = |a: SitAct, side: f32| State::Sit { act: a, at: 0.0, dur: 60.0, side };
        self.state = match what {
            w if w.starts_with("walk:") => State::Walk { target: x + w[5..].parse::<f32>().unwrap_or(1.0), off_edge: false },
            "walk" => State::Walk { target: x + 2.6, off_edge: false },
            "walk-long" => State::Walk { target: x + 7.0, off_edge: false },
            "walk-back" => State::Walk { target: x - 2.6, off_edge: false },
            "walk-short" => State::Walk { target: x + 0.5, off_edge: false },
            "run" => State::Run { dir: 1.0, t: 0.0, exit: 1e6 },
            "stretch" => act(Action::Stretch, 3.4),
            "triceps" => act(Action::Triceps, 5.5),
            "crossbody" => act(Action::CrossBody, 5.5),
            "wave" => act(Action::Wave, 2.6),
            "look" => act(Action::LookAround, 4.0),
            w if MOVES.iter().chain(&KNIGHTS).any(|v| v.name() == w) => {
                let v = MOVES.into_iter().chain(KNIGHTS).find(|v| v.name() == w).unwrap();
                act(Action::Move(v), v.lasts())
            }
            w if SITS.iter().any(|v| v.name() == w) => {
                let v = SITS.into_iter().find(|v| v.name() == w).unwrap();
                State::Sit { act: SitAct::Move(v), at: 0.0, dur: v.lasts(), side: 1.0 }
            }
            "doze" => State::Sit { act: SitAct::Doze, at: 0.0, dur: 9.0, side: 1.0 },
            "land" => State::Land { t: 0.0 },
            "climb" | "climb-front" => State::Climb { t: 0.0, surf: self.surface.clone().unwrap(), off: x - surfaces[0].win_x, h0: -1.9, tilt0: Quat::IDENTITY, behind: what == "climb", front: what != "climb" },
            "fall" => {
                self.pos.y += 1.6;
                State::Fall { vel: Vec2::ZERO, t: 0.0, tilt0: Quat::IDENTITY, ceil: f32::MAX, sit: false }
            }
            "sit" => sit(SitAct::Rest, 1.0),
            "sit-swing" => sit(SitAct::Swing, 1.0),
            "sit-cross" => sit(SitAct::Cross, 1.0),
            "lie-side" => sit(SitAct::LieSide, 1.0),
            "lie-belly" => sit(SitAct::LieBelly, 1.0),
            _ => State::Idle { t: 0.0, dur: 60.0, action: Action::None, action_t: 0.0, action_dur: 0.0, side: 1.0 },
        };
    }

    /// The petting hand: (time, length) while it's out.
    pub fn pet_hand(&self) -> Option<(f32, f32)> {
        self.pet
    }

    // ---------- surfaces ----------
    fn surface_under(&self, surfaces: &[Surface], x: f32, y_from: f32, y_to: f32) -> Option<Surface> {
        surfaces
            .iter()
            .filter(|s| x >= s.x0 && x <= s.x1 && s.y <= y_from + 1e-3 && s.y >= y_to - 1e-3)
            .max_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
            .cloned()
    }

    fn current_surface<'a>(&self, surfaces: &'a [Surface]) -> Option<&'a Surface> {
        let id = self.surface.as_ref()?;
        surfaces.iter().filter(|s| &s.id == id).find(|s| {
            let x = s.win_x + self.surface_offset;
            x >= s.x0 - 0.02 && x <= s.x1 + 0.02
        })
    }

    /// A surface she can step onto from where she is (same height, or a small step up/down).
    fn step_surface(&self, surfaces: &[Surface], x: f32) -> Option<Surface> {
        surfaces
            .iter()
            .filter(|s| x >= s.x0 - 0.01 && x <= s.x1 + 0.01 && (s.y - self.pos.y).abs() <= STEP)
            .min_by(|a, b| (a.y - self.pos.y).abs().partial_cmp(&(b.y - self.pos.y).abs()).unwrap())
            .cloned()
    }

    /// Walkable span from the current surface, joining neighbours she can step to (across monitors).
    fn walk_span(&self, surfaces: &[Surface]) -> (f32, f32) {
        let Some(cur) = self.current_surface(surfaces) else { return (self.pos.x - 1.0, self.pos.x + 1.0) };
        let (mut x0, mut x1, mut y_l, mut y_r) = (cur.x0, cur.x1, cur.y, cur.y);
        // on a window she stays on that window; on the floor/taskbar she can cross between monitors
        let on_window = matches!(cur.id, SurfaceId::Window(_));
        let cur_id = cur.id.clone();
        for _ in 0..8 {
            let mut grew = false;
            for s in surfaces.iter().filter(|s| !on_window || s.id == cur_id) {
                if s.x1 > x1 && s.x0 <= x1 + 0.08 && (s.y - y_r).abs() <= STEP && self.open_at(Vec2::new(s.x0.max(x1) + 0.05, s.y + 0.3)) {
                    x1 = s.x1;
                    y_r = s.y;
                    grew = true;
                }
                if s.x0 < x0 && s.x1 >= x0 - 0.08 && (s.y - y_l).abs() <= STEP && self.open_at(Vec2::new(s.x1.min(x0) - 0.05, s.y + 0.3)) {
                    x0 = s.x0;
                    y_l = s.y;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        (x0, x1)
    }

    fn land_on(&mut self, s: &Surface) {
        self.surface = Some(s.id.clone());
        self.surface_offset = self.pos.x - s.win_x;
        self.pos.y = s.y;
    }

    /// A mouse shake: the cursor going quickly back and forth (what you do to find it).
    fn shaking(&mut self) -> bool {
        let now = self.clock;
        while self.shake_hist.front().map(|s| now - s.0 > 0.9).unwrap_or(false) {
            self.shake_hist.pop_front();
        }
        if self.shake_hist.len() < 6 {
            return false;
        }
        let pts: Vec<Vec2> = self.shake_hist.iter().map(|s| s.1).collect();
        let mut path = 0.0;
        let (mut lo, mut hi) = (pts[0], pts[0]);
        let mut rev = [0u32; 2];
        let mut dir = [0.0f32; 2];
        // direction changes per axis, ignoring jitter
        let mut anchor = pts[0];
        for w in pts.windows(2) {
            path += (w[1] - w[0]).length();
            lo = lo.min(w[1]);
            hi = hi.max(w[1]);
            let d = w[1] - anchor;
            for ax in 0..2 {
                let v = if ax == 0 { d.x } else { d.y };
                if v.abs() > 0.06 {
                    let s = v.signum();
                    if dir[ax] != 0.0 && s != dir[ax] {
                        rev[ax] += 1;
                    }
                    dir[ax] = s;
                }
            }
            if d.length() > 0.06 {
                anchor = w[1];
            }
        }
        let span = (hi - lo).max_element();
        rev[0].max(rev[1]) >= 3 && path > 2.2 && span < path * 0.45
    }

    /// Advance the simulation. Returns the pose to show and where to place her.
    pub fn update(&mut self, dt: f32, surfaces: &[Surface], met: &Metrics) -> (Pose, Placement) {
        self.clock += dt as f64;
        // the petting hand: lifts away if she's picked up or goes off
        if let Some((t, len)) = &mut self.pet {
            *t += dt;
            let still = matches!(self.state, State::Sit { .. } | State::Pet { .. }) && !self.leaving;
            if !still && *t < *len - anim::PET_OUT {
                *t = (*len - anim::PET_OUT).max(*t);
            }
            if *t >= *len {
                self.pet = None;
            }
        }
        // mouse shake: point at the cursor
        if self.clock - self.last_shake > 0.25 && self.shaking() {
            self.last_shake = self.clock;
            self.point_at_cursor();
        }

        // follow the surface she's on; step to a neighbour; fall if it's gone
        let on_ground = matches!(self.state, State::Idle { .. } | State::Walk { .. } | State::Sit { .. } | State::Land { .. } | State::Pet { .. } | State::Run { .. });
        // running out past the side of the desktop: keep going at the same height
        let off_desktop = matches!(self.state, State::Run { .. }) && !self.open_at(self.pos + Vec2::new(0.0, 0.3));
        if on_ground && !off_desktop {
            match self.current_surface(surfaces).cloned() {
                Some(s) => {
                    if let State::Walk { .. } | State::Run { .. } = self.state {
                        self.surface_offset = self.pos.x - s.win_x;
                    } else {
                        let x = s.win_x + self.surface_offset;
                        if let Some(g) = &mut self.gait {
                            g.carry(x - self.pos.x);
                        }
                        self.pos.x = x;
                    }
                    self.pos.y = s.y;
                }
                None => {
                    let walking_off = matches!(self.state, State::Walk { off_edge: true, .. });
                    let step = if walking_off { None } else { self.step_surface(surfaces, self.pos.x) };
                    if let Some(s) = step {
                        self.land_on(&s);
                    } else {
                        let v = if walking_off { Vec2::new(self.walk_v, 1.2) } else { Vec2::ZERO };
                        self.surface = None;
                        let ceil = self.ceiling_at(self.pos + Vec2::new(0.0, 0.3));
                        let sit = matches!(self.state, State::Sit { .. });
                        if sit {
                            // fall from where her body is, not from where her feet would be standing
                            self.pos.y += self.last_pose.offset.y;
                            self.last_pose.offset = Vec3::ZERO;
                            self.last_pose.body = Quat::IDENTITY;
                        }
                        self.set_state(State::Fall { vel: v, t: 0.0, tilt0: Quat::IDENTITY, ceil, sit });
                    }
                }
            }
        }

        // cursor velocity / acceleration
        let prev_v = self.cursor_v;
        if self.cursor_hist.len() >= 2 {
            let (t0, p0) = self.cursor_hist[self.cursor_hist.len() - 2];
            let (t1, p1) = *self.cursor_hist.back().unwrap();
            if t1 > t0 {
                self.cursor_v = self.cursor_v.lerp((p1 - p0) / (t1 - t0) as f32, 0.5);
            }
        }
        if self.clock - self.last_sample > 0.05 {
            self.cursor_v *= 0.8;
        }
        let cursor_a = ((self.cursor_v - prev_v) / dt.max(1e-3)).clamp_length_max(60.0);

        // look at the cursor when it's around
        let sitting = matches!(self.state, State::Sit { .. });
        let head = match self.state {
            State::Peek { x, top, .. } => Vec2::new(x, top - 0.35),
            State::Enter { t, dir, wall, .. } if t < anim::SIDE_PEEK_END => Vec2::new(wall - dir * 0.13, self.pos.y + met.height * 0.85),
            _ => self.pos + Vec2::new(0.0, met.height * 0.9 + if sitting { anim::sit_offset(met).y } else { 0.0 }),
        };
        // She watches the cursor whenever it's moving, however far away; when it stops she keeps
        // watching only if it's within 2 m of her head, and otherwise looks away again a moment
        // later. (A little give at the edge so her gaze doesn't flicker on and off there.)
        let near = WATCH_NEAR * if self.watching { 1.1 } else { 1.0 };
        let was_watching = self.watching;
        self.watching = match self.cursor {
            Some(c) => self.clock - self.last_cursor_move < WATCH_AFTER_MOVE || (c - head).length() < near,
            None => false,
        };
        if was_watching != self.watching && std::env::var_os("MEDEA_DEBUG").is_some() {
            let d = self.cursor.map(|c| (c - head).length()).unwrap_or(-1.0);
            eprintln!("debug: {} the cursor ({d:.1} m away, watching a still cursor within {near:.1} m)", if self.watching { "watching" } else { "stopped watching" });
        }
        let target_look = match self.cursor {
            Some(c) if self.watching => {
                let d = c - head;
                (d.x.atan2(1.4).to_degrees() - self.yaw * 0.8, -(d.y.atan2(1.4).to_degrees()))
            }
            _ => (0.0, 0.0),
        };
        // (her head sets off gently as well as arriving gently)
        (self.look.0, self.look_v.0) = anim::spring((self.look.0, self.look_v.0), target_look.0, 4.5, dt);
        (self.look.1, self.look_v.1) = anim::spring((self.look.1, self.look_v.1), target_look.1, 4.5, dt);
        let look = self.look;

        let mut target_yaw = 0.0;
        let mut state = self.state.clone();
        let mut next: Option<State> = None;
        let mut next_fade = FADE;
        // keep hiding what's behind the taskbar while she settles into sitting
        self.clip_below = None;
        // still sitting where she climbed up from behind the taskbar: keep hiding what's behind it
        if let Some((id, since)) = self.clip_hold.clone() {
            // the edge as it is now (a window may have moved)
            let here = surfaces.iter().find(|s| s.id == id && self.pos.x >= s.x0 - 0.05 && self.pos.x <= s.x1 + 0.05);
            if let (true, Some(s)) = (matches!(self.state, State::Sit { .. }) && self.surface.as_ref() == Some(&id), here) {
                // (what already hangs in front of the edge comes into sight bit by bit, not all in one frame)
                let z = TASKBAR_FRONT_Z + 0.44 * (1.0 - smooth01(since / 0.12));
                self.clip_below = Some(crate::render::Clip { y: s.y, z, x0: s.x0, x1: s.x1 });
                self.clip_hold = Some((id, since + dt));
            } else if !matches!(self.state, State::Climb { .. }) {
                self.clip_hold = None;
            }
        }
        // sitting anywhere: whatever of her is inside the window (below its top edge and behind its
        // front) is out of sight, never drawn over it
        if let (State::Sit { .. }, None, Some(id)) = (&self.state, self.clip_below, self.surface.clone()) {
            if let Some(s) = surfaces.iter().find(|s| s.id == id && self.pos.x >= s.x0 - 0.05 && self.pos.x <= s.x1 + 0.05) {
                self.clip_below = Some(crate::render::Clip { y: s.y, z: TASKBAR_FRONT_Z, x0: s.x0, x1: s.x1 });
            }
        }
        self.seat_rise = None;
        let mut pose: Pose;
        let placement: Placement;
        let up = Quat::IDENTITY;
        match &mut state {
            State::Idle { t, dur, action, action_t, action_dur, side } => {
                *t += dt;
                if *action == Action::None && *t > 1.0 && self.gait.is_none() && fastrand::f32() < dt * 0.14 {
                    let near = self.cursor.map(|c| (c - head).length() < 1.5).unwrap_or(false);
                    let can_point = self.cursor.map(|c| (0.6..8.0).contains(&(c - head).length())).unwrap_or(false);
                    *side = if fastrand::bool() { 1.0 } else { -1.0 };
                    *action = if near && self.clock - self.last_wave > 40.0 {
                        Action::Wave
                    } else {
                        match fastrand::u8(0..20) {
                            10.. => {
                                let v = moves::standing(met);
                                Action::Move(v[fastrand::usize(0..v.len())])
                            }
                            0 | 1 if !met.hat => Action::Stretch,
                            2 | 3 if met.armed.is_none() => Action::Triceps,
                            4 | 5 => Action::CrossBody,
                            6 if self.clock - self.last_wave > 20.0 => Action::Wave,
                            7 | 8 if can_point => Action::Point,
                            _ => Action::LookAround,
                        }
                    };
                    if *action == Action::Wave {
                        self.last_wave = self.clock;
                        // wave with the hand on the cursor's side (her right hand is on screen-left)
                        if let Some(c) = self.cursor {
                            *side = if c.x < self.pos.x { 1.0 } else { -1.0 };
                        }
                    }
                    *action_t = 0.0;
                    *action_dur = match action {
                        Action::Wave => 2.6,
                        Action::Stretch => 3.4,
                        Action::Triceps | Action::CrossBody => rnd(5.0, 6.5),
                        Action::Point => 3.0,
                        Action::LookAround => 4.0,
                        Action::Move(v) => v.lasts(),
                        _ => 5.0,
                    };
                    *dur = dur.max(*t + *action_dur + 0.5);
                }
                let c = self.clock as f32;
                let (at, ad) = (*action_t, *action_dur);
                pose = match action {
                    Action::None => anim::idle(c, look),
                    Action::Stretch => anim::stretch(c, at, ad, look, met),
                    Action::Triceps => anim::triceps(c, at, ad, look, met, *side),
                    Action::CrossBody => anim::cross_body(c, at, ad, look, met, *side),
                    Action::Wave => anim::wave(c, at, ad, look, met, *side),
                    Action::Point => {
                        let target = self.cursor.unwrap_or(head + Vec2::new(-1.0, 0.0));
                        let shoulder = self.pos + Vec2::new(0.0, met.rest[anim::R_UARM].y);
                        anim::point(c, at, ad, look, met, self.point_dir(target - shoulder))
                    }
                    Action::LookAround => anim::look_around(c, at, ad, look),
                    Action::Move(v) => v.pose(c, at, ad, look, met, *side),
                };
                if *action != Action::None {
                    *action_t += dt;
                    if *action_t > *action_dur {
                        *action = Action::None;
                    }
                }
                if *t > *dur && *action == Action::None {
                    next = Some(self.choose_next(surfaces));
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: up, body: up };
                // after a walk she turns back to face you, stepping round
                target_yaw = 0.0;
            }
            State::Walk { target, off_edge } => {
                let dir = (*target - self.pos.x).signum();
                target_yaw = WALK_YAW * dir;
                let rem = if *off_edge { f32::MAX } else { (self.pos.x - *target).abs() };
                let step = self.go(dt, dir, rem, met);
                // a monitor edge with no monitor beside it is a wall
                if self.open_at(Vec2::new(self.pos.x + step + dir * 0.15, self.pos.y + 0.3)) {
                    self.pos.x += step;
                    self.stats.walked += step.abs();
                } else {
                    next = Some(idle_state(2.0, 4.0));
                }
                pose = anim::idle(self.clock as f32, look);
                if rem < 0.05 {
                    next = Some(idle_state(3.0, 7.0));
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: up, body: up };
            }
            State::Sit { act, at, dur, side } => {
                *at += dt;
                let c = self.clock as f32;
                let (a, d) = (*at, *dur);
                // being petted: she looks up towards the hand
                let look = match self.pet {
                    Some((pt, len)) => {
                        let w = anim::pet_weight(pt, len);
                        (look.0 * (1.0 - w), look.1 + (14.0 - look.1) * w)
                    }
                    None => look,
                };
                pose = match act {
                    SitAct::Rest => anim::sit(c, met, look, 3.0),
                    SitAct::Swing => anim::sit_swing(c, a, d, met, look),
                    SitAct::Doze => crate::moves::doze(c, a, d, met, look),
                    SitAct::Move(v) => v.pose(c, a, d, met, look),
                    SitAct::Cross => anim::sit_cross(c, a, d, met, look),
                    SitAct::LieSide => anim::lie_side(c, a, d, met, look, *side),
                    SitAct::LieBelly => anim::lie_belly(c, a, d, met, look, *side),
                    SitAct::Point => {
                        let target = self.cursor.unwrap_or(head + Vec2::new(-1.0, 0.0));
                        let shoulder = self.pos + Vec2::new(0.0, met.rest[anim::R_UARM].y + anim::sit_offset(met).y);
                        anim::sit_point(c, a, d, met, look, self.point_dir(target - shoulder))
                    }
                };
                if let Some((pt, len)) = self.pet {
                    let kind = match act {
                        SitAct::Swing => Some(anim::Petted::Swing),
                        SitAct::Cross => Some(anim::Petted::Cross),
                        SitAct::LieSide => Some(anim::Petted::LieSide),
                        SitAct::LieBelly => Some(anim::Petted::LieBelly),
                        SitAct::Rest | SitAct::Doze => Some(anim::Petted::Rest),
                        SitAct::Move(_) => Some(anim::Petted::Still),
                        SitAct::Point => None,
                    };
                    if let Some(kind) = kind {
                        pose = anim::petted(&pose, kind, c, pt, len, met, *side);
                    }
                    // she doesn't change position while she's being petted (nor start to as the
                    // hand lifts away: the longest ease out of a sitting idle is 1.6 s)
                    *dur = dur.max(*at + (len - pt) + 2.0);
                }
                target_yaw = if lying(*act) { 0.0 } else { 15.0 };
                // on her way out: once her legs are uncrossed, up she gets
                if self.leaving && *act == SitAct::Rest && *at > 1.0 {
                    next = Some(self.run_state(surfaces));
                }
                if *at > *dur {
                    // pick the next sitting idle; she never gets up by herself
                    let (na, nd) = if *act != SitAct::Rest {
                        (SitAct::Rest, rnd(3.0, 7.0))
                    } else {
                        let sits = moves::sitting(met);
                        match fastrand::usize(0..12 + 2 * sits.len()) {
                            n @ 12.. => {
                                let v = sits[(n - 12) / 2];
                                (SitAct::Move(v), v.lasts() * rnd(0.95, 1.3))
                            }
                            10 | 11 => (SitAct::Doze, rnd(8.5, 11.0)),
                            0..=2 => (SitAct::Swing, rnd(6.0, 12.0)),
                            // (nobody crosses his legs in leg armour)
                            3 | 4 if met.armed.is_none() => (SitAct::Cross, rnd(12.0, 25.0)),
                            5 | 6 => (SitAct::LieSide, rnd(15.0, 30.0)),
                            7 | 8 => (SitAct::LieBelly, rnd(15.0, 30.0)),
                            _ => (SitAct::Rest, rnd(4.0, 8.0)),
                        }
                    };
                    if lying(na) {
                        // lie with her head towards the side with more room
                        let (x0, x1) = self.current_surface(surfaces).map(|s| (s.x0, s.x1)).unwrap_or((self.pos.x - 1.0, self.pos.x + 1.0));
                        *side = if self.pos.x - x0 > x1 - self.pos.x { 1.0 } else { -1.0 };
                    }
                    if std::env::var_os("MEDEA_DEBUG").is_some() {
                        eprintln!("debug: sit act {:?} for {:.1}s", na, nd * quick());
                    }
                    *act = na;
                    *at = 0.0;
                    *dur = (nd * quick()).max(3.0);
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: up, body: up };
            }
            State::Run { dir, t, exit } => {
                *t += dt;
                target_yaw = RUN_YAW * *dir;
                if self.walk_v * *dir < 0.0 {
                    self.walk_v -= self.walk_v.signum() * (5.0 * dt).min(self.walk_v.abs());
                } else if self.from.is_some() && self.fade_stage != anim::Stage::Together {
                    // still getting up
                    self.walk_t = 0.0;
                } else {
                    self.walk_t += dt;
                    // (already walking that way, she only speeds up)
                    self.walk_v = *dir * self.walk_v.abs().max(crate::gait::sprint(self.walk_t, met));
                }
                let step = self.walk_v * dt;
                self.pos.x += step;
                self.stats.walked += step.abs();
                pose = anim::ready(self.clock as f32, look);
                if (self.pos.x - *exit) * *dir > 0.0 {
                    self.leaving = false;
                    self.last_exit = Some((*dir, *exit - *dir * 1.0, self.pos.y));
                    next = Some(State::Hidden);
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: up, body: up };
            }
            State::Hidden => {
                pose = self.last_pose.clone();
                target_yaw = self.yaw;
                placement = Placement::Standing { pos: Vec3::new(self.pos.x, -1000.0, 0.0), yaw: 0.0, tilt: up, body: up };
            }
            State::Enter { t, dir, wall } => {
                *t += dt;
                let c = self.clock as f32;
                let s = self.surface.as_ref().and_then(|id| surfaces.iter().find(|s| &s.id == id)).cloned();
                if let Some(s) = &s {
                    self.pos.y = s.y;
                }
                if *t < anim::SIDE_PEEK_END {
                    // put her head just inside the edge, whatever her build; the rest stays out of sight
                    let (p, lean, a) = anim::side_peek(c, *t, *dir, look);
                    let hd = anim::fk(&p, met).pos[anim::bi("head")] + Vec3::new(0.0, 0.08, 0.0) - Vec3::new(0.0, met.hips_h, 0.0);
                    let reach = (lean * hd).x;
                    self.pos.x = *wall - *dir * 0.17 * a - reach + *dir * 0.75 * (1.0 - a).max(0.0);
                    pose = p;
                    placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: lean, body: up };
                } else {
                    target_yaw = -WALK_YAW * *dir;
                    let inside = (*wall - self.pos.x) * *dir;
                    let room = s.as_ref().map(|s| if *dir > 0.0 { *wall - s.x0 } else { s.x1 - *wall }).unwrap_or(0.0);
                    let stop = (room - 0.4).clamp(0.3, 1.3);
                    self.enter_stop = stop;
                    let step = self.go(dt, -*dir, (stop - inside).max(0.0), met);
                    self.pos.x += step;
                    self.stats.walked += step.abs();
                    pose = anim::idle(c, look);
                    placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: up, body: up };
                    // far enough in (or as far as this ledge goes): turn to face you and say hello
                    if inside > stop - 0.05 {
                        next = Some(State::Idle { t: 0.0, dur: 4.5, action: Action::Wave, action_t: -0.35, action_dur: 2.6, side: if fastrand::bool() { 1.0 } else { -1.0 } });
                        self.last_wave = self.clock;
                    }
                }
                self.surface_offset = self.pos.x - s.as_ref().map(|s| s.win_x).unwrap_or(0.0);
            }
            State::Peek { t, x, top } => {
                *t += dt;
                // how far her head and shoulders hang below the top edge
                let full = met.height - met.rest[anim::L_UARM].y + 0.12;
                let peek = if *t < 0.7 {
                    // slide in with a little overshoot
                    let k = *t / 0.7;
                    full * (1.0 - (1.0 - k).powi(3)) * (1.0 + 0.12 * (k * std::f32::consts::PI).sin())
                } else if *t < PEEK_JUMP - 0.35 {
                    full
                } else {
                    // pull up a little before letting go
                    full - 0.1 * smooth01((*t - (PEEK_JUMP - 0.35)) / 0.3)
                };
                // she's upside down about her hips: hips sit (height - hips_h) above the top of her head
                let hips_y = *top - peek + (met.height - met.hips_h);
                self.pos = Vec2::new(*x, hips_y - met.hips_h);
                let flip = Quat::from_rotation_z(std::f32::consts::PI);
                pose = anim::peek(self.clock as f32, *t, look);
                if *t >= PEEK_JUMP {
                    // let go and flip upright while dropping onto whatever is below
                    self.release_y = None;
                    next = Some(State::Fall { vel: Vec2::new(0.0, 0.6), t: 0.0, tilt0: flip, ceil: f32::MAX, sit: false });
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: 0.0, tilt: flip, body: up };
            }
            State::Climb { t, surf, off, h0, tilt0, behind, front } => {
                *t += dt;
                let s = surfaces.iter().find(|s| &s.id == surf && s.win_x + *off >= s.x0 - 0.05 && s.win_x + *off <= s.x1 + 0.05).cloned();
                match s {
                    None => {
                        // the edge went away (window closed or moved off): drop
                        self.surface = None;
                        next = Some(State::Fall { vel: Vec2::ZERO, t: 0.0, tilt0: Quat::IDENTITY, ceil: f32::MAX, sit: false });
                        pose = self.last_pose.clone();
                        placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: 0.0, tilt: up, body: up };
                    }
                    Some(s) => {
                        let edge = s.y;
                        let x = s.win_x + *off;
                        // her hips relative to the edge, phase by phase
                        let sh = met.rest[anim::L_UARM].y - met.hips_h;
                        let reach = (met.rest[anim::L_HAND] - met.rest[anim::L_UARM]).length();
                        let hang = -(sh + reach * 0.95);
                        let (h, pull, fold, lean) = if *t < CLIMB_CATCH {
                            // spring up and catch the edge (overshoots a touch when jumping from below)
                            let k = *t / CLIMB_CATCH;
                            let e = 1.0 - (1.0 - k).powi(3);
                            let over = if *h0 < hang - 0.3 { 0.08 * (k * std::f32::consts::PI).sin() } else { 0.0 };
                            (*h0 + (hang - *h0) * e + over, 0.0, 0.0, 0.0)
                        } else if *t < CLIMB_PULL {
                            let s = *t - CLIMB_CATCH;
                            // her weight comes onto her arms; then she sinks a little to push off
                            let bob = 0.02 * (s * 5.0).sin() * (1.0 - smooth01(s / 0.8));
                            let sink = 0.022 * (std::f32::consts::PI * ((s - 0.45) / 0.40).clamp(0.0, 1.0)).sin();
                            (hang + bob - sink, 0.0, 0.0, 0.0)
                        } else if *t < CLIMB_MANTLE {
                            let k = smooth01((*t - CLIMB_PULL) / (CLIMB_MANTLE - CLIMB_PULL));
                            (hang + (-0.42 - hang) * k, k, 0.0, 0.4 * k)
                        } else {
                            let k = smooth01((*t - CLIMB_MANTLE) / (CLIMB_END - CLIMB_MANTLE));
                            (-0.42 + (CLIMB_KNEEL_H + 0.42) * k, 1.0, k, 0.4 + 0.6 * k)
                        };
                        // up the front: once kneeling on top she turns round to face you
                        let end = if *front { CLIMB_END + CLIMB_TURN } else { CLIMB_END };
                        let turn = if *front { smooth01((*t - CLIMB_END) / CLIMB_TURN) } else { 1.0 };
                        let yaw = if *front { 180.0 * (1.0 - turn) } else { 0.0 };
                        // a little lift of the hips as she shuffles round
                        let h = h + if *front && *t > CLIMB_END { 0.025 * (turn * std::f32::consts::PI).sin() } else { 0.0 };
                        self.yaw = yaw;
                        self.pos = Vec2::new(x, edge + h - met.hips_h);
                        // her clothes come up over the edge with her legs
                        if *t > CLIMB_MANTLE {
                            self.seat_rise = Some(edge - 0.9 * (1.0 - smooth01((*t - CLIMB_MANTLE) / (0.75 * (CLIMB_END - CLIMB_MANTLE)))));
                        }
                        pose = anim::climb(self.clock as f32, *t - CLIMB_CATCH, met, met.hips_h - h, pull, fold, lean, if *front { (0.0, -10.0) } else { look });
                        // flipping over from upside down to catch the edge takes a moment
                        let k = smooth01(*t / CLIMB_FLIP);
                        let tilt = tilt0.slerp(Quat::IDENTITY, k);
                        if *behind {
                            self.clip_below = Some(crate::render::Clip { y: edge, z: f32::MAX, x0: s.x0, x1: s.x1 });
                            self.clip_hold = Some((surf.clone(), 0.0));
                        }
                        let feet = self.pos;
                        target_yaw = yaw;
                        // from behind she hangs a little behind the edge, up the front a little in
                        // front of it, coming onto the edge as she gets her legs over
                        let z = if *behind { -0.15 * (1.0 - fold) } else if *front { 0.16 * (1.0 - fold) } else { 0.0 };
                        let mut pl = Placement::Standing { pos: feet.extend(z), yaw, tilt, body: up };
                        if *t >= end {
                            // hand over to sitting: her feet origin moves to the edge, and the pose we
                            // fade from carries the same drop so nothing jumps
                            self.pos = Vec2::new(x, edge);
                            self.land_on(&s);
                            self.last_pose.offset = Vec3::new(0.0, h - met.hips_h, 0.0);
                            pl = Placement::Standing { pos: self.pos.extend(0.0), yaw, tilt, body: up };
                            next = Some(sit_state());
                            // legs unfold forward over the front of the edge
                            next_fade = 0.9;
                        }
                        placement = pl;
                    }
                }
            }
            State::Fall { vel, t, tilt0, ceil, sit: sit_after } => {
                *t += dt;
                let y0 = self.pos.y;
                vel.y -= GRAVITY * dt;
                vel.x *= 1.0 - 0.3 * dt;
                let nx = self.pos.x + vel.x * dt;
                // walls: the sides of a monitor with nothing beside it
                if self.open_at(Vec2::new(nx + vel.x.signum() * 0.15, self.pos.y + met.hips_h)) {
                    self.pos.x = nx;
                } else {
                    vel.x = -vel.x * 0.4;
                }
                self.pos.y += vel.y * dt;
                // ceiling: the top of the monitor she was on (stacked monitors need a drag)
                if self.pos.y + met.height > *ceil && vel.y > 0.0 {
                    self.pos.y = *ceil - met.height;
                    vel.y = -vel.y * 0.2;
                }
                if vel.y <= 0.0 {
                    // right after a drop, an edge between her hips and feet counts, and she sits on it
                    let rel = self.release_y.take();
                    let y_from = rel.map(|r| r.max(y0)).unwrap_or(y0);
                    if let Some(s) = self.surface_under(surfaces, self.pos.x, y_from, self.pos.y) {
                        let sit = if rel.is_some() { s.y > y0 + 0.08 } else { *sit_after };
                        if std::env::var_os("MEDEA_DEBUG").is_some() {
                            eprintln!("debug: land on {:?} y {:.2} from y0 {:.2} y_from {:.2} sit {}", s.id, s.y, y0, y_from, sit);
                        }
                        self.pos.y = s.y;
                        self.land_on(&s);
                        next = Some(if sit { sit_state() } else { State::Land { t: 0.0 } });
                    } else {
                        // never fall out of the bottom of the monitor she's in
                        let bottom = self
                            .regions
                            .iter()
                            .filter(|r| self.pos.x >= r.x0 && self.pos.x <= r.x1 && r.y0 <= y0 + 0.01)
                            .map(|r| r.y0)
                            .fold(f32::MIN, f32::max);
                        if bottom > f32::MIN && self.pos.y < bottom {
                            let floor = surfaces
                                .iter()
                                .filter(|s| matches!(s.id, SurfaceId::Floor(_)) && self.pos.x >= s.x0 && self.pos.x <= s.x1 && s.y >= bottom - 0.01 && s.y <= y0 + 0.01)
                                .max_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
                                .cloned();
                            match floor {
                                Some(s) => {
                                    self.pos.y = s.y;
                                    self.land_on(&s);
                                }
                                None => self.pos.y = bottom,
                            }
                            next = Some(if *sit_after { sit_state() } else { State::Land { t: 0.0 } });
                        }
                    }
                }
                // fell past the bottom of the lowest monitor here: jump back up, catch the top of the
                // taskbar from behind and climb up onto it
                if next.is_none() {
                    let x = self.pos.x;
                    let floors = surfaces.iter().filter(|s| matches!(s.id, SurfaceId::Floor(_)));
                    let lowest = floors
                        .clone()
                        .filter(|s| x >= s.x0 && x <= s.x1)
                        .min_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
                        .or_else(|| floors.min_by(|a, b| (a.x0 - x).max(x - a.x1).partial_cmp(&(b.x0 - x).max(x - b.x1)).unwrap()))
                        .cloned();
                    if let Some(f) = lowest {
                        if self.pos.y + met.hips_h < f.y - 0.05 {
                            if std::env::var_os("MEDEA_DEBUG").is_some() {
                                eprintln!("debug: fell past the bottom; climbing back up onto {:?}", f.id);
                            }
                            let off = x.clamp(f.x0 + 0.3, f.x1 - 0.3) - f.win_x;
                            let k = (*t / TUMBLE_TIME).min(1.0);
                            let tilt = tilt0.slerp(Quat::IDENTITY, k * k * (3.0 - 2.0 * k));
                            next = Some(State::Climb { t: 0.0, surf: f.id.clone(), off, h0: -2.4, tilt0: tilt, behind: true, front: false });
                        }
                    }
                }
                pose = anim::fall(*t);
                let tilt = |t: f32| tilt0.slerp(Quat::IDENTITY, smooth01(t / TUMBLE_TIME));
                let mut now = tilt(*t);
                if matches!(next, Some(State::Land { .. } | State::Sit { .. })) {
                    // she may not be upright yet, or be caught by an edge at her waist: she gets up onto it
                    // from where she is
                    let was = tilt((*t - dt).max(0.0));
                    let turning = (now * was.inverse()).to_scaled_axis() / dt.max(1e-3);
                    self.over = Some((was.to_scaled_axis(), turning, Vec3::Y * (y0 - self.pos.y).clamp(-met.hips_h, 0.3)));
                    now = up;
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: 0.0, tilt: now, body: up };
            }
            State::Land { t } => {
                *t += dt;
                pose = anim::land(self.clock as f32, *t, look, met);
                if *t > 0.84 {
                    next = Some(idle_state(2.0, 5.0));
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: up, body: up };
            }
            State::Pet { t } => {
                *t += dt;
                let (pt, len) = self.pet.unwrap_or((anim::PET_DUR, anim::PET_DUR));
                pose = anim::pet(self.clock as f32, pt, len, look, met);
                if pt >= len {
                    next = Some(idle_state(3.0, 6.0));
                }
                placement = Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt: up, body: up };
            }
            State::Grabbed { part, t, swing, swing_v, side, start, limp } => {
                *t += dt;
                let c = self.cursor.unwrap_or(self.pos);
                self.pos = c;
                let l = 0.85;
                let sub = ((dt * 240.0).round() as usize).clamp(4, 24);
                let h = dt / sub as f32;
                for _ in 0..sub {
                    let mut acc = -(GRAVITY / l) * swing.sin() - 2.2 * *swing_v - (cursor_a.x / l) * swing.cos();
                    // swung far out, she's held back more and more
                    let far = (swing.abs() - SWING_FREE).max(0.0);
                    acc -= swing.signum() * far * (90.0 + 500.0 * far) + 40.0 * far * *swing_v;
                    *swing_v += acc * h;
                    *swing += *swing_v * h;
                    limp.step(*swing, acc, cursor_a.y, h);
                }
                // (that's never reached but by a jump)
                if swing.abs() > 1.45 {
                    (*swing, *swing_v) = (swing.clamp(-1.45, 1.45), 0.0);
                }
                let flip = (*t / FLIP_TIME).min(1.0);
                // the swing settles in as she flips over
                pose = anim::hang(*part, *t, limp, flip);
                placement = Placement::Hanging { part: *part, cursor: c.extend(0.0), swing: *swing * flip, flip, side: *side, start: *start };
            }
        }
        if matches!(state, State::Grabbed { .. } | State::Fall { .. } | State::Pet { .. }) {
            target_yaw = 0.0;
        }
        // on her feet she turns with some weight, stepping round; otherwise she just eases round
        let along = match &state {
            State::Walk { target, .. } => Some((*target - self.pos.x).signum()),
            State::Enter { t, dir, .. } if *t >= anim::SIDE_PEEK_END => Some(-*dir),
            State::Run { dir, .. } => Some(*dir),
            _ => None,
        };
        if along.is_some() {
            self.walk_yaw = Some(target_yaw);
        } else if let (Some(y), Some(g), State::Idle { .. }) = (self.walk_yaw, &self.gait, &state) {
            // first she brings her feet together, then she turns
            if g.gathered(self.yaw) {
                self.walk_yaw = None;
            } else {
                target_yaw = y;
            }
        }
        let on_feet = along.is_some() || matches!(state, State::Idle { .. } | State::Pet { .. });
        if on_feet {
            let w = if along.is_some() { 6.0 } else { 4.6 };
            // stopped in mid-stride (someone wants to pet her): she comes to rest, not to a dead stop
            if along.is_none() && self.walk_v != 0.0 {
                self.walk_v -= self.walk_v.signum() * (3.2 * dt).min(self.walk_v.abs());
                let x = self.pos.x + self.walk_v * dt;
                if self.surface.is_some() && self.current_surface(surfaces).is_some_and(|s| x > s.x0 + 0.05 && x < s.x1 - 0.05) && self.open_at(Vec2::new(x + self.walk_v.signum() * 0.15, self.pos.y + 0.3)) {
                    self.surface_offset += self.walk_v * dt;
                    self.pos.x = x;
                }
            }
            if self.gait.is_none() && (along.is_some() || (target_yaw - self.yaw).abs() > 6.0) {
                self.gait = Some(crate::gait::Gait::standing(met, self.pos.extend(0.0), self.yaw));
            }
            let turning = (self.yaw, self.yaw_v);
            (self.yaw, self.yaw_v) = anim::spring(turning, target_yaw, w, dt);
            let soon = anim::spring((self.yaw, self.yaw_v), target_yaw, w, 0.42).0;
            if let Some(g) = &mut self.gait {
                use crate::gait::Going;
                let root = self.pos.extend(0.0);
                let going = match along {
                    Some(d) => Going::Along(d),
                    None => Going::Stand(target_yaw),
                };
                if let (Some(d), true) = (along, self.walk_t <= dt * 1.5) {
                    g.set_off(d);
                }
                let (v, t0) = (self.walk_v, self.walk_t);
                let rem = match &state {
                    State::Walk { target, off_edge: false } => (*target - self.pos.x).abs(),
                    State::Enter { dir, wall, .. } => (self.enter_stop - (*wall - self.pos.x) * *dir).max(0.0),
                    _ => f32::MAX,
                };
                let full = crate::gait::pace(met);
                let running = matches!(state, State::Run { .. });
                g.hurry = running;
                g.step(dt, met, going, root, v, self.yaw, soon, &|ahead| match along {
                    Some(d) => {
                        // the same rule she walks by, a little into the future
                        let (mut x, mut t, mut left) = (0.0f32, t0, rem);
                        let n = (ahead / 0.02).ceil().max(1.0);
                        let mut u = v.abs();
                        for _ in 0..n as i32 {
                            t += ahead / n;
                            u = if running { u.max(crate::gait::sprint(t, met)) } else { crate::gait::speed(t, left, full) };
                            let s = (u * ahead / n).min(left);
                            x += s;
                            left -= s;
                        }
                        (x * d, u * d)
                    }
                    None => {
                        let t = ahead.min(v.abs() / 3.2);
                        (v * t - v.signum() * 1.6 * t * t, 0.0)
                    }
                });
                if along.is_none() && self.walk_v == 0.0 && g.settled(met, root, target_yaw) && (target_yaw - self.yaw).abs() < 0.4 {
                    self.gait = None;
                    // (the last millimetre of bend in her knees goes gradually)
                    if self.from.is_none() {
                        self.from = Some((self.last_pose.clone(), 0.0));
                        self.fade_len = 0.3;
                        self.fade_stage = anim::Stage::Together;
                    }
                }
            }
            if self.gait.is_none() && along.is_none() {
                self.yaw_v = 0.0;
                self.walk_v = 0.0;
            }
            // the rest of her goes with the stride
            if let Some(g) = &self.gait {
                pose = g.wear(pose, self.clock as f32, look, met);
            }
            // standing about, she puts her weight on one leg, and now and then on the other
            if let State::Idle { action, side, .. } = &state {
                self.stance_t -= dt;
                if self.stance_t < 0.0 {
                    self.stance_t = rnd(9.0, 20.0);
                    self.stance_to = if self.stance_to.abs() < 0.1 { [-1.0, 1.0][fastrand::usize(0..2)] } else { -self.stance_to.signum() } * rnd(0.75, 1.0);
                }
                // reaching up with one arm, she stands on the other side's leg
                match action {
                    Action::Wave => self.stance_to = *side,
                    Action::Stretch | Action::Move(_) => self.stance_to = 0.0,
                    _ => {}
                }
            }
            let easy = matches!(state, State::Idle { .. }) && self.gait.is_none();
            self.stance = anim::spring(self.stance, if easy { self.stance_to } else { 0.0 }, if easy { 3.4 } else { 7.0 }, dt);
            let st = self.stance.0;
            let holding = matches!(state, State::Idle { action: Action::CrossBody | Action::Triceps, action_t, action_dur, .. } if action_t > 0.0 && action_t < action_dur - 0.4);
            self.room = anim::spring(self.room, if holding { 0.0 } else { 1.0 }, 12.0, dt);
            let room = self.room.0;
            if st.abs() > 0.002 {
                if self.gait.is_some() {
                    crate::gait::settle_hips(&mut pose, met, st, 1.0);
                } else {
                    crate::gait::on_her_feet(&mut pose, met, 0.0, |p| crate::gait::settle_hips(p, met, st, room));
                }
            }
            // she looks where she's turning before she turns there
            let ahead = if self.gait.is_some() { (target_yaw - self.yaw).clamp(-55.0, 55.0) } else { 0.0 };
            self.lead = anim::spring(self.lead, ahead, 11.0, dt);
            let l = self.lead.0;
            if l.abs() > 0.05 {
                pose.mul("head", ry_deg(l * 0.26)).mul("neck", ry_deg(l * 0.18)).mul("chest", ry_deg(l * 0.12)).mul("spine", ry_deg(l * 0.06));
            }
        } else {
            self.gait = None;
            (self.stance, self.lead) = ((0.0, 0.0), (0.0, 0.0));
            (self.yaw_v, self.walk_v) = (0.0, 0.0);
            self.yaw += (target_yaw - self.yaw) * (dt * 6.0).min(1.0);
        }
        if along.is_none() {
            self.walk_t = 0.0;
        }
        let placement = match placement {
            Placement::Standing { tilt, body, .. } if on_feet => Placement::Standing { pos: self.pos.extend(0.0), yaw: self.yaw, tilt, body },
            p => p,
        };
        self.state = state;
        if let Some(mut n) = next {
            // on her way out: once she's back on her feet she carries on running
            if self.leaving && matches!(n, State::Idle { .. } | State::Sit { .. }) {
                n = self.run_state(surfaces);
            }
            self.set_state_fade(n, next_fade);
        }
        // stop limiting her to one monitor once she's dropped clear of the top edge
        if let Some(c) = self.enter_clip {
            let keep = match self.state {
                State::Peek { .. } => true,
                State::Fall { .. } => self.pos.y + met.height > c.y,
                _ => false,
            };
            if !keep {
                self.enter_clip = None;
            }
        }

        // cross-fade between states
        let mut out = pose;
        if let Some((from, ft)) = &mut self.from {
            *ft += dt;
            let k = (*ft / self.fade_len).min(1.0);
            out = from.blend_staged(&out, k, self.fade_stage, met);
            if *ft >= self.fade_len {
                self.from = None;
            }
        }

        // her legs go where her feet are, whatever the rest of her is blending from
        if let Some(g) = &mut self.gait {
            let root = self.pos.extend(0.0);
            g.legs(&mut out, met, root, self.yaw, dt);
        }

        // blinking
        self.next_blink -= dt;
        if self.next_blink <= 0.0 {
            self.blink_t = 0.0;
            self.next_blink = rnd(2.0, 6.0);
        }
        if self.blink_t >= 0.0 {
            self.blink_t += dt;
            let b = 1.0 - ((self.blink_t / 0.14) * 2.0 - 1.0).abs();
            let i = anim::EXPRS.iter().position(|e| *e == "blink").unwrap();
            if !matches!(self.state, State::Fall { .. }) {
                out.expr[i] = out.expr[i].max(b.clamp(0.0, 1.0));
            }
            if self.blink_t > 0.14 {
                self.blink_t = -1.0;
            }
        }
        // whatever the animation or blend asked for, keep every joint within human range
        anim::limit(&mut out, met);
        if let Some(a) = met.armed {
            a.body.clear(&mut out, met);
            anim::limit(&mut out, met);
        }
        // the pose's own whole-body rotation and drop (sitting, lying) become part of the placement
        let placement = match placement {
            Placement::Standing { mut pos, yaw, mut tilt, .. } => {
                if matches!(self.state, State::Fall { .. } | State::Climb { .. } | State::Hidden) {
                    self.over = None;
                } else if let Some((turn, rate, off)) = self.over.as_mut() {
                    // comes to rest without swinging back
                    const W: f32 = 13.0;
                    let (e, b) = ((-W * dt).exp(), *rate + *turn * W);
                    *rate = (*rate - b * (W * dt)) * e;
                    *turn = (*turn + b * dt) * e;
                    *off *= e;
                    pos += *off;
                    tilt = Quat::from_scaled_axis(*turn) * tilt;
                    if turn.length() + rate.length() * 0.1 + off.length() < 0.002 {
                        self.over = None;
                    }
                }
                self.last_orient = tilt * Quat::from_rotation_y(yaw.to_radians()) * out.body;
                Placement::Standing { pos: pos + out.offset, yaw, tilt, body: out.body }
            }
            h => {
                self.over = None;
                h
            }
        };
        self.last_pose = out.clone();
        (out, placement)
    }

    /// One frame of walking towards something `rem` away: how far she moves.
    fn go(&mut self, dt: f32, dir: f32, rem: f32, met: &Metrics) -> f32 {
        if self.walk_v * dir < 0.0 {
            // going back the way she came: she has to stop first
            self.walk_v -= self.walk_v.signum() * (3.2 * dt).min(self.walk_v.abs());
            return self.walk_v * dt;
        }
        self.walk_t += dt;
        self.walk_v = dir * crate::gait::speed(self.walk_t, rem, crate::gait::pace(met));
        dir * (self.walk_v.abs() * dt).min(rem)
    }

    fn choose_next(&mut self, surfaces: &[Surface]) -> State {
        let (x0, x1) = self.walk_span(surfaces);
        let (x0, x1) = (x0 + 0.3, x1 - 0.3);
        let r = fastrand::f32();
        if std::env::var_os("MEDEA_DEBUG").is_some() {
            eprintln!("debug: standing, choose next (r {r:.2})");
        }
        if r < 0.5 && x1 - x0 > 0.6 {
            let mut target = rnd(x0, x1);
            for _ in 0..4 {
                if (target - self.pos.x).abs() > 0.4 {
                    break;
                }
                target = rnd(x0, x1);
            }
            State::Walk { target, off_edge: false }
        } else {
            idle_state(3.0, 7.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Petted while sitting or lying, she stays in that pose (no snapping back to plain sitting),
    /// nothing jumps between frames, and the hand comes and goes.
    #[test]
    fn petting_keeps_her_pose() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let rig = crate::rig::Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let regions = vec![Region { x0: 0.0, x1: 8.0, y0: 100.0, y1: 104.5 }];
        let surfaces = vec![
            Surface { id: SurfaceId::Floor(0), y: 100.0, x0: 0.0, x1: 8.0, win_x: 0.0 },
            Surface { id: SurfaceId::Window("w".into()), y: 102.0, x0: 2.0, x1: 6.0, win_x: 2.0 },
        ];
        let dt = 1.0 / 60.0;
        for act in [SitAct::Rest, SitAct::Swing, SitAct::Cross, SitAct::LieSide, SitAct::LieBelly] {
            for side in [1.0, -1.0] {
                let mut b = Brain::new(regions.clone(), Vec2::new(4.0, 102.0));
                b.state = State::Sit { act, at: 0.0, dur: 6.0, side };
                b.pos = Vec2::new(4.0, 102.0);
                b.surface_offset = 2.0;
                b.surface = Some(SurfaceId::Window("w".into()));
                b.from = None;
                b.cursor_moved(Vec2::new(5.0, 103.0), None);
                let mut prev = None;
                for _ in 0..(60 * 4) {
                    prev = Some(b.update(dt, &surfaces, &met).0);
                }
                b.pet();
                assert!(b.pet_hand().is_some(), "{act:?}: no hand");
                let mut worst = 0.0f32;
                let mut seen_gone = false;
                for f in 0..(60 * 4) {
                    // a second pat half-way keeps it going
                    if f == 90 {
                        b.pet();
                    }
                    let (p, _) = b.update(dt, &surfaces, &met);
                    match b.state {
                        State::Sit { act: a, .. } => assert_eq!(a, act, "petting changed her pose"),
                        ref s => panic!("{act:?}: petting made her {s:?}"),
                    }
                    if let Some(q) = &prev {
                        for i in 0..p.rot.len() {
                            let d = p.rot[i].angle_between(q.rot[i]).to_degrees();
                            if d > 6.0 {
                                eprintln!("  {act:?} frame {f}: {} {d:.1}° pet {:?} state {:?}", anim::BONES[i], b.pet_hand(), b.state);
                            }
                            worst = worst.max(d);
                        }
                        worst = worst.max(p.body.angle_between(q.body).to_degrees());
                    }
                    prev = Some(p);
                    if f == 150 {
                        assert!(b.pet_hand().is_some(), "{act:?}: the second pat didn't keep it going");
                    }
                    seen_gone |= b.pet_hand().is_none();
                }
                assert!(seen_gone, "{act:?}: the hand never went away");
                assert!(worst < 6.0, "{act:?} side {side}: a joint jumped {worst:.1}° in one frame");
                eprintln!("{act:?} side {side}: biggest change in one frame {worst:.1}°");
            }
        }
    }

    /// Simulate minutes of standing and sitting and check the head and neck never jump between frames.
    #[test]
    fn head_never_snaps() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let rig = crate::rig::Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let regions = vec![Region { x0: 0.0, x1: 8.0, y0: 100.0, y1: 104.5 }];
        let surfaces = vec![
            Surface { id: SurfaceId::Floor(0), y: 100.0, x0: 0.0, x1: 8.0, win_x: 0.0 },
            Surface { id: SurfaceId::Window("w".into()), y: 102.0, x0: 2.0, x1: 6.0, win_x: 2.0 },
        ];
        fastrand::seed(7);
        let (head, neck) = (anim::bi("head"), anim::bi("neck"));
        for sitting in [false, true] {
            let mut b = Brain::new(regions.clone(), Vec2::new(4.0, 103.0));
            let dt = 1.0 / 60.0;
            let mut prev: Option<Pose> = None;
            let mut worst = 0.0f32;
            let mut last_w = 0.0f32;
            for f in 0..(60 * 400) {
                // cursor wanders around her
                let t = f as f32 * dt;
                b.cursor_moved(Vec2::new(4.0 + 2.5 * (t * 0.13).sin(), 102.5 + 1.2 * (t * 0.21).cos()), None);
                if sitting && f == 300 {
                    b.state = sit_state();
                    b.pos = Vec2::new(4.0, 102.0);
                    b.surface_offset = 2.0;
                    b.surface = Some(SurfaceId::Window("w".into()));
                    b.from = None;
                    prev = None;
                }
                let (p, _) = b.update(dt, &surfaces, &met);
                if f > 400 {
                    if let Some(q) = &prev {
                        let d = |i: usize| p.rot[i].angle_between(q.rot[i]).to_degrees();
                        let w = d(head).max(d(neck)).max(p.body.angle_between(q.body).to_degrees());
                        if w > worst {
                            worst = w;
                        }
                        // (a wolf's shake is quick on purpose, but still smooth)
                        let quick = matches!(b.state, State::Idle { action: Action::Move(Move::Shake), .. });
                        assert!(w < if quick { 9.0 } else { 4.0 }, "snap of {w:.1}° at frame {f} in {:?}", b.state);
                        // no sudden start or stop either
                        let jerk = (w - last_w).abs();
                        assert!(jerk < 2.5, "jolt of {jerk:.1}° at frame {f} in {:?}", b.state);
                        last_w = w;
                    }
                }
                prev = Some(p);
                if sitting {
                    assert!(f < 300 || matches!(b.state, State::Sit { .. }), "stood up by herself at {f}: {:?}", b.state);
                } else if f > 400 {
                    assert!(!matches!(b.state, State::Sit { .. }), "sat down by herself");
                }
            }
            eprintln!("sitting {sitting}: worst head/neck/body change per frame {worst:.2}°");
        }
    }

    /// Hide from standing and from lying down, then come back: she must get off screen, peek in
    /// over the cursor, and land on her feet, with no snaps along the way.
    #[test]
    fn hide_and_show() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let rig = crate::rig::Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let regions = vec![Region { x0: 0.0, x1: 8.0, y0: 100.0, y1: 104.5 }];
        let surfaces = vec![
            Surface { id: SurfaceId::Floor(0), y: 100.0, x0: 0.0, x1: 8.0, win_x: 0.0 },
            Surface { id: SurfaceId::Window("w".into()), y: 102.0, x0: 2.0, x1: 6.0, win_x: 2.0 },
        ];
        let dt = 1.0 / 60.0;
        for lying in [false, true] {
            fastrand::seed(3);
            let mut b = Brain::new(regions.clone(), Vec2::new(4.5, 103.0));
            b.cursor_moved(Vec2::new(6.5, 103.5), None);
            for _ in 0..240 {
                b.update(dt, &surfaces, &met);
            }
            if lying {
                b.state = State::Sit { act: SitAct::LieBelly, at: 3.0, dur: 30.0, side: 1.0 };
                b.pos = Vec2::new(4.5, 102.0);
                b.surface_offset = 2.5;
                b.surface = Some(SurfaceId::Window("w".into()));
                b.from = None;
                for _ in 0..120 {
                    b.update(dt, &surfaces, &met);
                }
            }
            b.hide(&surfaces);
            let mut prev = b.last_pose.clone();
            let mut frames = 0;
            while !b.is_hidden() {
                let (p, _) = b.update(dt, &surfaces, &met);
                let d = p.rot[anim::bi("head")].angle_between(prev.rot[anim::bi("head")]).to_degrees().max(p.body.angle_between(prev.body).to_degrees());
                assert!(d < 6.0, "snap of {d:.1}° while leaving (lying {lying}) in {:?}", b.state);
                prev = p;
                frames += 1;
                assert!(frames < 60 * 20, "never got off screen: {:?} at {:?}", b.state, b.pos);
            }
            assert!(b.pos.x < 0.0 || b.pos.x > 8.0, "hid on screen at {:?}", b.pos);
            b.show();
            assert!(matches!(b.state, State::Peek { .. }));
            let mut frames = 0;
            loop {
                b.update(dt, &surfaces, &met);
                frames += 1;
                if matches!(b.state, State::Idle { .. }) {
                    break;
                }
                assert!(frames < 60 * 10, "didn't land: {:?}", b.state);
            }
            // landed under the cursor: on the floor (no window at x 6.5) and on screen
            assert!((b.pos.x - 6.5).abs() < 0.5 && (b.pos.y - 100.0).abs() < 0.01, "landed at {:?}", b.pos);
            assert!(b.enter_clip.is_none());
        }
    }

    /// Walking any distance, and running, at any frame rate: a foot that's down stays where it is, no shoe
    /// goes through the floor or the other shoe, and no joint of her legs moves faster than a person's.
    #[test]
    fn feet_stay_where_they_land() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let met = anim::metrics(&m, &crate::rig::Rig::new(&m));
        let surfaces = vec![Surface { id: SurfaceId::Floor(0), y: 1.0, x0: 0.0, x1: 60.0, win_x: 0.0 }];
        let shoe = met.shoe;
        for (rate, speed) in [(60.0f32, ""), (240.0, ""), (165.0, ""), (144.0, ""), (30.0, ""), (60.0, "run"), (240.0, "run")] {
            let dt = 1.0 / rate;
            let (mut slid, mut sunk, mut fast) = ((0.0f32, String::new()), (0.0f32, String::new()), (0.0f32, String::new()));
            for d in if speed == "run" { vec![0.0f32] } else { vec![0.45, 0.6, 0.8, 1.0, 1.25, 1.5, 2.0, 3.0, -0.5, -0.75, -0.95, -1.3, -2.2] } {
                fastrand::seed(4);
                let mut b = Brain::new(vec![Region { x0: 0.0, x1: 60.0, y0: 0.0, y1: 4.5 }], Vec2::new(30.0, 1.2));
                for _ in 0..(2.0 / dt) as usize {
                    b.update(dt, &surfaces, &met);
                }
                b.stage(if speed == "run" { "run".into() } else { format!("walk:{d}") }.as_str(), 30.0, &surfaces);
                let mut last: [Option<Vec3>; 2] = [None, None];
                // (how fast is measured over 1/60 s, however often she's drawn)
                let every = (rate / 60.0).round().max(1.0) as usize;
                let mut rot: std::collections::VecDeque<[f32; 2]> = Default::default();
                for f in 0..(if speed == "run" { 3.0 } else { d.abs() / 0.9 + 3.5 } / dt) as usize {
                    let (p, pl) = b.update(dt, &surfaces, &met);
                    let Placement::Standing { pos, yaw, .. } = pl else { panic!() };
                    let fk = anim::fk(&p, &met);
                    let turn = Quat::from_rotation_y(yaw.to_radians());
                    let planted = b.gait.as_ref().map(|g| g.planted()).unwrap_or([false; 2]);
                    let now = || format!("{d} m at {rate} fps, {:.2} s", f as f32 * dt);
                    for i in 0..2 {
                        let j = [anim::L_ULEG, anim::R_ULEG][i] + 2;
                        let ankle = pos + turn * fk.pos[j];
                        let q = turn * fk.rot[j];
                        // the joint of the toes: what the foot rolls over and turns on
                        let ball = ankle + q * Vec3::new(0.0, shoe.ball.y - shoe.ankle, shoe.ball.x);
                        let toes = q * Quat::from_rotation_x(-p.toes[i].to_radians());
                        let tip = ball + toes * Vec3::new(0.0, -shoe.ball.y, shoe.tip - shoe.ball.x);
                        let heel = ankle + q * Vec3::new(0.0, -shoe.ankle, shoe.heel);
                        let low = pos.y - tip.y.min(heel.y);
                        if low > sunk.0 {
                            sunk = (low, now());
                        }
                        // (landing on the heel and leaving from the tip, it moves; flat, it doesn't)
                        let flat = planted[i] && (ball.y - pos.y - shoe.ball.y).abs() < 0.0015;
                        if let (true, Some(l)) = (flat, last[i]) {
                            let s = Vec2::new(ball.x - l.x, ball.z - l.z).length();
                            if s > slid.0 {
                                slid = (s, now());
                            }
                        }
                        last[i] = flat.then(|| last[i].unwrap_or(ball));
                    }
                    let knees = [anim::L_ULEG + 1, anim::R_ULEG + 1].map(|k| p.rot[k].to_scaled_axis().length().to_degrees());
                    if let Some(r) = (rot.len() == every).then(|| rot.pop_front().unwrap()) {
                        for i in 0..2 {
                            let v = (knees[i] - r[i]).abs() / (dt * every as f32);
                            if v > fast.0 {
                                fast = (v, now());
                            }
                        }
                    }
                    rot.push_back(knees);
                }
            }
            eprintln!("{rate} fps {speed}: a planted foot slides {:.1} mm ({}), a shoe goes {:.1} mm into the floor ({}), knees turn {:.0} degrees a second ({})", slid.0 * 1000.0, slid.1, sunk.0 * 1000.0, sunk.1, fast.0, fast.1);
            assert!(slid.0 < 0.010, "a planted foot slides {:.1} mm: {}", slid.0 * 1000.0, slid.1);
            assert!(sunk.0 < 0.009, "a shoe goes {:.1} mm into the floor: {}", sunk.0 * 1000.0, sunk.1);
            assert!(fast.0 < if speed == "run" { 1250.0 } else { 700.0 }, "knees turn {:.0} degrees a second: {}", fast.0, fast.1);
        }
    }

    /// Changing avatar: one runs off, the next leans in from that same side with only her head (and a
    /// bit of shoulder) showing, then walks on, without anything jumping.
    #[test]
    fn comes_in_from_the_side_she_left() {
        let Some((met, regions, surfaces)) = setup() else { return };
        let dt = 1.0 / 60.0;
        for (x, side) in [(1.2f32, -1.0f32), (6.9, 1.0)] {
            fastrand::seed(9);
            let mut b = Brain::new(regions.clone(), Vec2::new(x, 100.5));
            for _ in 0..120 {
                b.update(dt, &surfaces, &met);
            }
            b.state = idle_state(60.0, 60.0);
            b.pos.x = x;
            b.surface_offset = x - surfaces[0].win_x;
            b.hide(&surfaces);
            let mut n = 0;
            while !b.is_hidden() {
                b.update(dt, &surfaces, &met);
                n += 1;
                assert!(n < 60 * 15, "never left: {:?}", b.state);
            }
            b.enter_from_side(&surfaces);
            let wall = if side < 0.0 { regions[0].x0 } else { regions[0].x1 };
            assert!(matches!(b.state, State::Enter { dir, .. } if dir == side), "came in on the wrong side: {:?}", b.state);
            let (mut head_in, mut prev, mut frames) = (0.0f32, None::<(Pose, Vec3)>, 0);
            loop {
                let (p, pl) = b.update(dt, &surfaces, &met);
                let Placement::Standing { pos, yaw, tilt, body } = pl else { panic!("not standing") };
                let up = Vec3::new(0.0, met.hips_h, 0.0);
                let f = anim::fk(&p, &met);
                let at = |j: usize, o: Vec3| pos + up + tilt * Quat::from_rotation_y(yaw.to_radians()) * body * (f.pos[j] + o - up);
                let inside = |v: Vec3| (wall - v.x) * side;
                let head = at(anim::bi("head"), Vec3::new(0.0, 0.08, 0.0));
                if matches!(b.state, State::Enter { t, .. } if t < anim::SIDE_PEEK_END) {
                    head_in = head_in.max(inside(head));
                    for j in ["hips", "leftFoot", "rightFoot", "leftLowerLeg", "rightLowerLeg", "leftHand", "rightHand"] {
                        assert!(inside(at(anim::bi(j), Vec3::ZERO)) < 0.0, "{j} shows during the peek at {:?}", b.state);
                    }
                }
                if let Some((q, h)) = &prev {
                    for i in 0..p.rot.len() {
                        let d = p.rot[i].angle_between(q.rot[i]).to_degrees();
                        if d > 7.5 { eprintln!("  fast: {} {d:.1}° in {:?}", anim::BONES[i], b.state); }
                        assert!(d < if i >= 14 { 10.0 } else { 9.0 }, "{} jumped {d:.1}° in {:?}", anim::BONES[i], b.state);
                    }
                    assert!((head - *h).length() < 0.07, "head moved {:.3} m in a frame in {:?}", (head - *h).length(), b.state);
                }
                prev = Some((p, head));
                frames += 1;
                if matches!(b.state, State::Idle { .. }) && frames > 60 {
                    break;
                }
                assert!(frames < 60 * 12, "never got in: {:?} at {:?}", b.state, b.pos);
            }
            assert!(head_in > 0.12 && head_in < 0.22, "head came {head_in:.2} m in");
            assert!((b.pos.y - surfaces[0].y).abs() < 1e-3 && (wall - b.pos.x) * side > 1.0, "ended up at {:?}", b.pos);
            eprintln!("side {side}: head {head_in:.2} m in, on screen after {:.1} s", frames as f32 * dt);
        }
    }

    fn setup() -> Option<(Metrics, Vec<Region>, Vec<Surface>)> {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let m = crate::model::load(&path).ok()?;
        let rig = crate::rig::Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let regions = vec![Region { x0: 0.0, x1: 8.0, y0: 100.0, y1: 104.5 }];
        let surfaces = vec![
            Surface { id: SurfaceId::Floor(0), y: 100.0, x0: 0.0, x1: 8.0, win_x: 0.0 },
            Surface { id: SurfaceId::Window("w".into()), y: 102.0, x0: 2.0, x1: 6.0, win_x: 2.0 },
            // another window right next to it at nearly the same height
            Surface { id: SurfaceId::Window("v".into()), y: 102.1, x0: 6.0, x1: 7.5, win_x: 6.0 },
        ];
        Some((met, regions, surfaces))
    }

    /// Standing on a window she walks around on it for ten minutes and never leaves it.
    #[test]
    fn stays_on_her_window() {
        let Some((met, regions, surfaces)) = setup() else { return };
        fastrand::seed(11);
        let mut b = Brain::new(regions, Vec2::new(4.0, 103.0));
        let dt = 1.0 / 30.0;
        let mut walked = 0;
        for f in 0..(30 * 600) {
            b.update(dt, &surfaces, &met);
            if f > 120 {
                assert_eq!(b.surface, Some(SurfaceId::Window("w".into())), "left the window at frame {f}: {:?} {:?}", b.state, b.pos);
            }
            if matches!(b.state, State::Walk { .. }) {
                walked += 1;
            }
        }
        assert!(walked > 30 * 20, "she hardly walked ({walked} frames)");
    }

    fn shake(b: &mut Brain, surfaces: &[Surface], met: &Metrics, center: Vec2) {
        let dt = 1.0 / 60.0;
        for f in 0..50 {
            let x = center.x + 0.7 * ((f as f32) * 0.55).sin();
            b.cursor_moved(Vec2::new(x, center.y), None);
            b.update(dt, surfaces, met);
        }
    }

    /// Shaking the mouse makes her point at it, standing or sitting; ordinary movement doesn't.
    #[test]
    fn points_at_shaken_mouse() {
        let Some((met, regions, surfaces)) = setup() else { return };
        fastrand::seed(5);
        let dt = 1.0 / 60.0;
        let mut b = Brain::new(regions.clone(), Vec2::new(4.0, 103.0));
        for _ in 0..200 {
            b.update(dt, &surfaces, &met);
        }
        // a plain sweep across is not a shake
        for f in 0..60 {
            b.cursor_moved(Vec2::new(1.0 + f as f32 * 0.1, 103.5), None);
            b.update(dt, &surfaces, &met);
            assert!(!matches!(b.state, State::Idle { action: Action::Point, .. }), "pointed at a plain sweep");
        }
        b.state = idle_state(30.0, 30.0);
        shake(&mut b, &surfaces, &met, Vec2::new(6.5, 103.8));
        assert!(matches!(b.state, State::Idle { action: Action::Point, .. }), "standing: {:?}", b.state);
        // sitting (even lying down) she points from where she is
        b.state = State::Sit { act: SitAct::LieSide, at: 4.0, dur: 30.0, side: 1.0 };
        b.from = None;
        shake(&mut b, &surfaces, &met, Vec2::new(1.0, 104.0));
        assert!(matches!(b.state, State::Sit { act: SitAct::Point, .. }), "sitting: {:?}", b.state);
    }

    fn run_until_sitting(b: &mut Brain, surfaces: &[Surface], met: &Metrics) -> (bool, Vec<State>) {
        let dt = 1.0 / 60.0;
        let mut seen = Vec::new();
        for _ in 0..(60 * 8) {
            b.update(dt, surfaces, met);
            let st = b.state.clone();
            if seen.last().map(|s: &State| std::mem::discriminant(s) != std::mem::discriminant(&st)).unwrap_or(true) {
                seen.push(st.clone());
            }
            if matches!(b.state, State::Sit { .. }) {
                return (true, seen);
            }
        }
        (false, seen)
    }

    /// Dropped below the taskbar she climbs back up from behind it and sits on its top edge.
    #[test]
    fn climbs_back_up_from_below() {
        let Some((met, regions, surfaces)) = setup() else { return };
        let mut b = Brain::new(regions, Vec2::new(1.0, 100.0));
        for _ in 0..60 {
            b.update(1.0 / 60.0, &surfaces, &met);
        }
        b.state = State::Grabbed { part: Part::Head, t: 1.0, swing: 0.0, swing_v: 0.0, side: 1.0, start: Quat::IDENTITY, limp: Default::default() };
        // upright, held by the head with her hips well below the bottom edge
        b.release(Vec2::new(1.0, 98.6), 98.6 + met.hips_h, Quat::IDENTITY, 98.65, &surfaces);
        let mut clipped = false;
        let dt = 1.0 / 60.0;
        let mut sat = false;
        for _ in 0..(60 * 8) {
            b.update(dt, &surfaces, &met);
            clipped |= b.clip_below.is_some();
            if matches!(b.state, State::Sit { .. }) {
                sat = true;
                break;
            }
        }
        assert!(sat, "never sat: {:?}", b.state);
        assert!(clipped, "was never hidden behind the taskbar");
        assert_eq!(b.surface, Some(SurfaceId::Floor(0)));
        assert!((b.pos.y - 100.0).abs() < 1e-3);
    }

    /// Hanging upside down with a window edge between her hips (below) and feet (above): she grabs
    /// that edge and climbs up to sit on it.
    #[test]
    fn upside_down_drop_climbs_onto_edge() {
        let Some((met, regions, surfaces)) = setup() else { return };
        let mut b = Brain::new(regions, Vec2::new(4.0, 102.0));
        b.front_climb_chance = 0.0;
        for _ in 0..60 {
            b.update(1.0 / 60.0, &surfaces, &met);
        }
        b.state = State::Grabbed { part: Part::LeftLeg, t: 1.0, swing: 0.0, swing_v: 0.0, side: 1.0, start: Quat::IDENTITY, limp: Default::default() };
        let flip = Quat::from_rotation_z(std::f32::consts::PI);
        b.release(Vec2::new(4.0, 101.7 - met.hips_h), 101.7, flip, 102.5, &surfaces);
        assert!(matches!(b.state, State::Climb { behind: true, .. }), "{:?}", b.state);
        let (sat, seen) = run_until_sitting(&mut b, &surfaces, &met);
        assert!(sat, "never sat: {seen:?}");
        assert_eq!(b.surface, Some(SurfaceId::Window("w".into())));
    }

    /// From climbing to sitting her hips move smoothly (no pop at the hand-off).
    #[test]
    fn climb_to_sit_is_smooth() {
        let Some((met, regions, surfaces)) = setup() else { return };
        let mut b = Brain::new(regions, Vec2::new(1.0, 100.0));
        b.state = State::Climb { t: 0.0, surf: SurfaceId::Floor(0), off: 1.0, h0: -2.4, tilt0: Quat::IDENTITY, behind: true, front: false };
        let dt = 1.0 / 60.0;
        let mut last: Option<f32> = None;
        let mut worst = 0.0f32;
        for _ in 0..(60 * 5) {
            let (p, pl) = b.update(dt, &surfaces, &met);
            let Placement::Standing { pos, .. } = pl else { continue };
            // hips height in the world: feet origin + hips height + the pose's own hips offset
            let hy = pos.y + met.hips_h + p.hips.y;
            if let (Some(l), true) = (last, b.clip_below.is_some() || matches!(b.state, State::Sit { .. })) {
                if matches!(b.state, State::Climb { t, .. } if t > 0.6) || matches!(b.state, State::Sit { .. }) {
                    worst = worst.max((hy - l).abs());
                }
            }
            last = Some(hy);
        }
        assert!(matches!(b.state, State::Sit { .. }));
        assert!(worst < 0.03, "hips jumped {worst:.3} m in one frame");
    }

    /// Climbing up from behind the taskbar nothing of her shows below its edge, and when she switches
    /// to sitting nothing below it suddenly appears: her legs only come into view as they swing
    /// down over the front.
    #[test]
    fn nothing_shows_through_the_taskbar() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let Some((met, regions, surfaces)) = setup() else { return };
        let mut rig = crate::rig::Rig::new(&m);
        let mut b = Brain::new(regions, Vec2::new(1.0, 100.0));
        b.state = State::Climb { t: 0.0, surf: SurfaceId::Floor(0), off: 1.0, h0: -2.4, tilt0: Quat::IDENTITY, behind: true, front: false };
        let dt = 1.0 / 60.0;
        let edge = 100.0;
        let mut prev_shown = 0usize;
        let mut worst_pop = 0usize;
        let mut frames_since_sit = 0;
        rig.reset_springs();
        for _ in 0..(60 * 5) {
            let (pose, pl) = b.update(dt, &surfaces, &met);
            rig.reset_pose(&m);
            anim::apply(&m, &mut rig, &pose);
            let Placement::Standing { pos, yaw, tilt, body } = pl else { panic!() };
            rig.root = anim::place_standing(&m, pos, yaw, tilt, body, met.hips_h);
            rig.update_world(&m);
            rig.ground = b.ground();
            rig.simulate_springs(&m, dt);
            rig.skin(&m);
            // vertices drawn below the edge under the current clip
            let shown = match b.clip_below {
                Some(c) => rig.verts.iter().flatten().filter(|v| v.pos[1] < c.y - 0.01 && !c.hides(v.pos)).count(),
                None => rig.verts.iter().flatten().filter(|v| v.pos[1] < edge - 0.01).count(),
            };
            if matches!(b.state, State::Climb { .. }) {
                assert!(b.clip_below.is_some());
                assert_eq!(shown, 0, "visible below the taskbar while climbing");
            } else {
                frames_since_sit += 1;
                if frames_since_sit > 90 {
                    break;
                }
                // legs coming over the front appear gradually; nothing appears all at once
                if frames_since_sit <= 4 && shown > 0 && std::env::var_os("MEDEA_TEST_VERBOSE").is_some() {
                    let c = b.clip_below.unwrap();
                    let s: Vec<_> = rig.verts.iter().flatten().filter(|v| v.pos[1] < c.y - 0.01 && !c.hides(v.pos)).collect();
                    let f = |i: usize| s.iter().map(|v| v.pos[i]).fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b), a.1.max(b)));
                    let of: Vec<_> = rig.verts.iter().zip(&m.prims).map(|(v, p)| (m.materials[p.material].name.as_str(), v.iter().filter(|v| v.pos[1] < c.y - 0.01 && !c.hides(v.pos)).count())).filter(|x| x.1 > 0).collect();
                    eprintln!("popped: x {:?} y {:?} z {:?}; hips {:?}; {of:?}", f(0), f(1), f(2), b.pos);
                    for (v, p) in rig.verts.iter().zip(&m.prims) {
                        let mut on: std::collections::BTreeMap<&str, (usize, Vec3, Vec3)> = Default::default();
                        for (i, _) in v.iter().enumerate().filter(|(_, v)| v.pos[1] < c.y - 0.01 && !c.hides(v.pos)) {
                            let q = p.positions[i];
                            let top = (0..4).max_by(|a, b| p.weights[i][*a].total_cmp(&p.weights[i][*b])).unwrap();
                            let e = on.entry(m.nodes[p.joints[i][top] as usize].name.as_str()).or_insert((0, q, q));
                            *e = (e.0 + 1, e.1.min(q), e.2.max(q));
                        }
                        on.iter().for_each(|o| eprintln!("   as built {o:.3?}"));
                    }
                }
                // right at the hand-off nothing new may appear below the edge
                if frames_since_sit <= 4 {
                    assert!(shown < 100, "{shown} vertices appeared below the edge at the switch to sitting");
                }
                worst_pop = worst_pop.max(shown.saturating_sub(prev_shown));
                if std::env::var_os("MEDEA_TEST_VERBOSE").is_some() {
                    eprintln!("sit frame {frames_since_sit}: {shown} below the edge, clip {:?}", b.clip_below);
                }
            }
            prev_shown = shown;
        }
        let total: usize = rig.verts.iter().map(|v| v.len()).sum();
        eprintln!("most vertices appearing below the edge in one frame: {worst_pop} of {total}");
        assert!(matches!(b.state, State::Sit { .. }));
        // afterwards her legs come down over the front over several frames, not all at once
        assert!((worst_pop as f32) < total as f32 * 0.05, "{worst_pop} vertices popped into view below the edge");
    }

    // ---------- anatomy: play everything, check every frame ----------

    /// One lock's end, as seen from her head but upright: where it was, how fast it went, how far it has
    /// come since it last turned round, and which way.
    #[derive(Clone, Copy, Default)]
    struct End {
        p: Vec3,
        v: Vec3,
        turned: Vec3,
        way: Vec3,
        since: f32,
    }

    #[derive(Default)]
    struct HairRow {
        secs: f32,
        bounces: usize,
        sum: f32,
        ends: usize,
        fast: f32,
        up: f32,
    }

    impl HairRow {
        fn bounce(&self) -> f32 {
            self.bounces as f32 / self.ends.max(1) as f32 / self.secs.max(0.5)
        }
        fn size(&self) -> f32 {
            100.0 * self.sum / self.bounces.max(1) as f32
        }
    }

    #[derive(Default)]
    struct HairLog {
        ends: Vec<usize>,
        was: Vec<End>,
        by: std::collections::BTreeMap<String, HairRow>,
    }

    impl HairLog {
        fn look(&mut self, scen: &str, rig: &crate::rig::Rig, head: usize, dt: f32, jumped: bool) {
            let at = rig.pos(head);
            let now: Vec<Vec3> = self.ends.iter().map(|&i| rig.pos(i) - at).collect();
            if self.was.is_empty() || jumped {
                self.was = now.iter().map(|&p| End { p, turned: p, ..Default::default() }).collect();
                return;
            }
            let row = self.by.entry(scen.to_string()).or_default();
            row.secs += dt;
            row.ends = self.ends.len();
            let (mut speeds, mut ups) = (Vec::new(), Vec::new());
            for (e, &p) in self.was.iter_mut().zip(&now) {
                let v = (p - e.p) / dt;
                e.since += dt;
                // it has turned round once it's come 1.2 cm back: a bounce if that's within a second of
                // the last time, over more than 1.2 cm
                let gone = p - e.turned;
                if gone.length() > 0.012 {
                    if e.way.dot(gone) < -0.35 * e.way.length() * gone.length() && e.since < 1.0 {
                        row.bounces += 1;
                        row.sum += e.way.length();
                        e.since = 0.0;
                    }
                    if e.way.dot(gone) <= 0.0 || e.way == Vec3::ZERO {
                        e.since = 0.0;
                        e.way = gone;
                    } else {
                        e.way += gone;
                    }
                    e.turned = p;
                }
                speeds.push(v.length());
                ups.push(v.y);
                (e.p, e.v) = (p, v);
            }
            speeds.sort_by(f32::total_cmp);
            ups.sort_by(f32::total_cmp);
            // (the quickest tenth of her locks)
            row.fast = row.fast.max(speeds[speeds.len() * 9 / 10]);
            row.up = row.up.max(ups[ups.len() * 9 / 10]);
        }
    }

    struct Checker {
        frames: usize,
        scenarios: std::collections::BTreeSet<String>,
        body: Option<crate::anatomy::Body>,
        /// her clothes, worn through every scenario: (model, rig, the last hips position)
        dress: Option<(crate::model::Model, crate::rig::Rig, Vec3)>,
        /// frames looked at, with any cloth in any other, with cloth being smoothed out, with hair being combed
        sums: (usize, usize, usize, usize),
        /// how often cloth was stopped 0, 1, 2.. cm short of where it wanted to be
        short: [usize; 10],
        /// frames in each state, and with which two pieces of cloth in each other
        seen: std::collections::BTreeMap<String, usize>,
        locks: std::collections::BTreeMap<(String, usize), usize>,
        pairs: std::collections::BTreeMap<(String, (usize, usize)), usize>,
        /// how many frames each clothing fault lasts
        tally: std::collections::BTreeMap<(String, String), usize>,
        worst: std::collections::BTreeMap<(String, String), (f32, String)>,
        hair: Option<HairLog>,
        /// looks for her body coming through her clothes, and how much of it was seen by scenario: (frames looked
        /// at, spots before anything's done about it, spots as she's drawn, the worst and what it was)
        eye: Option<(crate::cover::check::Eye, std::collections::BTreeMap<String, (usize, usize, usize, usize, usize, String, usize, usize, String)>)>,
    }

    impl Checker {
        fn look(&mut self, scen: &str, t: f32, p: &Pose, met: &Metrics, state: &State) {
            self.frames += 1;
            if self.body.is_none() {
                self.scenarios.insert(scen.to_string());
                return;
            }
            if !self.scenarios.contains(scen) {
                self.scenarios.insert(scen.to_string());
            }
            for (what, ex, detail) in crate::anatomy::joints(p, met) {
                self.note(scen, &what, ex, format!("{detail} at {t:.2}s in {}", short(state)));
            }
            // up to a centimetre beyond the soft allowance is cloth brushing cloth
            let Some(body) = &self.body else { return };
            for (what, cm) in body.collisions(p, met).into_iter().filter(|(_, cm)| *cm > 1.0) {
                self.note(scen, &what, cm * 10.0, format!("{cm:.1} cm deep at {t:.2}s in {}", short(state)));
            }
        }
        /// Dress her as the desktop does, and look for cloth going through itself or crumpling.
        fn wear(&mut self, scen: &str, t: f32, dt: f32, p: &Pose, pl: Placement, met: &Metrics, b: &mut Brain) {
            let Some((m, rig, last)) = &mut self.dress else { return };
            rig.reset_pose(m);
            anim::apply(m, rig, p);
            rig.root = match pl {
                Placement::Standing { pos, yaw, tilt, body } => anim::place_standing(m, pos, yaw, tilt, body, met.hips_h),
                Placement::Hanging { part, cursor, swing, flip, side, start } => anim::place_hanging(m, rig, part, cursor, swing, flip, side, start).0,
            };
            rig.update_world(m);
            let hips = rig.pos(m.humanoid["hips"]);
            let jumped = b.teleported || (hips - *last).length() > 1.5 || (t == 0.0 && !scen.is_empty() && std::env::var_os("QUICK").is_none_or(|_| scen.ends_with("s)")));
            if jumped {
                rig.reset_springs();
                b.teleported = false;
            }
            rig.carry_springs(hips - *last, if b.is_grabbed() { 0.3 } else { 0.6 }, dt);
            *last = hips;
            rig.ground = b.ground();
            rig.simulate_springs(m, dt);
            if let Some(h) = &mut self.hair {
                h.look(scen, rig, m.humanoid["head"], dt, jumped);
                return;
            }
            if let Some((eye, log)) = &mut self.eye {
                // (the knight has five times as many points as the others)
                let every = if m.prims.iter().map(|p| p.positions.len()).sum::<usize>() > 250_000 { 72 } else { 24 };
                if self.frames % every == 0 && !b.is_hidden() {
                    let (raw, seen, eaten, what) = eye.look(m, rig, b.clip_below);
                    let l = log.entry(scen.to_string()).or_default();
                    (l.0, l.1, l.2, l.3) = (l.0 + 1, l.1 + raw, l.2 + seen, l.3 + eaten);
                    let (tight, which) = eye.squeezed(m, rig);
                    l.6 += tight;
                    if tight >= l.7 {
                        (l.7, l.8) = (tight, format!("{which} at {t:.2}s"));
                    }
                    if seen >= l.4 {
                        (l.4, l.5) = (seen, format!("{what} at {t:.2}s in {}", short(&b.state)));
                    }
                }
                return;
            }
            if self.frames % 3 != 0 {
                return;
            }
            if let (Some(c), Some(h), false) = (&rig.cloth, &rig.hair, b.is_hidden()) {
                let (x, iron) = c.stats();
                let locks = h.combed();
                let q = &mut self.sums;
                q.0 += 1;
                q.1 += (!x.is_empty()) as usize;
                let st = short(&b.state);
                let st = st.split(|c: char| c == '{' || c == '(').next().unwrap_or("").trim().to_string() + if let State::Idle { action: Action::Move(_), .. } = &b.state { " " } else { "" } + if let State::Sit { act, .. } = &b.state { match act { SitAct::LieBelly => " belly", SitAct::LieSide => " side", SitAct::Cross => " cross", SitAct::Move(v) => v.name().trim_start_matches("sit"), _ => "" } } else if let State::Idle { action: Action::Move(v), action_t, action_dur, .. } = &b.state { if action_t < action_dur { v.name() } else { "(after)" } } else { "" };
                *self.seen.entry(st.clone()).or_default() += 1;
                for &l in &locks {
                    *self.locks.entry((st.clone(), l)).or_default() += 1;
                }
                for p in x {
                    *self.pairs.entry((st.clone(), p)).or_default() += 1;
                }
                q.2 += (iron > 0) as usize;
                q.3 += (!locks.is_empty()) as usize;
                self.short[((c.short * 100.0) as usize).min(9)] += 1;
            }
            let (through, creased, what) = match (&rig.cloth, &m.cloth) {
                (Some(c), Some(d)) => c.faults(d),
                _ => return,
            };
            if b.is_hidden() {
                return;
            }
            let state = short(&b.state);
            if through > 0 {
                *self.tally.entry((scen.to_string(), "cloth through cloth".into())).or_default() += 1;
                self.note(scen, "cloth through cloth", through as f32, format!("{through} places, {what} at {t:.2}s in {state}"));
            }
            if creased > 0 {
                *self.tally.entry((scen.to_string(), "crumpled".into())).or_default() += 1;
                self.note(scen, "crumpled", creased as f32, format!("{creased} places, {what} at {t:.2}s in {state}"));
            }
        }
        fn note(&mut self, scen: &str, what: &str, sev: f32, detail: String) {
            let e = self.worst.entry((scen.to_string(), what.to_string())).or_insert((0.0, String::new()));
            if sev > e.0 {
                *e = (sev, detail);
            }
        }
    }

    fn short(s: &State) -> String {
        let d = format!("{s:?}");
        d.chars().take(60).collect()
    }

    /// Run `frames` frames, calling `drive` each frame (cursor, grabs...), checking every pose.
    fn play(c: &mut Checker, scen: &str, b: &mut Brain, surfaces: &[Surface], met: &Metrics, secs: f32, mut drive: impl FnMut(&mut Brain, f32)) {
        let dt = 1.0 / 60.0;
        let n = (secs / dt) as usize;
        // (SCENES="held,then grab": only those, for a quick look)
        if std::env::var("SCENES").is_ok_and(|w| !w.split(',').any(|w| scen.contains(w))) {
            return;
        }
        for i in 0..n {
            let t = i as f32 * dt;
            drive(b, t);
            let (p, pl) = b.update(dt, surfaces, met);
            c.look(scen, t, &p, met, &b.state);
            c.wear(scen, t, dt, &p, pl, met, b);
        }
    }

    fn fresh(regions: &[Region], surfaces: &[Surface], met: &Metrics, on_window: bool) -> Brain {
        let mut b = Brain::new(regions.to_vec(), Vec2::new(4.0, if on_window { 103.0 } else { 100.5 }));
        for _ in 0..90 {
            b.update(1.0 / 60.0, surfaces, met);
        }
        b
    }

    #[test]
    fn anatomy_every_animation() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let Some((met, _, _)) = setup() else { return };
        let body = crate::anatomy::Body::new(&m, &met);
        eprintln!("capsules: {}; skirt {}, robe {}", body.describe(), met.skirt, met.robe);
        let mut c = Checker { frames: 0, scenarios: Default::default(), body: Some(body), dress: None, tally: Default::default(), sums: Default::default(), short: [0; 10], seen: Default::default(), pairs: Default::default(), locks: Default::default(), worst: Default::default(), hair: None, eye: None };
        play_everything(&mut c, &[1, 2, 3, 4, 5]);
        let mut list: Vec<_> = c.worst.iter().collect();
        list.sort_by(|a, b| b.1 .0.partial_cmp(&a.1 .0).unwrap());
        eprintln!("\nchecked {} frames ({:.0} minutes of animation) in {} scenarios", c.frames, c.frames as f32 / 3600.0, c.scenarios.len());
        eprintln!("{} problems:", list.len());
        for ((scen, what), (sev, detail)) in &list {
            eprintln!("  [{sev:6.1}] {scen}: {what} — {detail}");
        }
        assert!(list.is_empty(), "{} anatomy problems (see the list above)", list.len());
    }

    /// A braid stays out of the hair it hangs from, and the pieces of a sleeve out of one another, whatever she does.
    #[test]
    fn pieces_keep_apart() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let mut first = crate::rig::Rig::new(&m);
        let Some(eye) = crate::cover::check::Apart::new(&m, &mut first) else { return };
        let Some((met, regions, surfaces)) = setup() else { return };
        let moves = ["idle", "sit", "sit-cross", "doze", "bow", "think", "cheer", "shake", "wave", "crossbody", "triceps", "lie-side", "lie-belly", "walk", "run", "stretch", "hold head", "hold leg", "hold arm", "hold left arm", "hold body"];
        let rows = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|sc| {
            for part in 0..4 {
                let (m, eye, met, regions, surfaces, rows) = (&m, &eye, &met, &regions, &surfaces, &rows);
                sc.spawn(move || {
                    for (i, w) in moves.iter().enumerate().filter(|(i, _)| i % 4 == part) {
                        let mut rig = crate::rig::Rig::new(m);
                        let mut b = fresh(regions, surfaces, met, true);
                        let start = Vec2::new(4.0, 103.0);
                        let held = w.strip_prefix("hold ");
                        if let Some(p) = held {
                            b.grab(match p { "leg" => Part::LeftLeg, "arm" => Part::RightArm, "left arm" => Part::LeftArm, "head" => Part::Head, _ => Part::Body }, start, 4.0, b.clock);
                        } else {
                            b.stage(w, 4.0, surfaces);
                        }
                        let (dt, mut last, mut sum, mut n) = (1.0 / 60.0, Vec3::ZERO, [0.0f32; 4], 0.0);
                        for k in 0..240 {
                            let t = k as f32 * dt;
                            if held.is_some() {
                                b.cursor_moved(start + Vec2::new(1.5 * (t * 3.0).sin(), 0.6 * t), Some(b.clock));
                            }
                            let (p, pl) = b.update(dt, surfaces, met);
                            rig.reset_pose(m);
                            anim::apply(m, &mut rig, &p);
                            rig.root = match pl {
                                Placement::Standing { pos, yaw, tilt, body } => anim::place_standing(m, pos, yaw, tilt, body, met.hips_h),
                                Placement::Hanging { part, cursor, swing, flip, side, start } => anim::place_hanging(m, &mut rig, part, cursor, swing, flip, side, start).0,
                            };
                            rig.update_world(m);
                            let hips = rig.pos(m.humanoid["hips"]);
                            if k == 0 {
                                rig.reset_springs();
                            } else {
                                rig.carry_springs(hips - last, if b.is_grabbed() { 0.3 } else { 0.6 }, dt);
                            }
                            last = hips;
                            rig.ground = b.ground();
                            rig.simulate_springs(m, dt);
                            if k >= 60 && k % 20 == 0 {
                                rig.skin(m);
                                let l = eye.look(&rig);
                                (0..4).for_each(|i| sum[i] += l[i]);
                                n += 1.0;
                            }
                        }
                        rows.lock().unwrap().push((i, *w, sum.map(|x| x / n)));
                    }
                });
            }
        });
        let mut rows = rows.into_inner().unwrap();
        rows.sort_by_key(|r| r.0);
        let all: [f32; 4] = std::array::from_fn(|i| rows.iter().map(|r| r.2[i]).sum::<f32>() / rows.len() as f32);
        for (_, w, l) in &rows {
            eprintln!("{w:14} braid through hair {:6.1} cm2, frill through frill {:6.1}, long cloth through brown {:6.1}, through blue {:6.1}", l[0], l[1], l[2], l[3]);
        }
        eprintln!("{:14} braid through hair {:6.1} cm2, frill through frill {:6.1}, long cloth through brown {:6.1}, through blue {:6.1}", "on average", all[0], all[1], all[2], all[3]);
        assert!(all[0] < 12.0, "her braid goes through her hair: {:.1} cm2", all[0]);
        assert!(all[1] < 8.0 && all[2] < 4.0 && all[3] < 3.0, "the pieces of her sleeve go through one another: {all:.1?} cm2");
    }

    /// Her hair in everything she does: how fast and how far the ends swing against her head, and how often
    /// they swing back again (a bounce) once she's moved.
    #[test]
    fn hair_in_every_animation() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let mut rig = crate::rig::Rig::new(&m);
        rig.cloth = None;
        // (hair that hangs: what stands on end goes wherever her head does)
        let ends: Vec<usize> = (0..m.nodes.len()).filter(|&i| m.nodes[i].children.is_empty() && m.nodes[i].name.ends_with("_end") && !m.nodes[i].name.starts_with("Ear") && !m.nodes[i].name.starts_with("Spike") && !m.nodes[i].name.starts_with("Tail")).collect();
        let mut c = Checker { frames: 0, scenarios: Default::default(), body: None, dress: Some((m, rig, Vec3::ZERO)), tally: Default::default(), sums: Default::default(), short: [0; 10], seen: Default::default(), pairs: Default::default(), locks: Default::default(), worst: Default::default(), hair: Some(HairLog { ends, ..Default::default() }), eye: None };
        if std::env::var_os("QUICK").is_some() {
            let Some((met, regions, surfaces)) = setup() else { return };
            for w in ["idle", "sit", "sit-swing", "sit-cross", "sit-lean", "sit-hug", "doze", "bow", "yawn", "crouch", "cheer", "shake", "lie-side", "lie-belly", "walk", "run", "stretch"] {
                fastrand::seed(3);
                let mut b = fresh(&regions, &surfaces, &met, true);
                b.stage(w, 4.0, &surfaces);
                if w == "idle" { b.state = State::Idle { t: 0.0, dur: 60.0, action: Action::None, action_t: -100.0, action_dur: 0.0, side: 1.0 }; }
                play(&mut c, &format!("{w} (first 2 s)"), &mut b, &surfaces, &met, 2.0, |_, _| {});
                play(&mut c, w, &mut b, &surfaces, &met, 6.0, |_, _| {});
            }
        } else {
            play_everything(&mut c, &[1]);
        }
        let log = c.hair.unwrap();
        let mut rows: Vec<_> = log.by.iter().collect();
        rows.sort_by(|a, b| b.1.bounce().total_cmp(&a.1.bounce()));
        eprintln!("{:46} {:>9} {:>9} {:>9} {:>9}", "", "bounces/s", "size cm", "fast m/s", "up m/s");
        for (k, r) in &rows {
            eprintln!("{k:46} {:9.2} {:9.1} {:9.2} {:9.2}", r.bounce(), r.size(), r.fast, r.up);
        }
        // (how much swinging back and forth there is, cm a second. Held, thrown, falling or running off, her
        // hair flies about as it should)
        for (k, r) in &rows {
            let much = r.bounce() * r.size();
            let tossed = ["held", "grab", "hid", "com", "climb"].iter().any(|w| k.contains(w));
            let most = if tossed { continue } else if k.starts_with("sitting") && !k.contains("then") { 3.5 } else { 10.0 };
            assert!(much < most, "her hair bounces: {k}, {much:.1} cm/s");
        }
    }

    /// Whatever she does, her loose clothes never go through themselves, and never lie in a heap.
    #[test]
    fn clothes_in_every_animation() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        if m.cloth.is_none() {
            return;
        }
        let rig = crate::rig::Rig::new(&m);
        let sewn = rig.cloth.as_ref().unwrap().sewn_crossings();
        eprintln!("crossed as sewn: {} places {:?}", sewn.len(), sewn.iter().collect::<std::collections::BTreeSet<_>>());
        let mut c = Checker { frames: 0, scenarios: Default::default(), body: None, dress: Some((m, rig, Vec3::ZERO)), tally: Default::default(), sums: Default::default(), short: [0; 10], seen: Default::default(), pairs: Default::default(), locks: Default::default(), worst: Default::default(), hair: None, eye: None };
        play_everything(&mut c, &[1]);
        eprintln!("\nwore her clothes for {} frames in {} scenarios", c.frames, c.scenarios.len());
        let q = c.sums;
        let pc = |n: usize| 100.0 * n as f32 / q.0.max(1) as f32;
        eprintln!("cloth in other cloth {:.2}% of the time, smoothed out {:.2}%, hair combed {:.2}%", pc(q.1), pc(q.2), pc(q.3));
        for (st, n) in &c.seen {
            let of: Vec<String> = c.pairs.iter().filter(|(k, _)| k.0 == *st).map(|(k, v)| format!("{:?} {:.0}%", k.1, 100.0 * *v as f32 / *n as f32)).collect();
            eprintln!("cloth in {st} ({n}): {}", of.join(", "));
            let mut l: Vec<(usize, usize)> = c.locks.iter().filter(|(k, _)| k.0 == *st).map(|(k, v)| (*v, k.1)).collect();
            l.sort_unstable_by(|a, b| b.cmp(a));
            eprintln!("hair in {st}: {:.2} locks drawn back at a time; {}", l.iter().map(|l| l.0).sum::<usize>() as f32 / *n as f32, l.iter().take(6).map(|(v, k)| format!("{k}: {:.0}%", 100.0 * *v as f32 / *n as f32)).collect::<Vec<_>>().join(", "));
        }
        eprintln!("cloth in contact: stopped short by 0, 1, 2.. cm in {:?} % of frames", c.short.map(|n| (pc(n) * 10.0).round() / 10.0));
        crate::contact::COST.with(|c| {
            let c = c.borrow();
            let n = c.0.max(1) as f32;
            eprintln!("cloth in contact: {:.3} ms a frame, {:.1} rounds and {:.2} searches a move, {:.0} pairs", c.3 / q.0.max(1) as f32 / 3.0, c.1 as f32 / n, c.2 as f32 / n, c.4 as f32 / n);
        });
        for ((scen, what), (_, detail)) in &c.worst {
            eprintln!("  {scen}: {what} in {} frames, worst {detail}", c.tally[&(scen.clone(), what.clone())]);
        }
        let n: usize = c.tally.values().sum();
        assert!(n == 0, "{n} frames with cloth through itself or crumpled");
        // separate pieces of clothing (a banner over a skirt) may only pass through one another for a moment,
        // when she's swung about
        let of = |st: &str| c.pairs.iter().filter(|(k, _)| k.0 == st).map(|(_, v)| *v).sum::<usize>() as f32 / c.seen.get(st).copied().unwrap_or(1) as f32;
        // (cross-legged, the top corner of the banner rests in the edge of the skirt beside it, under the belt:
        // how much of that there is only depends on how long she happens to sit that way, so it's counted apart)
        let crossed = |k: &str| k == "Sit cross";
        let (sat, touching) = (c.seen.get("Sit cross").copied().unwrap_or(0), c.pairs.iter().filter(|(k, _)| crossed(&k.0)).map(|(_, v)| *v).sum::<usize>());
        let rest = 100.0 * q.1.saturating_sub(touching) as f32 / (q.0 - sat).max(1) as f32;
        eprintln!("cloth in other cloth, not counting cross-legged: {rest:.1}%");
        for v in MOVES {
            let k = format!("Idle {}", v.name());
            assert!(of(&k) < 0.04, "{k}: clothes in one another {:.0}% of the time", 100.0 * of(&k));
        }
        assert!(rest < 10.0 && of("Idle") < 0.04 && of("Walk") < 0.02 && of("Run") < 0.25, "pieces of clothing in one another {rest:.1}% of the time");
    }

    /// Whatever she does, her body stays inside her clothes.
    #[test]
    fn clothes_stay_over_her() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let rig = crate::rig::Rig::new(&m);
        let knight = m.node("Sword").is_some();
        let eye = crate::cover::check::Eye::new(&m);
        let mut c = Checker { frames: 0, scenarios: Default::default(), body: None, dress: Some((m, rig, Vec3::ZERO)), tally: Default::default(), sums: Default::default(), short: [0; 10], seen: Default::default(), pairs: Default::default(), locks: Default::default(), worst: Default::default(), hair: None, eye: Some((eye, Default::default())) };
        if std::env::var_os("QUICK").is_some() {
            let Some((met, regions, surfaces)) = setup() else { return };
            for w in ["idle", "sit", "sit-swing", "sit-cross", "sit-lean", "sit-hug", "doze", "bow", "crouch", "cheer", "shake", "lie-side", "lie-belly", "walk", "run", "stretch", "hold leg", "hold arm", "hold body"] {
                fastrand::seed(3);
                let mut b = fresh(&regions, &surfaces, &met, true);
                if let Some(p) = w.strip_prefix("hold ") {
                    let start = Vec2::new(4.0, 103.0);
                    b.grab(match p { "leg" => Part::LeftLeg, "arm" => Part::RightArm, _ => Part::Body }, start, 4.0, b.clock);
                    play(&mut c, w, &mut b, &surfaces, &met, 3.0, |b, t| b.cursor_moved(start + Vec2::new(1.5 * (t * 3.0).sin(), 0.6 * t), Some(b.clock)));
                    continue;
                }
                b.stage(w, 4.0, &surfaces);
                play(&mut c, w, &mut b, &surfaces, &met, 5.0, |_, _| {});
            }
        } else {
            play_everything(&mut c, &[1]);
        }
        let log = c.eye.unwrap().1;
        let (n, raw, seen, eaten) = log.values().fold((0, 0, 0, 0), |a, l| (a.0 + l.0, a.1 + l.1, a.2 + l.2, a.3 + l.3));
        let mut rows: Vec<_> = log.iter().collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.1.4));
        for (k, l) in rows.iter().take(30) {
            eprintln!("{k:46} {:6.1} -> {:6.1} spots (cloth through her {:6.1}), at most {:4}: {}", l.1 as f32 / l.0 as f32, l.2 as f32 / l.0 as f32, l.3 as f32 / l.0 as f32, l.4, l.5);
        }
        eprintln!("through her clothes: {:.2} spots of 5 mm in the cloth, {:.2} seen, {:.2} the other way round, on average of {n} frames", raw as f32 / n as f32, seen as f32 / n as f32, eaten as f32 / n as f32);
        let worst = rows.first().map_or(0, |r| r.1.4);
        let tight = rows.iter().map(|r| r.1.6).sum::<usize>() as f32 / n as f32;
        rows.sort_by_key(|r| std::cmp::Reverse(r.1.7));
        for (k, l) in rows.iter().take(12) {
            eprintln!("tight {k:40} {:6.1} spots, at most {:4}: {}", l.6 as f32 / l.0 as f32, l.7, l.8);
        }
        eprintln!("through tight clothes: {tight:.2} spots");
        // (a few square centimetres at a time is what's left when she's swung about or crosses her legs; the
        // knight's plates slide over one another as they should)
        let seen = seen as f32 / n as f32;
        assert!(seen < 60.0, "she comes through her clothes: {seen:.1} spots on average, at most {worst}");
        assert!(knight || tight < 30.0, "what's under her tight clothes comes through: {tight:.1} spots");
    }

    /// Held and swung about, nothing about her stops dead: not the swing, not her limbs, and her clothes don't jump.
    #[test]
    fn swung_about_with_weight() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let Some((met, regions, surfaces)) = setup() else { return };
        let hems: Vec<usize> = (0..m.nodes.len()).filter(|&i| m.nodes[i].children.is_empty() && m.cloth.as_ref().is_some_and(|c| c.moves(i))).collect();
        let bones = ["leftUpperLeg", "rightUpperLeg", "leftUpperArm", "rightUpperArm"];
        let mut all = 0;
        for part in [Part::Head, Part::RightArm, Part::LeftLeg, Part::Body] {
            for (name, far, quick) in [("slow", 1.5f32, 3.0f32), ("quick", 0.5, 8.0)] {
                fastrand::seed(3);
                let mut b = fresh(&regions, &surfaces, &met, true);
                let mut rig = crate::rig::Rig::new(&m);
                let start = Vec2::new(4.0, 103.0);
                b.grab(part, start, 4.0, b.clock);
                let dt = 1.0 / 60.0;
                let (mut last, mut sw, mut swv, mut stuck) = (Vec3::ZERO, 0.0f32, 0.0f32, 0);
                let (mut jolt, mut limb, mut hem) = (0.0f32, 0.0f32, 0.0f32);
                let (mut jumps, mut ironed) = (0, 0);
                let mut was: Vec<(Quat, Vec3)> = Vec::new();
                let mut cloth: Vec<(Vec3, Vec3)> = Vec::new();
                let mut path: Vec<Vec<Vec3>> = Vec::new();
                for k in 0..420 {
                    let t = k as f32 * dt;
                    // (an even hand: a third of the way across, to and fro, then still)
                    let to = if t < 3.6 { far * (t.min(3.6) * quick).sin() } else { far * (3.6 * quick).sin() };
                    b.cursor_moved(start + Vec2::new(to, 0.0), Some(b.clock));
                    let (pose, pl) = b.update(dt, &surfaces, &met);
                    let Placement::Hanging { part, cursor, swing, flip, side, start } = pl else { panic!("let go") };
                    rig.reset_pose(&m);
                    anim::apply(&m, &mut rig, &pose);
                    rig.root = anim::place_hanging(&m, &mut rig, part, cursor, swing, flip, side, start).0;
                    rig.update_world(&m);
                    let hips = rig.pos(m.humanoid["hips"]);
                    if k == 0 { rig.reset_springs(); last = hips; }
                    rig.carry_springs(hips - last, 0.6, dt);
                    last = hips;
                    rig.ground = None;
                    rig.simulate_springs(&m, dt);
                    let v = (swing - sw) / dt;
                    let rots: Vec<Quat> = bones.iter().map(|n| pose.rot[anim::BONES.iter().position(|b| b == n).unwrap()]).collect();
                    let turn = |a: Quat, b: Quat| (b * a.inverse()).to_scaled_axis() / dt;
                    let now: Vec<(Quat, Vec3)> = rots.iter().enumerate().map(|(i, q)| (*q, was.get(i).map_or(Vec3::ZERO, |w| turn(w.0, if q.dot(w.0) < 0.0 { -*q } else { *q })))).collect();
                    let belt = rig.world[m.humanoid["hips"]].inverse();
                    let h: Vec<Vec3> = hems.iter().map(|&i| belt.transform_point3(rig.pos(i))).collect();
                    let hv: Vec<(Vec3, Vec3)> = h.iter().enumerate().map(|(i, p)| (*p, cloth.get(i).map_or(Vec3::ZERO, |c| (*p - c.0) / dt))).collect();
                    if t > 1.2 {
                        stuck += (swing.abs() > 1.399) as usize;
                        jolt = jolt.max((v - swv).abs().to_degrees());
                        for (a, b) in now.iter().zip(&was) { limb = limb.max((a.1 - b.1).length().to_degrees()); }
                        for (a, b) in hv.iter().zip(&cloth) {
                            let j = (a.1 - b.1).length();
                            hem = hem.max(j);
                            jumps += (j > 6.0) as usize;
                        }
                    }
                    ironed += rig.cloth.as_ref().is_some_and(|c| c.stats().1 > 0) as usize;
                    (sw, swv, was, cloth) = (swing, v, now, hv);
                    path.push(h);
                }
                // when does the cloth stay within 3 cm of where it ends up, after the hand has stopped?
                let end: Vec<Vec3> = (0..hems.len()).map(|i| path[390..].iter().map(|p| p[i]).sum::<Vec3>() / 30.0).collect();
                let off = |p: &Vec<Vec3>| p.iter().zip(&end).map(|(a, b)| (*a - *b).length()).sum::<f32>() / hems.len().max(1) as f32;
                let calm = (216..390).rev().take_while(|&k| off(&path[k]) < 0.03).last().unwrap_or(390) - 216;
                eprintln!("{part:?} {name:5}: stuck at the end {stuck:3} frames; a jolt of {jolt:5.0} deg/s in the swing, {limb:5.0} in her limbs, {hem:5.2} m/s in the hems; {jumps:3} jumps, smoothed {ironed:3} frames; clothes settled after {:.2} s", calm as f32 * dt);
                assert!(stuck == 0 && jolt < 75.0, "{part:?} {name}: her swing stops dead ({jolt:.0} deg/s at once)");
                assert!(limb < 45.0, "{part:?} {name}: her limbs jerk ({limb:.0} deg/s at once)");
                all += jumps;
            }
        }
        // (now and then a fold comes undone all at once: that's what's left)
        assert!(all < 45, "her clothes jump {all} times");
    }

    /// Moving about never makes her hair or clothes shake, on a real screen with its uneven frames: the
    /// tips may swing, but they don't jump to and fro from one frame to the next.
    #[test]
    fn nothing_shakes_when_she_moves() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let Some((met, _, _)) = setup() else { return };
        let tips: Vec<usize> = (0..m.nodes.len()).filter(|&i| m.nodes[i].children.is_empty() && m.nodes[i].name.ends_with("_end") && !m.nodes[i].name.starts_with("Ear")).collect();
        let hems: Vec<usize> = (0..m.nodes.len()).filter(|&i| m.nodes[i].children.is_empty() && m.cloth.as_ref().is_some_and(|c| c.moves(i))).collect();
        let mut worst = 0.0f32;
        for (frames, base) in [("even 60", 60.0f32), ("uneven 60", 60.0), ("uneven 75", 75.0), ("uneven 144", 144.0), ("uneven 165", 165.0), ("uneven 240", 240.0), ("uneven 40", 40.0)] {
            for what in ["walking", "running", "turning", "dragged", "still"] {
                fastrand::seed(11);
                let mut rig = crate::rig::Rig::new(&m);
                let (mut last, mut t, mut phase) = (Vec3::ZERO, 0.0f32, 0.0f32);
                let mut was: Vec<(Vec3, Vec3, Vec3)> = Vec::new();
                let (mut shake, mut n, mut cloth, mut nc) = (0.0f64, 0usize, 0.0f64, 0usize);
                let mut mouse = 0.0f32;
                for k in 0..(6.0 * base) as usize {
                    // frame times as a screen gives them: a little early, a little late, sometimes one missed
                    let dt = if frames.starts_with("even") { 1.0 / base } else { (1.0 + (fastrand::f32() - 0.5) * 0.3) * if fastrand::u8(0..40) == 0 { 2.0 } else { 1.0 } / base };
                    t += dt;
                    let go = (t - 0.8).max(0.0);
                    let (mut x, mut yaw, mut pose) = (0.0, 0.0, anim::idle(t, (0.0, 0.0)));
                    match what {
                        "walking" | "running" => {
                            let v = if what == "walking" { crate::gait::pace(&met) } else { 2.6 };
                            phase += dt * v * 5.0;
                            x = go * v;
                            yaw = 80.0;
                            pose = crate::gait::steady(phase / std::f32::consts::TAU, t, (0.0, 0.0), &met, what == "running");
                        }
                        "turning" => yaw = 85.0 * (go * 2.0).sin(),
                        "dragged" => {
                            // the pointer reports now and then, not with every frame
                            if fastrand::u8(0..3) != 0 {
                                mouse = 0.6 * (go * 4.0).sin();
                            }
                            x = mouse;
                        }
                        _ => {}
                    }
                    rig.reset_pose(&m);
                    anim::apply(&m, &mut rig, &pose);
                    rig.root = anim::place_standing(&m, Vec3::new(x, 0.0, 0.0), yaw, Quat::IDENTITY, Quat::IDENTITY, met.hips_h);
                    rig.update_world(&m);
                    let hips = rig.pos(m.humanoid["hips"]);
                    if k == 0 {
                        rig.reset_springs();
                        last = hips;
                    }
                    rig.carry_springs(hips - last, if what == "dragged" { 0.3 } else { 0.6 }, dt);
                    last = hips;
                    rig.simulate_springs(&m, dt);
                    // speeds as seen from her head (hair) and hips (clothes)
                    let (head, belt) = (rig.world[m.humanoid["head"]].inverse(), rig.world[m.humanoid["hips"]].inverse());
                    let now: Vec<Vec3> = tips.iter().map(|&i| head.transform_point3(rig.pos(i))).chain(hems.iter().map(|&i| belt.transform_point3(rig.pos(i)))).collect();
                    if was.is_empty() {
                        was = now.iter().map(|p| (*p, Vec3::ZERO, Vec3::ZERO)).collect();
                    }
                    for (i, (p, w)) in now.iter().zip(&mut was).enumerate() {
                        let v = (*p - w.0) / dt;
                        let dv = v - w.1;
                        if t > 1.5 {
                            let s = if dv.dot(w.2) < 0.0 { (dv.length() * w.2.length()).sqrt() as f64 } else { 0.0 };
                            if i < tips.len() {
                                (shake, n) = (shake + s, n + 1);
                            } else {
                                (cloth, nc) = (cloth + s, nc + 1);
                            }
                        }
                        *w = (*p, v, dv);
                    }
                }
                let (h, c) = ((shake / n.max(1) as f64) as f32, (cloth / nc.max(1) as f64) as f32);
                eprintln!("shake: {frames:10} {what:8} hair {h:.3} m/s, clothes {c:.3} m/s");
                worst = worst.max(h).max(c);
            }
        }
        assert!(worst < 0.1, "it shakes: {worst} m/s");
    }

    /// The same with everything she does by herself, and when she's picked up and swung about.
    #[test]
    fn nothing_shakes_in_play() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let Some((met, regions, surfaces)) = setup() else { return };
        let tips: Vec<usize> = (0..m.nodes.len()).filter(|&i| m.nodes[i].children.is_empty() && m.nodes[i].name.ends_with("_end") && !m.nodes[i].name.starts_with("Ear")).collect();
        let mut worst = 0.0f32;
        for held in [None, Some(Part::Head), Some(Part::LeftLeg), Some(Part::Body)] {
            fastrand::seed(5);
            let mut rig = crate::rig::Rig::new(&m);
            let mut b = Brain::new(regions.clone(), Vec2::new(4.0, 103.0));
            let (mut last, mut t, mut hand) = (Vec3::ZERO, 0.0f32, Vec2::ZERO);
            let mut rot = Quat::IDENTITY;
            let mut was: Vec<(Vec3, Vec3, Vec3)> = Vec::new();
            let mut by: std::collections::BTreeMap<String, (f64, usize)> = Default::default();
            for k in 0..60 * 60 {
                let dt = (1.0 + (fastrand::f32() - 0.5) * 0.3) * if fastrand::u8(0..40) == 0 { 2.0 } else { 1.0 } / 60.0;
                t += dt;
                if let Some(part) = held {
                    let start = Vec2::new(4.0, 103.0);
                    if t > 3.0 && t < 8.0 && !b.is_grabbed() {
                        b.grab(part, start, 4.0, b.clock);
                    }
                    if b.is_grabbed() {
                        if fastrand::u8(0..3) != 0 {
                            hand = Vec2::new(1.0 * (t * 3.0).sin(), 0.3);
                        }
                        b.cursor_moved(start + hand, Some(b.clock));
                        if t > 8.0 {
                            let hips = rig.pos(m.humanoid["hips"]);
                            let feet = ["leftFoot", "rightFoot"].iter().map(|f| rig.pos(m.humanoid[*f]).y).fold(f32::MIN, f32::max);
                            b.release(Vec2::new(hips.x, hips.y - met.hips_h), hips.y, rot, feet, &surfaces);
                        }
                    }
                }
                let (p, pl) = b.update(dt, &surfaces, &met);
                rig.reset_pose(&m);
                anim::apply(&m, &mut rig, &p);
                rig.root = match pl {
                    Placement::Standing { pos, yaw, tilt, body } => anim::place_standing(&m, pos, yaw, tilt, body, met.hips_h),
                    Placement::Hanging { part, cursor, swing, flip, side, start } => {
                        let (root, r) = anim::place_hanging(&m, &mut rig, part, cursor, swing, flip, side, start);
                        rot = r;
                        root
                    }
                };
                rig.update_world(&m);
                let hips = rig.pos(m.humanoid["hips"]);
                let jump = b.teleported || k == 0;
                if jump {
                    rig.reset_springs();
                    b.teleported = false;
                    was.clear();
                }
                rig.carry_springs(if jump { Vec3::ZERO } else { hips - last }, if b.is_grabbed() { 0.3 } else { 0.6 }, dt);
                last = hips;
                rig.ground = b.ground();
                rig.simulate_springs(&m, dt);
                let head = rig.world[m.humanoid["head"]].inverse();
                let now: Vec<Vec3> = tips.iter().map(|&i| head.transform_point3(rig.pos(i))).collect();
                if was.is_empty() {
                    was = now.iter().map(|p| (*p, Vec3::ZERO, Vec3::ZERO)).collect();
                }
                let what = short(&b.state).split(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
                let e = by.entry(what).or_default();
                for (p, w) in now.iter().zip(&mut was) {
                    let v = (*p - w.0) / dt;
                    let dv = v - w.1;
                    e.0 += if dv.dot(w.2) < 0.0 { (dv.length() * w.2.length()).sqrt() as f64 } else { 0.0 };
                    e.1 += 1;
                    *w = (*p, v, dv);
                }
            }
            for (what, (s, n)) in by {
                let s = (s / n as f64) as f32;
                eprintln!("in play: held by {held:?}, {what:10} hair shakes {s:.3} m/s over {:.1} s", n as f32 / tips.len() as f32 / 60.0);
                worst = worst.max(s);
            }
        }
        assert!(worst < 0.15, "it shakes: {worst} m/s");
    }

    /// After everything she gets up to (dropping in, turning, walking, being swung about), her hair falls
    /// back into place within a couple of seconds, on fast computers and slow ones.
    #[test]
    fn hair_falls_back_into_place() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        if crate::rig::Rig::new(&m).hair.is_none() {
            return; // (nothing on this one's head hangs)
        }
        let Some((met, regions, surfaces)) = setup() else { return };
        let mut bad = 0;
        for fps in [60.0f32, 30.0, 10.0] {
            for held in [None, Some(Part::Head), Some(Part::LeftLeg), Some(Part::RightArm), Some(Part::Body)] {
                fastrand::seed(3);
                let mut rig = crate::rig::Rig::new(&m);
                let mut b = Brain::new(regions.clone(), Vec2::new(4.0, 103.0));
                let (mut last, mut calm, mut worst, mut line) = (Vec3::ZERO, 0.0f32, 0.0f32, String::new());
                let mut out: Vec<f32> = Vec::new();
                for k in 0..(25.0 * fps) as usize {
                    let t = k as f32 / fps;
                    if let Some(part) = held {
                        let start = Vec2::new(4.0, 103.0);
                        if k == (3.0 * fps) as usize {
                            b.grab(part, start, 4.0, b.clock);
                        } else if t > 3.0 && b.is_grabbed() {
                            b.cursor_moved(start + Vec2::new(1.5 * (t * 3.0).sin(), 0.3), Some(b.clock));
                            if t > 7.0 {
                                let hy = b.pos.y + met.hips_h;
                                b.release(Vec2::new(b.pos.x, hy - met.hips_h), hy, Quat::IDENTITY, hy - met.hips_h, &surfaces);
                            }
                        }
                    }
                    let (p, pl) = b.update(1.0 / fps, &surfaces, &met);
                    rig.reset_pose(&m);
                    anim::apply(&m, &mut rig, &p);
                    rig.root = match pl {
                        Placement::Standing { pos, yaw, tilt, body } => anim::place_standing(&m, pos, yaw, tilt, body, met.hips_h),
                        Placement::Hanging { part, cursor, swing, flip, side, start } => anim::place_hanging(&m, &mut rig, part, cursor, swing, flip, side, start).0,
                    };
                    rig.update_world(&m);
                    let hips = rig.pos(m.humanoid["hips"]);
                    if b.teleported || k == 0 {
                        rig.reset_springs();
                        b.teleported = false;
                    }
                    rig.carry_springs(if k == 0 { Vec3::ZERO } else { hips - last }, if b.is_grabbed() { 0.3 } else { 0.6 }, 1.0 / fps);
                    last = hips;
                    rig.ground = b.ground();
                    rig.simulate_springs(&m, 1.0 / fps);
                    let still = matches!(b.state, State::Idle { .. } | State::Sit { act: SitAct::Rest | SitAct::Swing | SitAct::Cross, .. });
                    if std::env::var_os("MEDEA_TEST_VERBOSE").is_some() && k % (fps as usize / 4) == 0 {
                        eprintln!("  {t:.2} {} {}", rig.hair.as_ref().unwrap().worst(&m, &rig.world[m.humanoid["head"]]), short(&b.state));
                    }
                    calm = if still { calm + 1.0 / fps } else { 0.0 };
                    let mess = rig.hair.as_ref().unwrap().mess(&m, &rig.world[m.humanoid["head"]]);
                    out.resize(mess.len(), 0.0);
                    for (o, w) in out.iter_mut().zip(&mess) {
                        *o = if calm > 0.0 && *w > 0.2 { *o + 1.0 / fps } else { 0.0 };
                    }
                    let w = out.iter().copied().fold(0.0, f32::max);
                    if w > worst {
                        worst = w;
                        line = format!("{} of {} locks out of place at {t:.1}s in {}", mess.iter().filter(|w| **w > 0.2).count(), mess.len(), short(&b.state));
                    }
                }
                eprintln!("{fps} fps, held by {held:?}: a lock stayed out of place for {worst:.1} s, {line}");
                bad += (worst > 2.0) as usize;
            }
        }
        assert_eq!(bad, 0, "hair stayed tangled");
    }

    fn play_everything(c: &mut Checker, seeds: &[u64]) {
        let Some((met, regions, surfaces)) = setup() else { return };
        let cursors = [Vec2::new(1.0, 101.0), Vec2::new(7.0, 104.3), Vec2::new(4.0, 104.4), Vec2::new(2.5, 103.2), Vec2::new(5.2, 102.2)];
        let standing = [Action::Stretch, Action::Triceps, Action::CrossBody, Action::Wave, Action::Point, Action::LookAround].into_iter().filter(|a| (met.armed.is_none() || *a != Action::Triceps) && (!met.hat || *a != Action::Stretch)).chain(moves::standing(&met).into_iter().map(Action::Move));
        let standing: Vec<Action> = standing.collect();
        let sitting = [SitAct::Swing, SitAct::Cross, SitAct::LieSide, SitAct::LieBelly, SitAct::Point, SitAct::Doze].into_iter().filter(|a| met.armed.is_none() || *a != SitAct::Cross).chain(moves::sitting(&met).into_iter().map(SitAct::Move));
        let sitting: Vec<SitAct> = sitting.collect();
        let parts = [Part::Head, Part::LeftArm, Part::RightArm, Part::LeftLeg, Part::RightLeg, Part::Body];
        for &seed in seeds {
            fastrand::seed(seed);
            // standing idle actions, each side, cursor in different places
            for &a in &standing {
                if std::env::var("ONLY").is_ok_and(|w| !matches!(a, Action::Move(v) if v.name() == w)) {
                    continue;
                }
                for side in [1.0, -1.0] {
                    for (ci, cur) in cursors.iter().enumerate() {
                        let mut b = fresh(&regions, &surfaces, &met, true);
                        b.cursor_moved(*cur, None);
                        let dur = if let Action::Move(v) = a { v.lasts() } else { 5.5 };
                        b.state = State::Idle { t: 0.0, dur: 20.0, action: a, action_t: 0.0, action_dur: dur, side };
                        play(c, &format!("standing {a:?}"), &mut b, &surfaces, &met, dur + 1.5, |b, t| {
                            if ci == 4 {
                                b.cursor_moved(Vec2::new(4.0 + 2.5 * (t * 0.9).sin(), 103.4 + 1.0 * (t * 1.3).cos()), None);
                            }
                        });
                    }
                }
            }
            let only = std::env::var("ONLY").ok();
            if let Some(w) = &only {
                for &a in &sitting {
                    if matches!(a, SitAct::Move(v) if v.name() == w) {
                        let mut b = fresh(&regions, &surfaces, &met, true);
                        b.state = sit_state();
                        b.pos = Vec2::new(4.0, 102.0);
                        b.surface_offset = 2.0;
                        b.surface = Some(SurfaceId::Window("w".into()));
                        b.from = None;
                        b.cursor_moved(cursors[1], None);
                        play(c, "sitting rest", &mut b, &surfaces, &met, 1.0, |_, _| {});
                        b.state = State::Sit { act: a, at: 0.0, dur: 11.0, side: 1.0 };
                        play(c, w, &mut b, &surfaces, &met, 15.0, |_, _| {});
                    }
                }
                return;
            }
            // walking and running, natural standing behaviour with a wandering cursor
            let mut b = fresh(&regions, &surfaces, &met, false);
            play(c, "standing, natural behaviour", &mut b, &surfaces, &met, 240.0, |b, t| {
                b.cursor_moved(Vec2::new(4.0 + 3.5 * (t * 0.11).sin(), 102.0 + 2.0 * (t * 0.07).cos()), None);
            });
            // sitting idles, each side, and natural sitting behaviour
            for &a in &sitting {
                for side in [1.0, -1.0] {
                    let mut b = fresh(&regions, &surfaces, &met, true);
                    b.state = sit_state();
                    b.pos = Vec2::new(4.0, 102.0);
                    b.surface_offset = 2.0;
                    b.surface = Some(SurfaceId::Window("w".into()));
                    b.from = None;
                    b.cursor_moved(cursors[(seed as usize) % cursors.len()], None);
                    play(c, "sitting rest", &mut b, &surfaces, &met, 1.0, |_, _| {});
                    let d = match a {
                        SitAct::Point => 2.4,
                        SitAct::Move(v) => v.lasts(),
                        _ => 9.0,
                    };
                    b.state = State::Sit { act: a, at: 0.0, dur: d, side };
                    play(c, &format!("sitting {a:?}"), &mut b, &surfaces, &met, d + 4.0, |_, _| {});
                }
            }
            let mut b = fresh(&regions, &surfaces, &met, true);
            b.state = sit_state();
            b.pos = Vec2::new(4.0, 102.0);
            b.surface_offset = 2.0;
            b.surface = Some(SurfaceId::Window("w".into()));
            play(c, "sitting, natural behaviour", &mut b, &surfaces, &met, 300.0, |b, t| {
                b.cursor_moved(Vec2::new(4.0 + 3.5 * (t * 0.13).sin(), 102.5 + 1.5 * (t * 0.05).cos()), None);
            });
            // interruptions mid-way through each sitting idle: pet, mouse shake, grab, hide
            for &a in &sitting {
                for what in ["pet", "shake", "grab", "hide"] {
                    let mut b = fresh(&regions, &surfaces, &met, true);
                    b.state = State::Sit { act: a, at: 2.0, dur: 9.0, side: 1.0 };
                    b.pos = Vec2::new(4.0, 102.0);
                    b.surface_offset = 2.0;
                    b.surface = Some(SurfaceId::Window("w".into()));
                    b.from = None;
                    play(c, &format!("sitting {a:?} then {what}"), &mut b, &surfaces, &met, 1.5, |_, _| {});
                    match what {
                        "pet" => b.pet(),
                        "shake" => shake(&mut b, &surfaces, &met, Vec2::new(6.5, 103.8)),
                        "grab" => b.grab(Part::Body, Vec2::new(4.0, 102.6), 4.0, b.clock),
                        _ => b.hide(&surfaces),
                    }
                    play(c, &format!("sitting {a:?} then {what}"), &mut b, &surfaces, &met, 4.0, |b, t| {
                        if what == "grab" {
                            b.cursor_moved(Vec2::new(4.0 + 0.8 * (t * 2.0).sin(), 103.0 + 0.3 * t), Some(b.clock));
                        }
                    });
                }
            }
            // held by each part (from standing and from lying), swung about, let go mid-air
            for part in parts {
                for from_lying in [false, true] {
                    let mut b = fresh(&regions, &surfaces, &met, true);
                    if from_lying {
                        b.state = State::Sit { act: SitAct::LieBelly, at: 4.0, dur: 20.0, side: -1.0 };
                        b.pos = Vec2::new(4.0, 102.0);
                        b.surface_offset = 2.0;
                        b.surface = Some(SurfaceId::Window("w".into()));
                        b.from = None;
                        play(c, "lying", &mut b, &surfaces, &met, 1.0, |_, _| {});
                    }
                    let scen = format!("held by {part:?}{}", if from_lying { " (picked up lying down)" } else { "" });
                    let start = Vec2::new(4.0, 103.0);
                    b.grab(part, start, 4.0, b.clock);
                    play(c, &scen, &mut b, &surfaces, &met, 3.0, |b, t| {
                        b.cursor_moved(start + Vec2::new(1.5 * (t * 3.0).sin(), 0.6 * t), Some(b.clock));
                    });
                    let hy = b.pos.y + met.hips_h;
                    b.release(Vec2::new(b.pos.x, hy - met.hips_h), hy, Quat::IDENTITY, hy - met.hips_h, &surfaces);
                    play(c, &format!("{scen}, dropped"), &mut b, &surfaces, &met, 4.0, |_, _| {});
                }
            }
            // climbing up from behind the taskbar, and upside-down onto a window
            let mut b = fresh(&regions, &surfaces, &met, false);
            b.state = State::Climb { t: 0.0, surf: SurfaceId::Floor(0), off: 1.0, h0: -2.4, tilt0: Quat::IDENTITY, behind: true, front: false };
            play(c, "climbing up from behind the taskbar", &mut b, &surfaces, &met, 6.0, |_, _| {});
            for front in [0.0, 1.0] {
                let mut b = fresh(&regions, &surfaces, &met, true);
                b.front_climb_chance = front;
                b.state = State::Grabbed { part: Part::LeftLeg, t: 1.0, swing: 0.0, swing_v: 0.0, side: 1.0, start: Quat::IDENTITY, limp: Default::default() };
                b.release(Vec2::new(4.0, 101.7 - met.hips_h), 101.7, Quat::from_rotation_z(std::f32::consts::PI), 102.5, &surfaces);
                let name = if front > 0.5 { "climbing up the front of a window" } else { "climbing up a window from behind" };
                play(c, name, &mut b, &surfaces, &met, 7.0, |_, _| {});
            }
            // hiding and coming back
            let mut b = fresh(&regions, &surfaces, &met, true);
            b.cursor_moved(Vec2::new(6.5, 103.5), None);
            b.hide(&surfaces);
            play(c, "hiding (running off)", &mut b, &surfaces, &met, 6.0, |_, _| {});
            b.show();
            play(c, "coming back (peek and drop in)", &mut b, &surfaces, &met, 7.0, |_, _| {});
            for x in [1.5, 6.5] {
                let mut b = fresh(&regions, &surfaces, &met, true);
                b.pos.x = x;
                b.surface_offset = x - surfaces[0].win_x;
                b.surface = Some(SurfaceId::Floor(0));
                b.pos.y = surfaces[0].y;
                b.hide(&surfaces);
                play(c, "running off before changing", &mut b, &surfaces, &met, 5.0, |_, _| {});
                b.enter_from_side(&surfaces);
                play(c, "coming in from the side", &mut b, &surfaces, &met, 10.0, |b, t| {
                    b.cursor_moved(Vec2::new(4.0 + 3.0 * (t * 0.8).sin(), 102.5), None);
                });
            }
            // petted standing
            let mut b = fresh(&regions, &surfaces, &met, true);
            b.pet();
            play(c, "petted standing", &mut b, &surfaces, &met, 3.5, |_, _| {});
        }
    }

    /// Climbing up a window from behind it, the window hides her below its top edge (but only
    /// across the window's width), and nothing pops into view when she sits.
    #[test]
    fn hidden_behind_a_window_while_climbing() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let Some((met, regions, surfaces)) = setup() else { return };
        let mut rig = crate::rig::Rig::new(&m);
        let mut b = Brain::new(regions, Vec2::new(4.0, 102.0));
        b.front_climb_chance = 0.0;
        for _ in 0..60 {
            b.update(1.0 / 60.0, &surfaces, &met);
        }
        b.state = State::Grabbed { part: Part::LeftLeg, t: 1.0, swing: 0.0, swing_v: 0.0, side: 1.0, start: Quat::IDENTITY, limp: Default::default() };
        b.release(Vec2::new(4.0, 101.7 - met.hips_h), 101.7, Quat::from_rotation_z(std::f32::consts::PI), 102.5, &surfaces);
        let (edge, x0, x1) = (102.0, 2.0, 6.0);
        let dt = 1.0 / 60.0;
        let mut climbing_frames = 0;
        let mut after_sit = 0;
        let mut prev = 0usize;
        for _ in 0..(60 * 6) {
            let (pose, pl) = b.update(dt, &surfaces, &met);
            rig.reset_pose(&m);
            anim::apply(&m, &mut rig, &pose);
            let Placement::Standing { pos, yaw, tilt, body } = pl else { continue };
            rig.root = anim::place_standing(&m, pos, yaw, tilt, body, met.hips_h);
            rig.update_world(&m);
            rig.ground = b.ground();
            rig.simulate_springs(&m, dt);
            rig.skin(&m);
            // drawn below the window's edge, within its width
            let shown = rig
                .verts
                .iter()
                .flatten()
                .filter(|v| v.pos[1] < edge - 0.01 && v.pos[0] > x0 && v.pos[0] < x1 && !b.clip_below.map(|c| c.hides(v.pos)).unwrap_or(false))
                .count();
            if let State::Climb { t, .. } = b.state {
                let c = b.clip_below.expect("hidden while climbing");
                assert_eq!((c.x0, c.x1), (x0, x1), "hidden only across the window");
                // past the first moments (flipping over from upside down), nothing shows through
                if t > 0.5 {
                    assert_eq!(shown, 0, "visible through the window at {t:.2}s");
                }
                climbing_frames += 1;
            } else if matches!(b.state, State::Sit { .. }) {
                after_sit += 1;
                if after_sit <= 4 {
                    assert!(shown < 100 || shown <= prev, "{shown} vertices popped into view at the switch to sitting");
                }
                if after_sit > 60 {
                    break;
                }
            }
            prev = shown;
        }
        assert!(climbing_frames > 60 && after_sit > 0, "climb {climbing_frames} sit {after_sit}");
        assert_eq!(b.surface, Some(SurfaceId::Window("w".into())));
    }

    /// Up the front of a window: back to the screen while climbing, nothing hidden, then she turns
    /// round on top and sits facing out; her body never jumps orientation along the way.
    #[test]
    fn climbs_up_the_front_and_turns_round() {
        let Some((met, regions, surfaces)) = setup() else { return };
        let mut b = Brain::new(regions, Vec2::new(4.0, 102.0));
        b.front_climb_chance = 1.0;
        for _ in 0..60 {
            b.update(1.0 / 60.0, &surfaces, &met);
        }
        let flip = Quat::from_rotation_z(std::f32::consts::PI);
        b.state = State::Grabbed { part: Part::LeftLeg, t: 1.0, swing: 0.0, swing_v: 0.0, side: 1.0, start: Quat::IDENTITY, limp: Default::default() };
        // her orientation while held upside down, as the hanging placement had it
        let mut last = flip;
        b.last_orient = flip;
        b.release(Vec2::new(4.0, 101.7 - met.hips_h), 101.7, flip, 102.5, &surfaces);
        assert!(matches!(b.state, State::Climb { front: true, behind: false, .. }), "{:?}", b.state);
        let dt = 1.0 / 60.0;
        let mut max_yaw = 0.0f32;
        let mut worst = 0.0f32;
        for _ in 0..(60 * 7) {
            let (p, pl) = b.update(dt, &surfaces, &met);
            let Placement::Standing { yaw, tilt, body, .. } = pl else { continue };
            let orient = tilt * Quat::from_rotation_y(yaw.to_radians()) * body * p.rot[0];
            let jump = orient.angle_between(last).to_degrees();
            if jump > 6.0 && std::env::var_os("MEDEA_TEST_VERBOSE").is_some() {
                eprintln!("jump {jump:.1}° in {:?} yaw {yaw:.1}", b.state);
            }
            worst = worst.max(jump);
            last = orient;
            if let State::Climb { t, .. } = b.state {
                assert!(b.clip_below.is_none(), "nothing is hidden climbing up the front");
                if (0.6..CLIMB_END).contains(&t) {
                    assert!((yaw - 180.0).abs() < 1.0, "back to the screen while climbing (yaw {yaw})");
                }
                max_yaw = max_yaw.max(yaw);
            }
            if matches!(b.state, State::Sit { .. }) && b.from.is_none() {
                break;
            }
        }
        assert!(matches!(b.state, State::Sit { .. }), "ended {:?}", b.state);
        assert!(b.yaw.abs() < 20.0, "sits facing out (yaw {})", b.yaw);
        assert!(max_yaw > 179.0);
        assert_eq!(b.surface, Some(SurfaceId::Window("w".into())));
        assert!(worst < 8.0, "orientation jumped {worst:.1}° in one frame");
    }

    fn scaled(surfaces: &[Surface], regions: &[Region], r: f32) -> (Vec<Surface>, Vec<Region>) {
        let s = surfaces.iter().map(|s| Surface { id: s.id.clone(), y: s.y * r, x0: s.x0 * r, x1: s.x1 * r, win_x: s.win_x * r }).collect();
        let g = regions.iter().map(|g| Region { x0: g.x0 * r, x1: g.x1 * r, y0: g.y0 * r, y1: g.y1 * r }).collect();
        (s, g)
    }

    /// Made bigger mid-whatever she's doing, she stays put on screen and carries on: still sitting
    /// on the same window, still walking along it, still climbing it.
    #[test]
    fn resizing_keeps_her_in_place() {
        let Some((met, regions, surfaces)) = setup() else { return };
        let dt = 1.0 / 60.0;
        // 1 world metre was 200 px; now 300 px: the desktop shrinks to 2/3 in her metres
        let r = 200.0 / 300.0;
        let (s2, g2) = scaled(&surfaces, &regions, r);
        for case in ["sitting", "walking", "climbing"] {
            let mut b = Brain::new(regions.clone(), Vec2::new(4.0, 102.5));
            b.front_climb_chance = 0.0;
            for _ in 0..120 {
                b.update(dt, &surfaces, &met);
            }
            match case {
                "sitting" => {
                    b.state = sit_state();
                    b.pos = Vec2::new(4.0, 102.0);
                    b.surface_offset = 2.0;
                    b.surface = Some(SurfaceId::Window("w".into()));
                }
                "walking" => b.state = State::Walk { target: 5.5, off_edge: false },
                _ => {
                    b.state = State::Grabbed { part: Part::LeftLeg, t: 1.0, swing: 0.0, swing_v: 0.0, side: 1.0, start: Quat::IDENTITY, limp: Default::default() };
                    b.release(Vec2::new(4.0, 101.7 - met.hips_h), 101.7, Quat::from_rotation_z(std::f32::consts::PI), 102.5, &surfaces);
                }
            }
            for _ in 0..30 {
                b.update(dt, &surfaces, &met);
            }
            let screen_before = b.pos / r * r; // in old metres
            let px_before = screen_before * 200.0;
            b.regions = g2.clone();
            b.rescale(r);
            let px_after = b.pos * 300.0;
            assert!((px_before - px_after).length() < 0.5, "{case}: moved on screen {:?} -> {:?}", px_before, px_after);
            for _ in 0..(60 * 5) {
                b.update(dt, &s2, &met);
            }
            assert_eq!(b.surface, Some(SurfaceId::Window("w".into())), "{case}: left her window: {:?}", b.state);
            match case {
                "sitting" | "climbing" => assert!(matches!(b.state, State::Sit { .. }), "{case}: {:?}", b.state),
                _ => assert!(!matches!(b.state, State::Fall { .. }), "{case}: {:?}", b.state),
            }
            assert!((b.pos.y - 102.0 * r).abs() < 1e-3, "{case}: not on the edge: {}", b.pos.y);
        }
    }

    /// She looks at a moving cursor however far away; a still one only within 2 m.
    #[test]
    fn watches_the_cursor() {
        let Some((met, regions, surfaces)) = setup() else { return };
        let dt = 1.0 / 60.0;
        let mut b = Brain::new(regions, Vec2::new(4.0, 100.5));
        for _ in 0..90 {
            b.update(dt, &surfaces, &met);
        }
        b.state = idle_state(60.0, 60.0);
        let run = |b: &mut Brain, secs: f32, cursor: &dyn Fn(f32) -> Vec2| {
            for i in 0..(secs * 60.0) as usize {
                b.cursor_moved(cursor(i as f32 * dt), None);
                b.update(dt, &surfaces, &met);
            }
        };
        // far away (7 m to her left) and moving: she looks
        run(&mut b, 1.5, &|t| Vec2::new(-3.0 + 0.3 * (t * 3.0).sin(), 103.0));
        assert!(b.watching && b.look.0 < -20.0, "moving far cursor: watching {} look {:?}", b.watching, b.look);
        // it stops far away: she looks away again
        run(&mut b, 3.0, &|_| Vec2::new(-3.0, 103.0));
        assert!(!b.watching && b.look.0.abs() < 5.0, "still far cursor: watching {} look {:?}", b.watching, b.look);
        // still, 3 m away: too far to hold her eye
        run(&mut b, 3.0, &|_| Vec2::new(7.0, 101.7));
        assert!(!b.watching && b.look.0.abs() < 5.0, "still cursor at 3 m: watching {} look {:?}", b.watching, b.look);
        // still, 1.6 m away (within 2 m): she keeps looking
        run(&mut b, 5.0, &|_| Vec2::new(5.6, 101.7));
        assert!(b.watching && b.look.0 > 20.0, "still near cursor: watching {} look {:?}", b.watching, b.look);
    }
}

