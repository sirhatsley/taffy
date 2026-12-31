//! Rows for nodes that have no block of their own: those inside drawings and other
//! groups on a layer, and effects that are only in the graph.

use super::*;

/// A node on such a row, and the block that shows it. Without a block, its
/// keyframes count from the start of the scene.
pub(super) type Animated<'a> = (Option<&'a Block>, &'a Id);

impl<'a> Row<'a> {
    /// The keyframes on this row: the node, the frame of the scene, the frame
    /// that the key is saved with, and whether it is a repeat.
    pub(super) fn keys(&self, scene: &Scene) -> Vec<(&'a Id, i32, i32, bool)> {
        let one = |(block, id): &Animated<'a>| {
            let (id, keys) = (*id, scene.nodes.get(*id).map_or(vec![], |n| node_keys(n, *block, false)));
            keys.into_iter().map(move |(frame, local, repeat)| (id, frame, local, repeat))
        };
        self.nodes.iter().flat_map(one).collect()
    }
    /// The node that works on a frame, or else the first one.
    pub(super) fn node_at(&self, frame: i32) -> Option<&'a Id> {
        let here = self.nodes.iter().find(|(block, _)| block.is_none_or(|b| b.local_frame(frame).is_some()));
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

/// A row for nodes in the groups on a layer.
struct Inner<'a> {
    name: String,
    nodes: Vec<Animated<'a>>,
    /// Whether it stays when the layer is closed, because it is tagged. The layer's
    /// own row stands for the first tagged node already.
    stays: bool,
    animated: bool,
}

/// The nodes in the groups on a layer, such as drawings. Every drawing has nodes of
/// its own, and the same part of each shares a row. The composites that hold the
/// groups together have none, unless something about them is special.
fn in_layer<'a>(look: Look<'a>, layer: &'a Id) -> Vec<Inner<'a>> {
    let scene = look.scene;
    let mut blocks: Vec<&Block> = scene.layers.get(layer).into_iter().flat_map(|l| &l.blocks).filter_map(|b| scene.blocks.get(b)).map(|b| &**b).collect();
    blocks.sort_by_key(|b| b.start);
    let mut out: Vec<((String, usize), Inner)> = vec![];
    for block in blocks.into_iter().filter(|b| scene.groups.contains_key(&b.places)) {
        let main = scene.main_node(&block.places);
        let mut seen: Vec<String> = vec![];
        for id in scene.nodes_in(&block.places) {
            let Some(node) = scene.nodes.get(id) else { continue };
            // The second node of a type in one drawing gets a second row.
            let key = (node.part(), seen.iter().filter(|k| **k == node.part()).count());
            seen.push(node.part());
            let (stays, animated) = (node.tag.is_some() && main != Some(id), !node.keys.is_empty());
            let role = look.registry.get(&node.kind, node.kind_version).map(|t| t.role());
            if role == Some(Role::Composite) && !stays && !animated {
                continue;
            }
            match out.iter_mut().find(|r| r.0 == key) {
                Some((_, row)) => {
                    row.nodes.push((Some(block), id));
                    row.stays |= stays;
                    row.animated |= animated;
                }
                None => out.push((key, Inner { name: label(look.registry, node), nodes: vec![(Some(block), id)], stays, animated })),
            }
        }
    }
    out.into_iter().map(|r| r.1).collect()
}

/// The nodes that are only in the graph of a group and have a row: the animated
/// ones, if `keys`, and the tagged ones. A closed group only has the tagged ones,
/// with those of the groups inside that don't show.
fn in_graph<'a>(scene: &'a Scene, group: &Id, open: bool, keys: bool, left: usize) -> Vec<&'a Id> {
    let Some(record) = scene.groups.get(group).filter(|_| left > 0) else { return vec![] };
    let shows = |n: &Node| n.tag.is_some() || open && keys && !n.keys.is_empty();
    let mut out: Vec<&Id> = record.nodes.iter().filter(|id| scene.nodes.get(*id).is_some_and(|n| shows(n))).collect();
    // A group that is only in the graph has no row, but its keyframes do.
    let free = record.nodes.iter().filter(|id| open && keys && scene.groups.contains_key(id));
    out.extend(free.flat_map(|id| scene.nodes_in(id)).filter(|id| scene.nodes.get(*id).is_some_and(|n| !n.keys.is_empty())));
    if !open {
        out.extend(record.rows.iter().filter(|r| !scene.is_tagged(r)).flat_map(|r| in_graph(scene, r, false, keys, left - 1)));
    }
    out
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
            for id in in_graph(scene, group, open, keys, scene.groups.len() + 1) {
                out.push(Row { nodes: vec![(None, id)], ..Row::new(group, label(look.registry, &scene.nodes[id]), depth) });
            }
        };
        for mut row in super::rows(scene, &self.closed) {
            while let Some(group) = within.pop_if(|(_, depth, _)| row.depth < *depth) {
                leave(&mut out, group);
            }
            let (id, depth) = (row.id, row.depth + 1);
            within.extend(row.group.map(|open| (id, depth, open)));
            let inner = in_layer(look, id);
            let open = self.opened.contains(id) || !self.closed.contains(id) && keys && inner.iter().any(|r| r.animated);
            if !inner.is_empty() {
                row.opens = Some(open);
            }
            out.push(row);
            out.extend(inner.into_iter().filter(|r| r.stays || open).map(|r| Row { nodes: r.nodes, ..Row::new(id, r.name, depth) }));
        }
        while let Some(group) = within.pop() {
            leave(&mut out, group);
        }
        out
    }

    pub(super) fn paint_key_row(&self, painter: &Painter, area: Rect, rect: Rect, look: Look, row: &Row) {
        let scene = look.scene;
        for (block, id) in &row.nodes {
            let Some(node) = scene.nodes.get(*id) else { continue };
            // The frames where these count.
            if let Some(block) = block {
                let across = self.x(block.start, area) + 0.5..=self.x(block.end(), area) - 0.5;
                painter.rect_filled(Rect::from_x_y_ranges(across, rect.top() + 4.0..=rect.bottom() - 4.0), 4.0, NODE.gamma_multiply(0.16));
            }
            let keys = node_keys(node, *block, false);
            if let (Some(first), Some(last)) = (keys.first(), keys.last()) {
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
            if area.x_range().contains(x) {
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
            tag_row(ui, look.scene, node, actions);
        });
        sense.on_hover_text("A node, with its keyframes. Click to select it");
    }
}

impl<'a> Row<'a> {
    pub(super) fn new(id: &'a Id, name: impl Into<Cow<'a, str>>, depth: usize) -> Row<'a> {
        Row { id, name: name.into(), depth, group: None, opens: None, nodes: vec![] }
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
