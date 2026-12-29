//! The onion skin: which other frames show behind the drawings. Like in
//! OpenToonz, there are relative markers, which keep their distance from the
//! current frame, and fixed ones, which stay on a frame.

use eframe::egui::{Color32, Rgba};
use studio_compiler::{Ghost, Onion};
use studio_model::{Id, Scene};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Only shows other frames of the selected layer, or group.
    pub only_layer: bool,
    /// How many pictures before or after the current one, in order. Where the
    /// animation is on twos, one picture is two frames.
    pub relative: Vec<i32>,
    /// How strong the nearest one is, as a percentage.
    pub opacity: f32,
    /// The colors of earlier and later frames.
    pub before: [u8; 3],
    pub after: [u8; 3],
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { on: false, only_layer: false, relative: vec![-2, -1, 1], opacity: 50.0, before: [230, 60, 50], after: [40, 160, 60] }
    }
}

/// The most pictures that a relative marker can be away.
pub const FAR: i32 = 24;

/// Adds a number to a sorted list, or removes it.
pub fn toggle(list: &mut Vec<i32>, n: i32) {
    match list.binary_search(&n) {
        Ok(i) => drop(list.remove(i)),
        Err(i) => list.insert(i, n),
    }
}

impl Settings {
    /// How many markers there are before and after.
    pub fn counts(&self) -> [i32; 2] {
        [true, false].map(|before| self.relative.iter().filter(|n| (**n < 0) == before).count() as i32)
    }
    /// Shows this many pictures in a row before and after.
    pub fn set_counts(&mut self, [before, after]: [i32; 2]) {
        self.relative = (-before..=after).filter(|n| *n != 0).collect();
    }

    /// The frames that relative markers are for, with their distance.
    pub fn frames(&self, scene: &Scene, frame: i32) -> Vec<(i32, i32)> {
        let all = self.relative.iter().map(|n| (scene.shown_after(frame, *n), *n));
        all.filter(|(f, _)| (0..scene.info.length).contains(f) && *f != scene.shown_frame(frame)).collect()
    }

    /// What shows on a frame.
    pub fn onion(&self, scene: &Scene, frame: i32, fixed: &[i32], selected: Option<&Id>) -> Option<Onion> {
        if !self.on {
            return None;
        }
        let now = scene.shown_frame(frame);
        let color = |frame: i32, strength: f32| {
            let [r, g, b] = if frame < now { self.before } else { self.after };
            let c = Rgba::from(Color32::from_rgb(r, g, b));
            Ghost { frame, tint: [c.r(), c.g(), c.b(), strength * self.opacity / 100.0] }
        };
        // Each step away is fainter.
        let mut ghosts: Vec<Ghost> = self.frames(scene, frame).into_iter().map(|(f, n)| color(f, 1.0 / (1.0 + 0.6 * (n.abs() - 1) as f32))).collect();
        for f in fixed.iter().map(|f| scene.shown_frame(*f)).filter(|f| *f != now && (0..scene.info.length).contains(f)) {
            match ghosts.iter_mut().find(|g| g.frame == f) {
                Some(ghost) => *ghost = color(f, 1.0),
                None => ghosts.push(color(f, 1.0)),
            }
        }
        ghosts.sort_by_key(|g| (g.frame - now).abs());
        // With nothing selected there is no layer to keep to.
        let only = selected.filter(|_| self.only_layer).cloned();
        Some(Onion { ghosts, only })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_model::{Editor, commands as cmd};

    #[test]
    fn markers_count_pictures_and_the_nearest_frame_is_in_front() {
        let mut e = Editor::new(Scene::new("Shot", 20));
        let mut s = Settings { on: true, opacity: 100.0, ..Settings::default() };
        let frames = |s: &Settings, e: &Editor, frame, fixed: &[i32]| -> Vec<i32> {
            s.onion(e.scene(), frame, fixed, None).unwrap().ghosts.iter().map(|g| g.frame).collect()
        };
        assert_eq!(frames(&s, &e, 10, &[]), [9, 11, 8]);
        assert_eq!(frames(&s, &e, 0, &[]), [1]);
        e.apply(cmd::set_rate(e.scene(), 0, 3).unwrap()).unwrap();
        // Frames 9 to 11 show the same picture.
        assert_eq!(frames(&s, &e, 10, &[]), [6, 12, 3]);
        assert_eq!(frames(&s, &e, 10, &[1, 7, 11, 90]), [6, 12, 3, 0]);
        let onion = s.onion(e.scene(), 10, &[3], Some(&Id::root())).unwrap();
        // A fixed marker is as strong as the nearest one.
        assert_eq!(onion.ghosts.iter().map(|g| g.tint[3]).collect::<Vec<_>>(), [1.0, 1.0, 1.0]);
        assert_eq!(onion.only, None);
        s.only_layer = true;
        assert_eq!(s.onion(e.scene(), 10, &[], Some(&Id::root())).unwrap().only, Some(Id::root()));
        s.set_counts([3, 0]);
        assert_eq!((s.relative.clone(), s.counts()), (vec![-3, -2, -1], [3, 0]));
        toggle(&mut s.relative, -2);
        toggle(&mut s.relative, 4);
        assert_eq!(s.relative, [-3, -1, 4]);
        s.on = false;
        assert_eq!(s.onion(e.scene(), 10, &[3], None), None);
    }
}
