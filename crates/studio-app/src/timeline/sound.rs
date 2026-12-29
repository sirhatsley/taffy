//! Sounds on the tracks. They share a row with blocks, and then have the lower
//! part of it.

use super::*;
use studio_model::Sound;
use studio_sound::{PEAK, length_in_frames, sample_at};

const SOUND: Color32 = crate::theme::SOUND;
/// How high a sound is on a row with blocks.
const LOW: f32 = 9.0;

/// The sounds that are selected, and what is known about their files.
#[derive(Default)]
pub struct Selected {
    pub ids: HashSet<Id>,
    /// How many frames each file has.
    pub lengths: BTreeMap<String, i32>,
}

impl Timeline {
    /// Forgets sounds that are gone, and finds out how long files are.
    pub(super) fn check_sounds(&mut self, look: Look) {
        self.sounds.ids.retain(|id| cmd::sound(look.scene, id).is_some());
        let files = look.scene.layers.values().flat_map(|l| &l.sounds).map(|s| &s.file);
        let known = files.filter_map(|f| Some((f.clone(), length_in_frames(&*look.sounds.get(f)?, look.rate))));
        self.sounds.lengths = known.collect();
    }

    fn sound_rect(&self, scene: &Scene, layer: &Id, sound: &Sound, row: Rect, area: Rect) -> Rect {
        let alone = scene.layers.get(layer).is_none_or(|l| l.blocks.is_empty());
        let top = if alone { row.top() + 2.5 } else { row.bottom() - LOW - 1.5 };
        Rect::from_min_max(pos2(self.x(sound.start, area) + 0.5, top), pos2(self.x(sound.end(), area) - 0.5, row.bottom() - 1.5))
    }

    /// The part of a row that is left for its blocks.
    pub(super) fn block_row(&self, scene: &Scene, layer: &Id, row: Rect) -> Rect {
        let shared = scene.layers.get(layer).is_some_and(|l| !l.sounds.is_empty());
        Rect::from_min_max(row.min, pos2(row.right(), row.bottom() - if shared { LOW } else { 0.0 }))
    }

    pub(super) fn sound_hit(&self, scene: &Scene, row: &Id, place: Rect, area: Rect, p: Pos2) -> Option<Hit> {
        let sounds = scene.layers.get(row)?.sounds.iter();
        let (sound, rect) = sounds.map(|s| (s, self.sound_rect(scene, row, s, place, area))).find(|(_, r)| r.expand(0.5).contains(p))?;
        let grip = (self.width * 0.4).clamp(3.0, 8.0);
        Some(if p.x > rect.right() - grip {
            Hit::SoundEnd(sound.id.clone())
        } else if p.x < rect.left() + grip && rect.width() > 3.0 * grip {
            Hit::SoundStart(sound.id.clone())
        } else {
            Hit::Sound(sound.id.clone())
        })
    }

    pub(super) fn paint_sounds(&self, painter: &Painter, area: Rect, row: Rect, look: Look, layer: &Id) {
        for sound in look.scene.layers.get(layer).into_iter().flat_map(|l| &l.sounds) {
            let rect = self.sound_rect(look.scene, layer, sound, row, area);
            let shown = rect.intersect(area);
            if !shown.is_positive() {
                continue;
            }
            let loud = sound.volume.min(1.5);
            painter.rect_filled(rect, CornerRadius::same(2), Color32::from_rgb(24, 52, 48));
            if let Some(audio) = look.sounds.get(&sound.file) {
                let first = sample_at(sound.from.into(), look.rate) as f32;
                let per_point = sample_at(1000, look.rate) as f32 / 1000.0 / self.width;
                let mut x = shown.left();
                while x < shown.right() {
                    let place = |x: f32| ((first + (x - rect.left()) * per_point) / PEAK as f32) as usize;
                    let (from, to) = (place(x), place(x + 1.0).max(place(x) + 1));
                    let peak = audio.peaks.get(from..to.min(audio.peaks.len())).map_or(0.0, |p| p.iter().copied().fold(0.0, f32::max));
                    let half = (peak * loud).min(1.0).sqrt() * (rect.height() / 2.0 - 1.0);
                    if half > 0.3 {
                        painter.vline(x, rect.center().y - half..=rect.center().y + half, Stroke::new(1.0, SOUND));
                    }
                    x += 1.0;
                }
            }
            let chosen = self.sounds.ids.contains(&sound.id);
            let line = if chosen { Stroke::new(2.0, CHOSEN) } else { Stroke::new(1.0, SOUND) };
            painter.rect_stroke(rect, CornerRadius::same(2), line, StrokeKind::Inside);
            let text = painter.layout_no_wrap(sound.name.clone(), FontId::proportional(11.0), Color32::WHITE);
            let left = rect.left().max(area.left()) + 5.0;
            if rect.height() > 14.0 && left + text.size().x + 4.0 < rect.right() {
                painter.galley(pos2(left, rect.center().y - text.size().y / 2.0), text, Color32::WHITE);
            }
        }
    }

    /// What dragging a sound, or one of its ends, does.
    pub(super) fn drag_sound(&self, scene: &Scene, mode: &Mode, edge: i32, frame: i32, over: Option<&Id>) -> Option<Result<Transaction, cmd::Refused>> {
        let near = |id: &Id| {
            let (layer, sound) = cmd::sound(scene, id)?;
            let others = scene.layers[layer].sounds.iter().filter(|s| s.id != *id);
            let before = others.clone().map(Sound::end).filter(|e| *e <= sound.start).max().unwrap_or(0);
            let after = others.map(|s| s.start).filter(|s| *s >= sound.end()).min().unwrap_or(i32::MAX);
            Some((layer, sound, before, after))
        };
        match mode {
            Mode::Sounds { from } => {
                let all: Vec<(&Id, &Sound)> = self.sounds.ids.iter().filter_map(|id| cmd::sound(scene, id)).collect();
                let by = (frame - from).max(-all.iter().map(|s| s.1.start).min()?);
                let one = all.iter().all(|s| s.0 == all[0].0);
                let over = over.filter(|_| one);
                let moved: Vec<(Sound, Id)> = all.iter().map(|(layer, s)| (Sound { start: s.start + by, ..(*s).clone() }, over.unwrap_or(layer).clone())).collect();
                Some(cmd::change_sounds(scene, &moved))
            }
            Mode::SoundEnd { id } => {
                let (layer, sound, _, after) = near(id)?;
                let most = self.sounds.lengths.get(&sound.file).map_or(sound.length, |n| n.saturating_sub(sound.from)).max(1);
                let length = (edge.min(after) - sound.start).clamp(1, most);
                Some(cmd::change_sounds(scene, &[(Sound { length, ..sound.clone() }, layer.clone())]))
            }
            Mode::SoundStart { id } => {
                let (layer, sound, before, _) = near(id)?;
                // What is heard stays at its time.
                let start = edge.max(before).max(sound.start - sound.from).min(sound.end() - 1);
                let by = start - sound.start;
                Some(cmd::change_sounds(scene, &[(Sound { start, from: sound.from + by, length: sound.length - by, ..sound.clone() }, layer.clone())]))
            }
            _ => None,
        }
    }

    pub(super) fn sound_menu(&mut self, ui: &mut Ui, scene: &Scene, actions: &mut Vec<Action>) {
        let all: Vec<(&Id, &Sound)> = self.sounds.ids.iter().filter_map(|id| cmd::sound(scene, id)).collect();
        let Some((_, first)) = all.first() else { return };
        ui.weak(if all.len() > 1 { format!("{} sounds", all.len()) } else { first.name.clone() });
        let mut volume = first.volume * 100.0;
        let slider = ui.add(egui::Slider::new(&mut volume, 0.0..=200.0).fixed_decimals(0).suffix("%").text("Volume"));
        if slider.changed() {
            let changed: Vec<(Sound, Id)> = all.iter().map(|(layer, s)| (Sound { volume: volume / 100.0, ..(*s).clone() }, (*layer).clone())).collect();
            let change = cmd::change_sounds(scene, &changed).map(|t| t.merged(&Id::parse("sound-volume").expect("a valid ID")));
            actions.push(Action::Change(change.map_err(|e| e.to_string())));
        }
        ui.separator();
    }
}
