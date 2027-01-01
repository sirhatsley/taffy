//! Rows for nodes that have no block of their own: those inside drawings and other
//! groups on a layer, and effects that are only in the graph.

use super::*;

/// A node on such a row, and the block that shows it. Without a block, its
/// keyframes count from the start of the scene.
pub(super) type Animated<'a> = (Option<&'a Block>, &'a Id);

/// The block around some rows.
struct Around<'a> {
    layer: &'a Id,
    block: &'a Block,
    /// The frame of the scene from which the block's layer counts.
    shift: i32,
    /// The one from which the layers in the block count.
    origin: i32,
    /// The frames of the scene on which it shows.
    span: (i32, i32),
}

impl<'a> Row<'a> {
    /// The keyframes on this row: the node, the frame of the scene, the frame
    /// that the key is saved with, and whether it is a repeat.
    pub(super) fn keys(&self, scene: &Scene) -> Vec<(&'a Id, i32, i32, bool)> {
        let one = |(block, id): &Animated<'a>| {
            let (id, keys) = (*id, scene.nodes.get(*id).map_or(vec![], |n| node_keys(n, *block, false)));
            keys.into_iter().map(move |(frame, local, repeat)| (id, frame.saturating_add(self.shift), local, repeat))
        };
        self.nodes.iter().flat_map(one).collect()
    }
    /// The node that works on a frame, or else the first one.
    pub(super) fn node_at(&self, frame: i32) -> Option<&'a Id> {
        let here = self.nodes.iter().find(|(block, _)| block.is_none_or(|b| b.local_frame(frame.saturating_sub(self.shift)).is_some()));
        here.or(self.nodes.first()).map(|n| n.1)
    }
}

/// The frames where a node shows keyframes in a block, or in the scene, with the
/// frame each is saved with, and whether it is a repeat. With `on`, they also
/// show past the block.
pub(super) fn node_keys(node: &Node, block: Option<&Block>, on: bool) -> Vec<(i32, i32, bool)> {
    let mut all: Vec<i32> = node.keys.values().flatten().map(|k| k.frame).collect();
    all.sort_unstable();
    all.dedup();
    let Some(block) = block else { return all.into_iter().map(|f| (f, f, false)).collect() };
    all.retain(|f| on || (0..block.content_length).contains(f));
    let rounds = if block.looping { block.visible_length.saturating_sub(1) / block.content_length.max(1) } else { 0 };
    let at = |round: i32, local: i32| (block.start.saturating_add(round.saturating_mul(block.content_length)).saturating_add(local), local, round > 0);
    // Enough repeats for any screen.
    (0..=rounds.min(1000)).flat_map(|r| all.iter().map(move |l| at(r, *l))).filter(|(frame, ..)| on || *frame < block.end()).collect()
}

/// The nodes that are only in the graph of a group and are animated. A group that is
/// only in the graph as well has no row, but its keyframes do.
fn in_graph<'a>(scene: &'a Scene, group: &Id) -> Vec<&'a Id> {
    let own = scene.groups.get(group).into_iter().flat_map(|g| &g.nodes);
    let all = own.flat_map(|id| if scene.groups.contains_key(id) { scene.nodes_in(id) } else { vec![id] });
    all.filter(|id| scene.nodes.get(*id).is_some_and(|n| !n.keys.is_empty())).collect()
}

impl Timeline {
    /// All rows that show, with the ones for nodes. Those come under their layer,
    /// and for the graph, after the rows of the group.
    pub(super) fn rows<'a>(&self, look: Look<'a>) -> Vec<Row<'a>> {
        let (scene, keys) = (look.scene, self.shows.keys);
        let mut out: Vec<Row> = vec![];
        // The groups whose rows these are, how deep those are, and whether they are
        // open.
        let mut within: Vec<(&Id, usize, bool)> = scene.groups.get_key_value(&Id::root()).map(|(id, _)| (id, 0, true)).into_iter().collect();
        let leave = |out: &mut Vec<Row<'a>>, (group, depth, open): (&'a Id, usize, bool)| {
            for id in if open && keys { in_graph(scene, group) } else { vec![] } {
                out.push(Row { nodes: vec![(None, id)], ..Row::new(group, label(look.registry, &scene.nodes[id]), depth) });
            }
        };
        for mut row in super::rows(scene, &self.closed) {
            while let Some(group) = within.pop_if(|(_, depth, _)| row.depth < *depth) {
                leave(&mut out, group);
            }
            within.extend(row.group.map(|open| (row.id, row.depth + 1, open)));
            let at = out.len();
            self.inside(look, &mut row, 0, None, &mut out);
            if let Some(room) = row.region {
                out[at..].iter_mut().for_each(|r| r.region = Some(room));
            }
            row.region = None;
            out.insert(at, row);
        }
        while let Some(group) = within.pop() {
            leave(&mut out, group);
        }
        out
    }

    /// Adds the rows for what is in the group that a layer shows on this frame, such as
    /// a drawing. It has layers and nodes of its own, so they aren't there while the
    /// next one shows. `layer` is a row whose frames count from `shift`.
    fn inside<'a>(&self, look: Look<'a>, layer: &mut Row<'a>, shift: i32, span: Option<(i32, i32)>, out: &mut Vec<Row<'a>>) {
        let scene = look.scene;
        let blocks = scene.layers.get(layer.id).into_iter().flat_map(|l| &l.blocks).filter_map(|b| scene.blocks.get(b));
        let groups: Vec<&Block> = blocks.filter(|b| scene.groups.contains_key(&b.places)).map(|b| &**b).collect();
        if groups.is_empty() {
            return;
        }
        let animated = |b: &&Block| scene.nodes_in(&b.places).into_iter().any(|n| scene.nodes.get(n).is_some_and(|n| !n.keys.is_empty()));
        let open = self.opened.contains(layer.id) || !self.closed.contains(layer.id) && self.shows.keys && groups.iter().any(animated);
        (layer.opens, layer.region) = (Some(open), Some(layer.id));
        if !open {
            return;
        }
        let list = |block: &'a Block, origin: i32| {
            let start = shift.saturating_add(block.start);
            let (from, to) = span.unwrap_or((i32::MIN, i32::MAX));
            let around = Around { layer: layer.id, block, shift, origin, span: (from.max(start), to.min(shift.saturating_add(block.end()))) };
            let mut rows = vec![];
            self.contents(look, &block.places, &around, layer.depth + 1, scene.groups.len() + 1, &mut rows);
            rows
        };
        if self.shows.reserve {
            layer.reserve = groups.iter().map(|b| list(b, 0).len()).max().unwrap_or(0);
        }
        let shown = look.at(layer.id, self.shown);
        if let Some(active) = scene.active_block(layer.id, shown).filter(|a| scene.groups.contains_key(&a.block.places)) {
            out.extend(list(active.block, shown.saturating_sub(active.local)));
        }
    }

    /// The rows for a group that a block places, or for one in it.
    fn contents<'a>(&self, look: Look<'a>, group: &Id, around: &Around<'a>, depth: usize, left: usize, out: &mut Vec<Row<'a>>) {
        let scene = look.scene;
        let Some(record) = scene.groups.get(group).filter(|_| left > 0) else { return };
        for row in record.rows.iter().chain(record.nodes.iter().filter(|n| scene.groups.contains_key(*n))) {
            if let Some(inner) = scene.groups.get(row) {
                let shown = !self.closed.contains(row);
                out.push(Row { group: Some(shown), shift: around.origin, ..Row::new(row, &*inner.name, depth) });
                if shown {
                    self.contents(look, row, around, depth + 1, left - 1, out);
                }
            } else if let Some(layer) = scene.layers.get(row) {
                let mut new = Row { shift: around.origin, span: Some(around.span), ..Row::new(row, &*layer.name, depth) };
                let at = out.len();
                self.inside(look, &mut new, around.origin, Some(around.span), out);
                new.region = None;
                out.insert(at, new);
            }
        }
        for id in &record.nodes {
            let Some(node) = scene.nodes.get(id) else { continue };
            // What holds the group together has no row, unless it is animated.
            if !cmd::is_composite(scene, id) || !node.keys.is_empty() {
                out.push(Row { nodes: vec![(Some(around.block), id)], shift: around.shift, ..Row::new(around.layer, label(look.registry, node), depth) });
            }
        }
    }

    pub(super) fn paint_key_row(&self, painter: &Painter, area: Rect, rect: Rect, look: Look, row: &Row) {
        let scene = look.scene;
        for (block, id) in &row.nodes {
            let Some(node) = scene.nodes.get(*id) else { continue };
            // The frames where these count.
            if let Some(block) = block {
                let across = self.x(block.start + row.shift, area) + 0.5..=self.x(block.end().saturating_add(row.shift), area) - 0.5;
                painter.rect_filled(Rect::from_x_y_ranges(across, rect.top() + 4.0..=rect.bottom() - 4.0), 4.0, NODE.gamma_multiply(0.16));
            }
            let marked = self.paint_stretches(painter, area, rect, look, id, *block, row.shift);
            let keys: Vec<_> = node_keys(node, *block, false).into_iter().map(|(frame, local, repeat)| (frame.saturating_add(row.shift), local, repeat)).collect();
            if let (Some(first), Some(last), false) = (keys.first(), keys.last(), marked) {
                let middle = |frame: i32| self.x(frame, area) + self.width / 2.0;
                painter.hline(middle(first.0)..=middle(last.0), rect.center().y, Stroke::new(1.5, NODE.gamma_multiply(0.8)));
            }
            self.paint_keys(painter, area, rect.center().y, scene, id, &keys);
        }
    }

    pub(super) fn paint_keys(&self, painter: &Painter, area: Rect, y: f32, scene: &Scene, node: &Id, keys: &[(i32, i32, bool)]) {
        for (frame, local, repeat) in keys {
            let x = self.x(*frame, area) + self.width / 2.0;
            let chosen = self.keys.contains(&(node.clone(), *local));
            let fill = if chosen { CHOSEN } else { Color32::from_white_alpha(if *repeat { 90 } else { 230 }) };
            if painter.clip_rect().x_range().contains(x) {
                let ease = ease_at(scene, node, *local).unwrap_or_default();
                paint_key(painter, pos2(x, y), 5.0, ease, fill, Stroke::new(1.0, Color32::from_black_alpha(180)));
            }
        }
    }

    /// The name of such a row. A click selects its node.
    pub(super) fn key_name(&mut self, ui: &Ui, painter: &Painter, area: Rect, rect: Rect, look: Look, row: &Row, actions: &mut Vec<Action>) {
        let Some(node) = row.node_at(self.frame) else { return };
        let sense = ui.interact(rect.intersect(area), ui.scope_id().with(("keys", row.id.as_str(), node.as_str())), Sense::click());
        let chosen = row.nodes.iter().any(|n| Some(n.1) == look.node);
        sense.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &*row.name));
        if chosen {
            painter.rect_filled(rect, 0.0, SELECTED);
            painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, theme::ACCENT);
        } else if sense.hovered() {
            painter.rect_filled(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        if sense.clicked() {
            self.select_blocks([]);
            actions.push(row.select(look.scene, node));
        }
        let left = rect.left() + 8.0 + row.depth as f32 * 14.0;
        let color = if chosen { Color32::WHITE } else { theme::WEAK };
        let at = pos2(left + 21.0, rect.center().y);
        match node_icon(look, node) {
            Some(icon) => paint_icon(painter, at, 0.5, &icon, color),
            None => paint_key(painter, at, 3.5, Ease::Sharp, Color32::TRANSPARENT, Stroke::new(1.2, color)),
        }
        let tag = look.scene.tag(node);
        if let Some(tag) = tag {
            paint_tag(painter, rect, tag);
        }
        let mut job = egui::text::LayoutJob::simple_singleline(row.name.to_string(), FontId::proportional(12.0), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - left - if tag.is_some() { 71.0 } else { 40.0 }).max(1.0));
        let text = painter.layout_job(job);
        painter.galley(pos2(left + 33.0, rect.center().y - text.size().y / 2.0), text, color);
        sense.context_menu(|ui| {
            ui.set_min_width(210.0);
            self.connect_button(ui, look, node, self.frame);
            ui.separator();
            // The drawing that it is in can have layers of its own.
            if let Some(group) = look.scene.group_of(node).filter(|g| look.scene.placed_with(g).is_some()) {
                new_rows(ui, Some(group), look.scene, actions);
                ui.separator();
            }
            tag_row(ui, look.scene, node, actions);
        });
        sense.on_hover_text("A node, with its keyframes. Click to select it");
    }
}

impl<'a> Row<'a> {
    pub(super) fn new(id: &'a Id, name: impl Into<Cow<'a, str>>, depth: usize) -> Row<'a> {
        Row { id, name: name.into(), depth, group: None, opens: None, nodes: vec![], shift: 0, span: None, region: None, reserve: 0 }
    }
    /// Selects one of its nodes.
    pub(super) fn select(&self, scene: &Scene, node: &Id) -> Action {
        Action::Inside { layer: Some(self.id.clone()).filter(|id| scene.layers.contains_key(id)), node: node.clone() }
    }
}

/// Copied keyframes.
#[derive(Default)]
pub(super) struct Copied {
    /// The node, the frame of the scene it was on, the setting, and the key.
    pub(super) keys: Vec<(Id, i32, String, Keyframe)>,
    /// The type of the first node, and what it is called. The node could be gone,
    /// or in another scene.
    kind: String,
    name: String,
    /// What was selected then.
    selected: Option<Id>,
}

/// The block and layer that show a node or the drawing around it, around a frame
/// of the scene. Without them it is only in the graph.
fn shown_by<'a>(scene: &'a Scene, node: &Id, near: impl Fn(&Block) -> bool) -> Option<(&'a Id, &'a Block)> {
    let shows = |b: &Block| b.places == *node || scene.holds(&b.places, node);
    let all = scene.layers.iter().flat_map(|(id, l)| l.blocks.iter().filter_map(move |b| Some((id, &**scene.blocks.get(b)?))));
    let mut all: Vec<_> = all.filter(|(_, b)| shows(b)).collect();
    all.sort_by_key(|(_, b)| (!near(b), b.start));
    all.first().copied()
}

/// The node that a layer shows on a frame with some type.
fn of_kind<'a>(scene: &'a Scene, layer: &Id, kind: &str, frame: i32) -> Option<&'a Id> {
    let places = &scene.active_block(layer, frame)?.block.places;
    let inside = scene.groups.get(places).into_iter().flat_map(|g| &g.nodes);
    inside.chain([places]).find_map(|id| scene.nodes.get_key_value(id).filter(|(_, n)| n.kind == kind)).map(|(id, _)| id)
}

impl Copied {
    pub(super) fn new(look: Look, keys: &HashSet<(Id, i32)>) -> Copied {
        let scene = look.scene;
        let mut out = vec![];
        for (id, local) in keys {
            let Some(node) = scene.nodes.get(id) else { continue };
            let start = shown_by(scene, id, |b| (0..b.content_length).contains(local)).map_or(0, |(_, b)| b.start);
            for (name, all) in &node.keys {
                out.extend(all.iter().filter(|k| k.frame == *local).map(|k| (id.clone(), start.saturating_add(*local), name.clone(), k.clone())));
            }
        }
        let node = out.first().and_then(|k| scene.nodes.get(&k.0));
        let (kind, name) = (node.map_or(String::new(), |n| n.kind.clone()), node.map_or(String::new(), |n| label(look.registry, n)));
        Copied { keys: out, kind, name, selected: look.selected.cloned() }
    }

    /// The change that puts them on a frame, and which keys that makes. Those of
    /// a single node can go to another one of the same type, which is selected
    /// or on the selected layer.
    pub(super) fn paste(&self, look: Look, frame: i32) -> Result<(Transaction, HashSet<(Id, i32)>), String> {
        let scene = look.scene;
        let first = self.keys.iter().map(|k| k.1).min().ok_or("Copy some keyframes first")?;
        let source = &self.keys[0].0;
        let other = if self.keys.iter().all(|k| k.0 == *source) {
            let node = look.node.filter(|id| scene.nodes.get(*id).is_some_and(|n| n.kind == self.kind));
            // One in a drawing that isn't on this frame makes way for the one that is.
            let here = |id: &&Id| shown_by(scene, id, |b| b.local_frame(frame).is_some()).is_none_or(|(layer, _)| place(look, layer, id, frame).is_some());
            let on_layer = || look.selected.and_then(|layer| of_kind(scene, layer, &self.kind, frame));
            let found = node.filter(here).or_else(on_layer).or(node);
            if found.is_none() && (look.selected != self.selected.as_ref() || !scene.nodes.contains_key(source)) {
                return Err(format!("These keyframes are for {}. Select one, or a layer that has one on this frame", self.name));
            }
            found
        } else {
            None
        };
        let (mut out, mut chosen) = (vec![], HashSet::new());
        for (id, at, name, key) in &self.keys {
            let id = other.unwrap_or(id);
            let node = scene.nodes.get(id).ok_or("The node of these keyframes was deleted")?;
            let effect = match shown_by(scene, id, |b| b.local_frame(frame).is_some()) {
                Some((layer, _)) => place(look, layer, id, frame),
                None => scene.effect_at(id, frame),
            };
            let effect = effect.ok_or_else(|| format!("{} isn't on this frame", label(look.registry, node)))?;
            if *id != *source && other.is_some() {
                // Such as a mesh with another number of points.
                let number = look.registry.numbers(&effect).iter().any(|n| *n.0 == **name);
                let list = look.registry.lists(&effect).iter().any(|(n, l)| *n == &**name && (l.is_empty() || l.len() == key.list.len()));
                if !number && !list {
                    return Err(format!("This {} is set up differently, so these keyframes don't fit", label(look.registry, node)));
                }
            }
            let local = effect.frame.saturating_add(at - first);
            out.push((id.clone(), name.clone(), Keyframe { frame: local, ..key.clone() }));
            chosen.insert((id.clone(), local));
        }
        Ok((cmd::paste_keys(scene, &out).map_err(|e| e.to_string())?, chosen))
    }
}

/// A node on a frame of the layer that shows it.
fn place<'a>(look: Look<'a>, layer: &'a Id, node: &Id, frame: i32) -> Option<Effect<'a>> {
    look.scene.effect_inside(layer, node, frame).or_else(|| look.scene.effect_at(layer, frame).filter(|e| e.id == node))
}
