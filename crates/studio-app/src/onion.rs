//! The onion skin: which other frames show behind the drawings. Like in
//! OpenToonz, there are relative markers, which keep their distance from the
//! current frame, and fixed ones, which stay on a frame.

use eframe::egui::{Color32, Rgba};
use studio_compiler::{Ghost, Onion, Pictures};
use studio_model::{Id, Marker, Scene};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Only shows other frames of the selected layer, or group.
    pub only_layer: bool,
    /// How many pictures before or after the current one, in order. Where
    /// pictures are held for two frames, one picture is two frames.
    pub relative: Vec<Marker>,
    /// How strong the nearest one is, as a percentage.
    pub opacity: f32,
    /// The colors of earlier and later frames.
    pub before: [u8; 3],
    pub after: [u8; 3],
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { on: false, only_layer: false, relative: [-2, -1, 1].map(Marker::new).to_vec(), opacity: 50.0, before: [230, 60, 50], after: [40, 160, 60] }
    }
}

/// The most pictures that a relative marker can be away.
pub const FAR: i32 = 24;

impl Settings {
    /// How many markers there are before and after.
    pub fn counts(&self) -> [i32; 2] {
        [true, false].map(|before| self.relative.iter().filter(|m| (m.at < 0) == before).count() as i32)
    }
    /// Shows this many pictures in a row before and after.
    pub fn set_counts(&mut self, [before, after]: [i32; 2]) {
        // Those that stay keep their opacity.
        let marker = |n: i32| self.relative.iter().find(|m| m.at == n).copied().unwrap_or(Marker::new(n));
        self.relative = (-before..=after).filter(|n| *n != 0).map(marker).collect();
    }
    /// Shows the picture at a distance from the current one, or stops that.
    pub fn toggle(&mut self, distance: i32) {
        match self.relative.binary_search_by_key(&distance, |m| m.at) {
            Ok(i) => drop(self.relative.remove(i)),
            Err(i) => self.relative.insert(i, Marker::new(distance)),
        }
    }

    /// The opacity of a relative marker, from 0 to 1. Each step away is fainter,
    /// unless it was set.
    pub fn relative_opacity(&self, marker: Marker) -> f32 {
        marker.opacity.unwrap_or(self.opacity / 100.0 / (1.0 + 0.6 * (marker.at.abs() - 1) as f32))
    }
    /// The opacity of a fixed marker, which doesn't depend on the distance.
    pub fn fixed_opacity(&self, marker: Marker) -> f32 {
        marker.opacity.unwrap_or(self.opacity / 100.0)
    }

    /// The frames that relative markers are for.
    pub fn frames(&self, scene: &Scene, pictures: &Pictures, frame: i32) -> Vec<(i32, Marker)> {
        let all = self.relative.iter().map(|m| (pictures.after(frame, m.at), *m));
        all.filter(|(f, _)| (0..scene.info.length).contains(f) && *f != pictures.first(frame)).collect()
    }

    /// What shows on a frame.
    pub fn onion(&self, scene: &Scene, pictures: &Pictures, frame: i32, selected: Option<&Id>) -> Option<Onion> {
        if !self.on {
            return None;
        }
        let now = pictures.first(frame);
        let ghost = |frame: i32, opacity: f32| {
            let [r, g, b] = if frame < now { self.before } else { self.after };
            let c = Rgba::from(Color32::from_rgb(r, g, b));
            Ghost { frame, tint: [c.r(), c.g(), c.b(), opacity] }
        };
        let mut ghosts: Vec<Ghost> = self.frames(scene, pictures, frame).into_iter().map(|(f, m)| ghost(f, self.relative_opacity(m))).collect();
        let fixed = scene.info.onion_markers().into_iter().map(|m| ghost(pictures.first(m.at), self.fixed_opacity(m)));
        for new in fixed.filter(|g| g.frame != now && (0..scene.info.length).contains(&g.frame)) {
            match ghosts.iter_mut().find(|g| g.frame == new.frame) {
                // With both markers, the stronger one counts.
                Some(old) if old.tint[3] < new.tint[3] => *old = new,
                Some(_) => {}
                None => ghosts.push(new),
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
    use studio_compiler::{Compiler, Registry};
    use studio_model::{Editor, Scene, commands as cmd};

    fn pictures(e: &Editor) -> Pictures {
        Compiler::new(Registry::builtin()).pictures(e.scene(), None)
    }

    #[test]
    fn markers_count_pictures_and_the_nearest_frame_is_in_front() {
        let mut e = Editor::new(Scene::new("Shot", 20));
        let mut s = Settings { on: true, opacity: 100.0, ..Settings::default() };
        let fix = |e: &mut Editor, frames: &[i32]| {
            e.apply(cmd::set_onion_markers(e.scene(), frames.iter().copied().map(Marker::new).collect())).unwrap();
        };
        let frames = |s: &Settings, e: &Editor, frame| -> Vec<i32> {
            s.onion(e.scene(), &pictures(e), frame, None).unwrap().ghosts.iter().map(|g| g.frame).collect()
        };
        assert_eq!(frames(&s, &e, 10), [9, 11, 8]);
        assert_eq!(frames(&s, &e, 0), [1]);
        e.apply(cmd::hold_all(e.scene(), &[(0, 3)]).unwrap().0).unwrap();
        // Frames 9 to 11 show the same picture.
        assert_eq!(frames(&s, &e, 10), [6, 12, 3]);
        fix(&mut e, &[1, 7, 11, 90]);
        assert_eq!(frames(&s, &e, 10), [6, 12, 3, 0]);
        // Fixed ones stay when the current frame moves.
        assert_eq!(frames(&s, &e, 16), [12, 18, 9, 6, 0]);
        fix(&mut e, &[3]);
        let onion = s.onion(e.scene(), &pictures(&e), 10, Some(&Id::root())).unwrap();
        // A fixed marker is as strong as the nearest one.
        assert_eq!(onion.ghosts.iter().map(|g| g.tint[3]).collect::<Vec<_>>(), [1.0, 1.0, 1.0]);
        assert_eq!(onion.only, None);
        s.only_layer = true;
        assert_eq!(s.onion(e.scene(), &pictures(&e), 10, Some(&Id::root())).unwrap().only, Some(Id::root()));
        s.set_counts([3, 0]);
        assert_eq!((s.relative.clone(), s.counts()), ([-3, -2, -1].map(Marker::new).to_vec(), [3, 0]));
        s.toggle(-2);
        s.toggle(4);
        assert_eq!(s.relative, [-3, -1, 4].map(Marker::new));
        s.on = false;
        assert_eq!(s.onion(e.scene(), &pictures(&e), 10, None), None);
    }

    #[test]
    fn a_marker_can_have_its_own_opacity() {
        let mut e = Editor::new(Scene::new("Shot", 20));
        let mut s = Settings { on: true, relative: vec![Marker { at: -2, opacity: Some(0.9) }, Marker::new(-1)], ..Settings::default() };
        let opacities = |s: &Settings, e: &Editor| s.onion(e.scene(), &pictures(e), 10, None).unwrap().ghosts.iter().map(|g| (g.frame, g.tint[3])).collect::<Vec<_>>();
        assert_eq!(opacities(&s, &e), [(9, 0.5), (8, 0.9)]);
        // With both kinds on a frame, the stronger one counts.
        let markers = vec![Marker { at: 8, opacity: Some(0.2) }, Marker { at: 9, opacity: Some(0.7) }];
        e.apply(cmd::set_onion_markers(e.scene(), markers)).unwrap();
        assert_eq!(opacities(&s, &e), [(9, 0.7), (8, 0.9)]);
        s.set_counts([3, 0]);
        assert_eq!(s.relative, [Marker::new(-3), Marker { at: -2, opacity: Some(0.9) }, Marker::new(-1)]);
    }
}
