//! Her ears: now and then one flicks, and they fold down flat while she's being petted.

use glam::Quat;

pub struct Ears {
    /// time to the next flick
    next: f32,
    /// flicks under way: (left ear?, time since it started; negative: still to come)
    flicks: Vec<(bool, f32)>,
    /// how far they're folded down, 0..1
    fold: f32,
    petted: bool,
}

const FLICK: f32 = 0.42;

fn rnd(a: f32, b: f32) -> f32 {
    a + (b - a) * fastrand::f32()
}

impl Ears {
    pub fn new() -> Self {
        Ears { next: rnd(6.0, 16.0), flicks: Vec::new(), fold: 0.0, petted: false }
    }

    /// `touch`: how much the petting hand is on her head, 0..1. Returns (fold, left flick, right flick).
    pub fn update(&mut self, dt: f32, touch: f32) -> (f32, f32, f32) {
        // down quickly under the hand, up again at leisure
        let rate = if touch > self.fold { 9.0 } else { 4.0 };
        self.fold += (touch - self.fold) * (1.0 - (-rate * dt).exp());
        let petted = touch > 0.3;
        if self.petted && !petted {
            // a quick shake once the hand has gone
            self.flicks.push((true, -0.45));
            self.flicks.push((false, -0.52));
            self.next = rnd(10.0, 25.0);
        }
        self.petted = petted;
        self.next -= dt;
        if self.next <= 0.0 {
            self.next = rnd(9.0, 28.0);
            if !petted && self.fold < 0.1 {
                let left = fastrand::bool();
                self.flicks.push((left, 0.0));
                match fastrand::u8(0..10) {
                    0..=3 => self.flicks.push((left, -0.24)),
                    4 => self.flicks.push((!left, -0.06)),
                    _ => {}
                }
            }
        }
        let mut now = (0.0, 0.0);
        for (left, t) in &mut self.flicks {
            // (a slow computer still gets to see it: it never skips past the start)
            *t = if *t < 0.0 { (*t + dt).min(0.02) } else { *t + dt.min(0.05) };
            let a = if *t > 0.0 { flick(*t) } else { 0.0 };
            if *left {
                now.0 += a;
            } else {
                now.1 += a;
            }
        }
        self.flicks.retain(|f| f.1 < FLICK);
        (self.fold, now.0, now.1)
    }
}

/// Snaps over in a few hundredths of a second, and springs back past upright before it settles.
fn flick(t: f32) -> f32 {
    let end = 1.0 - (t / FLICK).clamp(0.0, 1.0).powi(4);
    1.75 * (std::f32::consts::TAU * t / 0.21).sin() * (-t / 0.085).exp() * end
}

/// How an ear's two joints are turned: outwards and back when folded, a snap to the side in a flick.
/// (She faces -Z, her left is -X.)
pub fn turn(left: bool, joint: usize, fold: f32, flick: f32) -> Quat {
    let out = if left { 1.0 } else { -1.0 };
    let (side, back, snap, twist) = [(40.0f32, 34.0f32, 15.0f32, 16.0f32), (34.0, 22.0, 19.0, 6.0)][joint.min(1)];
    Quat::from_rotation_z((out * (side * fold + snap * flick)).to_radians()) * Quat::from_rotation_x((back * fold + snap * 0.4 * flick).to_radians()) * Quat::from_rotation_y((-out * twist * flick).to_radians())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ears_flick_now_and_then_and_fold_when_petted() {
        fastrand::seed(7);
        let mut e = Ears::new();
        let (dt, mut flicks, mut was, mut busy) = (1.0 / 60.0, 0, false, 0.0);
        for _ in 0..(600.0 / dt) as usize {
            let (fold, l, r) = e.update(dt, 0.0);
            assert_eq!(fold, 0.0);
            let on = l.abs().max(r.abs()) > 0.05;
            busy += on as i32 as f32 * dt;
            flicks += (on && !was) as i32;
            was = on;
        }
        assert!((20..150).contains(&flicks) && busy < 25.0, "{flicks} movements, {busy} s of 600");
        for _ in 0..60 {
            e.update(dt, 1.0);
        }
        assert!(e.update(dt, 1.0).0 > 0.95);
        for _ in 0..180 {
            e.update(dt, 0.0);
        }
        assert!(e.update(dt, 0.0).0 < 0.05);
    }
}
