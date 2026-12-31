//! Where the panels are, and the named workspaces that remember it. Nothing here
//! draws anything: see `dock.rs` for that.

use eframe::egui::{Rect, Vec2, pos2, vec2};
use studio_model::json::{self, Fields, Object, Value};

/// Between things that can be resized.
pub const GAP: f32 = 4.0;
/// Between things that can't.
const LINE: f32 = 1.0;
/// The part of a group that a new neighbor gets.
const HALF: f32 = 0.5;
/// The part of the picture, or of the whole window, that a new neighbor gets.
const LESS: f32 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Panel {
    /// Always there, and without a tab.
    Picture,
    /// Bars have one height, always show, and are only above or below others.
    Tools,
    Playback,
    Timeline,
    Graph,
    Color,
    Brushes,
    Functions,
    Library,
    Groups,
    Properties,
    Exposure,
    Drawings,
    Notes,
    History,
}

impl Panel {
    #[cfg(test)]
    pub const ALL: [Panel; 15] = {
        use Panel::*;
        [Picture, Tools, Playback, Timeline, Graph, Color, Functions, Library, Groups, Properties, Exposure, Drawings, Notes, History, Brushes]
    };
    /// The ones that are always there.
    const ALWAYS: [Panel; 3] = [Panel::Picture, Panel::Tools, Panel::Playback];
    /// The ones that can be closed, float, and share a place. In the order of the
    /// Window menu.
    pub const FREE: [Panel; 12] = {
        use Panel::*;
        [Timeline, Functions, Exposure, Graph, Library, Groups, Properties, Brushes, Color, Drawings, Notes, History]
    };

    /// The name in files.
    pub fn name(self) -> &'static str {
        match self {
            Panel::Picture => "picture",
            Panel::Tools => "tools",
            Panel::Playback => "playback",
            Panel::Timeline => "timeline",
            Panel::Graph => "graph",
            Panel::Color => "color",
            Panel::Brushes => "brushes",
            Panel::Functions => "functions",
            Panel::Library => "library",
            Panel::Groups => "groups",
            Panel::Properties => "properties",
            Panel::Exposure => "exposure",
            Panel::Drawings => "drawings",
            Panel::Notes => "notes",
            Panel::History => "history",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Panel::Picture => "Picture",
            Panel::Tools => "Tools",
            Panel::Playback => "Playback",
            Panel::Timeline => "Timeline",
            Panel::Graph => "Graph",
            Panel::Color => "Color",
            Panel::Brushes => "Brushes",
            Panel::Functions => "Function Editor",
            Panel::Library => "Node Library",
            Panel::Groups => "Node Groups",
            Panel::Properties => "Properties",
            Panel::Exposure => "X-Sheet",
            Panel::Drawings => "Drawings",
            Panel::Notes => "Notes",
            Panel::History => "History",
        }
    }
    /// What it is for, in the Window menu.
    pub fn hint(self) -> &'static str {
        match self {
            Panel::Picture | Panel::Tools | Panel::Playback => "",
            Panel::Timeline => "Layers, blocks and keyframes",
            Panel::Graph => "How nodes are connected",
            Panel::Color => "The color of the tool in use",
            Panel::Brushes => "Brushes to pick, change and save, with all of their settings",
            Panel::Functions => "Animated settings as curves, and formulas",
            Panel::Library => "Every node there is. Drag one into the graph or onto the timeline",
            Panel::Groups => "Presets and the groups of this scene, to add, update and organize",
            Panel::Properties => "The settings of the selected node",
            Panel::Exposure => "Which drawing shows on each frame, from top to bottom",
            Panel::Drawings => "The drawings of the selected layer, to use them again, copy or rename them",
            Panel::Notes => "What still has to be done, and on which frame",
            Panel::History => "What was done, to go back to any step",
        }
    }
    pub fn is_bar(self) -> bool {
        matches!(self, Panel::Tools | Panel::Playback)
    }
    pub fn is_free(self) -> bool {
        Panel::FREE.contains(&self)
    }
    /// The height of a bar.
    fn height(self) -> f32 {
        if self == Panel::Tools { 38.0 } else { 40.0 }
    }
    fn least(self) -> Vec2 {
        if self == Panel::Picture { vec2(160.0, 120.0) } else { vec2(180.0, 110.0) }
    }
    /// The panels that it opens beside, as another tab, if one of them is there.
    fn friends(self) -> &'static [Panel] {
        use Panel::*;
        match self {
            Functions => &[Timeline],
            // Not with the graph, since things are dragged there.
            Library => &[Groups],
            Groups => &[Library],
            Properties | Exposure | Drawings | Notes | History | Color | Brushes => &[Color, Brushes, Properties, Drawings, Exposure, Notes, History],
            Picture | Tools | Playback | Timeline | Graph => &[],
        }
    }
    /// How large it starts when it floats.
    pub fn floating_size(self) -> Vec2 {
        match self {
            Panel::Timeline => vec2(760.0, 280.0),
            Panel::Graph => vec2(560.0, 420.0),
            Panel::Functions => vec2(780.0, 340.0),
            _ => vec2(280.0, 460.0),
        }
    }
}

/// Panels that share a place. One of them shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub panels: Vec<Panel>,
    pub shown: usize,
}

impl Group {
    pub fn of(panel: Panel) -> Group {
        Group { panels: vec![panel], shown: 0 }
    }
    pub fn panel(&self) -> Panel {
        self.panels[self.shown.min(self.panels.len() - 1)]
    }
    pub fn is_bar(&self) -> bool {
        self.panels[0].is_bar()
    }

    fn remove(&mut self, gone: &[Panel]) {
        let shown = self.panel();
        let before = self.panels[..self.shown.min(self.panels.len())].iter().filter(|p| !gone.contains(p)).count();
        self.panels.retain(|p| !gone.contains(p));
        self.shown = self.panels.iter().position(|p| *p == shown).unwrap_or(before.min(self.panels.len().saturating_sub(1)));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Group(Group),
    /// Beside each other if `across`, and otherwise below each other. The
    /// numbers are shares of the room, which bars don't use.
    Split { across: bool, parts: Vec<(f32, Place)> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Float {
    pub group: Group,
    /// From the corner of the area for panels, in points.
    pub at: Vec2,
    pub size: Vec2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub main: Place,
    pub floats: Vec<Float>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    fn across(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
    fn first(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }
}

/// Where something is dropped. A group is known by one of its panels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Beside(Panel, Side),
    /// In the group with this panel, before another one of its tabs, or last.
    Into(Panel, Option<Panel>),
    /// Along the whole side of the window.
    Edge(Side),
    Float { at: Vec2, size: Vec2 },
}

/// The line between two neighbors.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// The way to the split, and then which of its parts is before the line.
    pub path: Vec<usize>,
    pub after: usize,
    pub across: bool,
    pub rect: Rect,
    pub moves: bool,
}

/// Where everything is, for some room.
#[derive(Default)]
pub struct Arranged {
    pub groups: Vec<(Group, Rect)>,
    pub dividers: Vec<Divider>,
}

impl Place {
    fn only_bars(&self) -> bool {
        match self {
            Place::Group(g) => g.is_bar(),
            Place::Split { parts, .. } => parts.iter().all(|p| p.1.only_bars()),
        }
    }

    fn groups<'a>(&'a self, out: &mut Vec<&'a Group>) {
        match self {
            Place::Group(g) => out.push(g),
            Place::Split { parts, .. } => parts.iter().for_each(|p| p.1.groups(out)),
        }
    }
    fn groups_mut<'a>(&'a mut self, out: &mut Vec<&'a mut Group>) {
        match self {
            Place::Group(g) => out.push(g),
            Place::Split { parts, .. } => parts.iter_mut().for_each(|p| p.1.groups_mut(out)),
        }
    }

    fn each_share(&mut self, f: &mut impl FnMut(&mut f32)) {
        if let Place::Split { parts, .. } = self {
            for (share, place) in parts {
                f(share);
                place.each_share(f);
            }
        }
    }
    /// Takes over sizes, as far as both are split the same way.
    fn take_shares(&mut self, from: &Place) {
        if let (Place::Split { across, parts }, Place::Split { across: other, parts: from }) = (self, from)
            && across == other
            && parts.len() == from.len()
        {
            for (part, from) in parts.iter_mut().zip(from) {
                part.0 = from.0;
                part.1.take_shares(&from.1);
            }
        }
    }

    /// The least room it needs.
    fn least(&self) -> Vec2 {
        match self {
            Place::Group(g) if g.is_bar() => vec2(0.0, g.panels[0].height()),
            Place::Group(g) => g.panels.iter().fold(Vec2::ZERO, |most, p| most.max(p.least())),
            Place::Split { across, parts } => {
                let all = parts.iter().map(|p| p.1.least());
                let gaps = GAP * (parts.len() - 1) as f32;
                if *across {
                    all.fold(vec2(gaps, 0.0), |sum, n| vec2(sum.x + n.x, sum.y.max(n.y)))
                } else {
                    all.fold(vec2(0.0, gaps), |sum, n| vec2(sum.x.max(n.x), sum.y + n.y))
                }
            }
        }
    }

    /// Whether something with a size of its own is on both sides of a line.
    fn moves(parts: &[(f32, Place)], after: usize) -> bool {
        let fluid = |parts: &[(f32, Place)]| parts.iter().any(|p| !p.1.only_bars());
        fluid(&parts[..=after]) && fluid(&parts[after + 1..])
    }

    /// The size of each part along the split.
    fn sizes(across: bool, parts: &[(f32, Place)], room: Rect) -> Vec<f32> {
        let gaps: f32 = (0..parts.len() - 1).map(|i| if Place::moves(parts, i) { GAP } else { LINE }).sum();
        let least = |p: &Place| if across { p.least().x } else { p.least().y };
        let bars: f32 = parts.iter().filter(|p| p.1.only_bars()).map(|p| least(&p.1)).sum();
        let total = if across { room.width() } else { room.height() };
        let fluid: Vec<(f32, f32)> = parts.iter().filter(|p| !p.1.only_bars()).map(|p| (p.0, least(&p.1))).collect();
        let mut shares = share(total - gaps - bars, &fluid).into_iter();
        parts.iter().map(|p| if p.1.only_bars() { least(&p.1) } else { shares.next().unwrap_or(0.0) }).collect()
    }

    fn arrange(&self, room: Rect, path: &mut Vec<usize>, out: &mut Arranged) {
        let (across, parts) = match self {
            Place::Group(g) => return out.groups.push((g.clone(), room)),
            Place::Split { across, parts } => (*across, parts),
        };
        let mut at = if across { room.left() } else { room.top() };
        let part = |from: f32, to: f32| {
            if across { Rect::from_min_max(pos2(from, room.top()), pos2(to, room.bottom())) } else { Rect::from_min_max(pos2(room.left(), from), pos2(room.right(), to)) }
        };
        let end = if across { room.right() } else { room.bottom() };
        for (i, ((_, place), size)) in parts.iter().zip(Place::sizes(across, parts, room)).enumerate() {
            // Whole points keep lines and letters sharp.
            let last = i + 1 == parts.len();
            let to = if last { end } else { (at + size).round() }.max(at);
            path.push(i);
            place.arrange(part(at, to), path, out);
            path.pop();
            if !last {
                let moves = Place::moves(parts, i);
                at = to + if moves { GAP } else { LINE };
                out.dividers.push(Divider { path: path.clone(), after: i, across, rect: part(to, at), moves });
            }
        }
    }

    fn at_mut(&mut self, path: &[usize]) -> Option<&mut Place> {
        let Some((first, rest)) = path.split_first() else { return Some(self) };
        match self {
            Place::Group(_) => None,
            Place::Split { parts, .. } => parts.get_mut(*first)?.1.at_mut(rest),
        }
    }

    /// Puts a group beside the one with a panel. Gives it back if there is none.
    fn beside(&mut self, near: Panel, side: Side, new: Group) -> Option<Group> {
        let is_near = |p: &Place| matches!(p, Place::Group(g) if g.panels.contains(&near));
        let part = if near == Panel::Picture { LESS } else { HALF };
        if is_near(self) {
            let old = std::mem::replace(self, Place::Group(new.clone()));
            let mut parts = vec![(1.0 - part, old), (part, Place::Group(new))];
            if side.first() {
                parts.reverse();
            }
            *self = Place::Split { across: side.across(), parts };
            return None;
        }
        let Place::Split { across, parts } = self else { return Some(new) };
        if *across == side.across()
            && let Some(i) = parts.iter().position(|p| is_near(&p.1))
        {
            let sum: f32 = parts.iter().filter(|p| !p.1.only_bars()).map(|p| p.0).sum();
            let own = if near.is_bar() { sum * LESS } else { parts[i].0 * part };
            if !near.is_bar() && !new.is_bar() {
                parts[i].0 -= own;
            }
            parts.insert(i + usize::from(!side.first()), (own, Place::Group(new)));
            return None;
        }
        let mut new = new;
        for (_, place) in parts {
            new = place.beside(near, side, new)?;
        }
        Some(new)
    }

    /// Removes what is empty, joins splits in the same direction, and keeps bars
    /// from being beside something. Returns none if nothing is left.
    fn tidy(self) -> Option<Place> {
        let (across, parts) = match self {
            Place::Group(g) => return (!g.panels.is_empty()).then_some(Place::Group(g)),
            Place::Split { across, parts } => (across, parts),
        };
        let mut flat: Vec<(f32, Place)> = vec![];
        for (weight, place) in parts {
            match place.tidy() {
                Some(Place::Split { across: same, parts }) if same == across => {
                    let sum: f32 = parts.iter().filter(|p| !p.1.only_bars()).map(|p| p.0).sum();
                    flat.extend(parts.into_iter().map(|(w, p)| (w / sum.max(1e-6) * weight, p)));
                }
                Some(place) => flat.push((weight, place)),
                None => {}
            }
        }
        if across {
            // Bars that are alone in a column go below their neighbor.
            while flat.len() > 1
                && let Some(i) = flat.iter().position(|p| p.1.only_bars())
            {
                let bars = flat.remove(i).1;
                let near = i.saturating_sub(1);
                let old = std::mem::replace(&mut flat[near].1, Place::Group(Group { panels: vec![], shown: 0 }));
                flat[near].1 = Place::Split { across: false, parts: vec![(1.0, old), (0.0, bars)] }.tidy()?;
            }
        }
        if flat.len() < 2 {
            return flat.pop().map(|p| p.1);
        }
        Some(Place::Split { across, parts: flat })
    }

    fn read(v: Value) -> json::Result<Place> {
        let mut f = Fields::new(v)?;
        let Some(parts) = f.optional("parts") else { return Ok(Place::Group(read_group(&mut f)?)) };
        let part = |v: Value| {
            let mut f = Fields::new(v)?;
            Ok((f.read("share", |v| v.as_float())?, f.read("place", Place::read)?))
        };
        let parts: Vec<(f32, Place)> = json::list_owned(parts, part)?;
        if parts.is_empty() || parts.iter().any(|p| !(p.0.is_finite() && p.0 >= 0.0)) {
            return json::err("a split needs parts");
        }
        Ok(Place::Split { across: f.read("across", |v| v.as_bool())?, parts })
    }
    fn write(&self) -> Value {
        match self {
            Place::Group(g) => Value::Object(write_group(g)),
            Place::Split { across, parts } => {
                let part = |(share, place): &(f32, Place)| Value::Object(vec![("share".into(), Value::float(*share)), ("place".into(), place.write())]);
                Value::Object(vec![("across".into(), Value::Bool(*across)), ("parts".into(), Value::Array(parts.iter().map(part).collect()))])
            }
        }
    }
}

/// Divides room by weight, where everything gets at least its least. Without
/// enough room for that, everything shrinks alike.
fn share(room: f32, parts: &[(f32, f32)]) -> Vec<f32> {
    let room = room.max(0.0);
    let least: f32 = parts.iter().map(|p| p.1).sum();
    if least >= room {
        return parts.iter().map(|p| p.1 * room / least.max(1.0)).collect();
    }
    let mut fixed = vec![false; parts.len()];
    loop {
        let rest = || parts.iter().zip(&fixed).filter(|(_, fixed)| !**fixed);
        let left = room - parts.iter().zip(&fixed).filter(|(_, fixed)| **fixed).map(|(p, _)| p.1).sum::<f32>();
        let (sum, count) = (rest().map(|(p, _)| p.0).sum::<f32>(), rest().count().max(1) as f32);
        let size = |p: &(f32, f32)| if sum > 1e-6 { left * p.0 / sum } else { left / count };
        let small: Vec<usize> = (0..parts.len()).filter(|i| !fixed[*i] && size(&parts[*i]) < parts[*i].1).collect();
        if small.is_empty() {
            return parts.iter().zip(&fixed).map(|(p, fixed)| if *fixed { p.1 } else { size(p) }).collect();
        }
        small.into_iter().for_each(|i| fixed[i] = true);
    }
}

fn read_group(f: &mut Fields) -> json::Result<Group> {
    // Panels that a newer version has are left out.
    let names = f.read("panels", |v| json::list(&v, |n| n.as_str().map(String::from)))?;
    let panels: Vec<Panel> = names.iter().filter_map(|n| Panel::ALWAYS.into_iter().chain(Panel::FREE).find(|p| p.name() == n)).collect();
    let shown: usize = f.read_or("shown", 0, |v| v.as_int())?;
    Ok(Group { shown: shown.min(panels.len().saturating_sub(1)), panels })
}
fn write_group(g: &Group) -> Object {
    let names = g.panels.iter().map(|p| Value::text(p.name())).collect();
    vec![("panels".into(), Value::Array(names)), ("shown".into(), Value::int(g.shown as i64))]
}

fn one(panel: Panel) -> Place {
    Place::Group(Group::of(panel))
}
fn split(across: bool, parts: Vec<(f32, Place)>) -> Place {
    Place::Split { across, parts }
}

impl Layout {
    /// The workspaces that are always there.
    fn built_in(name: &str) -> Option<Layout> {
        use Panel::*;
        let rows = |rest: Vec<(f32, Place)>| Layout { main: split(false, [(0.0, one(Tools))].into_iter().chain(rest).collect()), floats: vec![] };
        let several = |panels: &[Panel]| Place::Group(Group { panels: panels.to_vec(), shown: 0 });
        Some(match name {
            "Animation" => rows(vec![
                (0.65, split(true, vec![(0.58, one(Picture)), (0.42, several(&[Graph, Properties, Notes]))])),
                (0.0, one(Playback)),
                (0.35, several(&[Timeline, Functions, Exposure])),
            ]),
            "Drawing" => {
                let side = split(false, vec![(0.38, one(Brushes)), (0.62, several(&[Color, Drawings, Exposure]))]);
                rows(vec![(0.74, split(true, vec![(0.78, one(Picture)), (0.22, side)])), (0.0, one(Playback)), (0.26, several(&[Timeline, Graph]))])
            }
            "Nodes" => {
                let side = split(false, vec![(0.45, one(Picture)), (0.55, several(&[Properties, Color]))]);
                let library = several(&[Library, Groups]);
                rows(vec![(0.74, split(true, vec![(0.17, library), (0.52, one(Graph)), (0.31, side)])), (0.0, one(Playback)), (0.26, several(&[Timeline, Functions]))])
            }
            "Motion" => rows(vec![
                (0.48, split(true, vec![(0.62, one(Picture)), (0.38, several(&[Properties, Graph]))])),
                (0.0, one(Playback)),
                (0.32, one(Functions)),
                (0.2, one(Timeline)),
            ]),
            _ => return None,
        })
    }

    pub fn groups(&self) -> Vec<&Group> {
        let mut out = vec![];
        self.main.groups(&mut out);
        out.extend(self.floats.iter().map(|f| &f.group));
        out
    }
    fn group_mut(&mut self, panel: Panel) -> Option<&mut Group> {
        let mut all = vec![];
        self.main.groups_mut(&mut all);
        all.extend(self.floats.iter_mut().map(|f| &mut f.group));
        all.into_iter().find(|g| g.panels.contains(&panel))
    }

    /// Whether it is somewhere, even if another tab is in front.
    pub fn has(&self, panel: Panel) -> bool {
        self.groups().iter().any(|g| g.panels.contains(&panel))
    }
    pub fn shows(&self, panel: Panel) -> bool {
        self.groups().iter().any(|g| g.panel() == panel)
    }
    /// Only a few panels, without any tabs behind others.
    #[cfg(test)]
    pub fn simple() -> Layout {
        use Panel::*;
        let main = vec![(0.0, one(Tools)), (0.65, split(true, vec![(0.58, one(Picture)), (0.42, one(Graph))])), (0.0, one(Playback)), (0.35, one(Timeline))];
        Layout { main: split(false, main), floats: vec![] }
    }
    #[cfg(test)]
    pub fn floats(&self, panel: Panel) -> bool {
        self.floats.iter().any(|f| f.group.panels.contains(&panel))
    }

    /// Brings a panel to the front of its group.
    pub fn show(&mut self, panel: Panel) {
        if let Some(group) = self.group_mut(panel) {
            group.shown = group.panels.iter().position(|p| *p == panel).unwrap_or(0);
        }
    }

    pub fn close(&mut self, panels: &[Panel]) {
        let gone: Vec<Panel> = panels.iter().copied().filter(|p| p.is_free()).collect();
        self.take(&gone);
    }
    fn take(&mut self, gone: &[Panel]) {
        let mut all = vec![];
        self.main.groups_mut(&mut all);
        all.into_iter().filter(|g| !g.panels.is_empty()).for_each(|g| g.remove(gone));
        self.floats.iter_mut().for_each(|f| f.group.remove(gone));
        self.floats.retain(|f| !f.group.panels.is_empty());
        self.tidy();
    }
    fn tidy(&mut self) {
        // The picture is always there, so there is always something left.
        self.main = std::mem::replace(&mut self.main, one(Panel::Picture)).tidy().unwrap_or(one(Panel::Picture));
    }

    /// Opens a panel where it usually is.
    pub fn open(&mut self, panel: Panel) {
        if !panel.is_free() || self.has(panel) {
            return self.show(panel);
        }
        let friend = panel.friends().iter().copied().find(|p| *p != panel && self.has(*p));
        let target = match (friend, panel) {
            (Some(friend), _) => Target::Into(friend, None),
            (_, Panel::Timeline | Panel::Functions) => Target::Edge(Side::Bottom),
            (_, Panel::Library | Panel::Groups) => Target::Beside(Panel::Picture, Side::Left),
            _ => Target::Beside(Panel::Picture, Side::Right),
        };
        self.put(Group::of(panel), target);
    }

    /// Opens a panel where it was before it was closed. Returns false if things
    /// have moved since: `before` and `after` are what closing it changed.
    pub fn reopen(&mut self, panel: Panel, before: &Layout, after: &Layout) -> bool {
        if after.plain() != self.plain() {
            return false;
        }
        // What was resized meanwhile stays that way.
        let now = std::mem::replace(self, before.clone());
        self.main.take_shares(&now.main);
        for float in &mut self.floats {
            let same = now.floats.iter().find(|f| f.group.panels.iter().any(|p| float.group.panels.contains(p)));
            (float.at, float.size) = same.map_or((float.at, float.size), |f| (f.at, f.size));
        }
        self.show(panel);
        true
    }
    /// Only what is where, without sizes.
    fn plain(&self) -> Layout {
        let mut out = self.clone();
        out.main.each_share(&mut |share| *share = 0.0);
        let mut all = vec![];
        out.main.groups_mut(&mut all);
        all.into_iter().for_each(|g| g.shown = 0);
        out.floats.iter_mut().for_each(|f| (f.group.shown, f.at, f.size) = (0, Vec2::ZERO, Vec2::ZERO));
        out
    }

    /// Moves panels that share a group somewhere else. Does nothing if that
    /// isn't possible.
    pub fn move_to(&mut self, group: Group, target: Target) {
        let mut target = target;
        if let Target::Beside(near, _) | Target::Into(near, _) = &mut target
            && group.panels.contains(near)
        {
            // Beside what is left of its own group.
            let own = self.group_mut(*near).map(|g| g.panels.clone()).unwrap_or_default();
            let Some(other) = own.into_iter().find(|p| !group.panels.contains(p)) else { return };
            *near = other;
        }
        if !self.can(&group, target) {
            return;
        }
        self.take(&group.panels);
        self.put(group, target);
    }

    fn can(&self, group: &Group, target: Target) -> bool {
        let bar = group.is_bar();
        match target {
            _ if group.panels.contains(&Panel::Picture) => false,
            Target::Beside(near, side) => !side.across() || !bar && !near.is_bar(),
            Target::Into(near, _) => !bar && near.is_free(),
            Target::Edge(side) => !bar || !side.across(),
            Target::Float { .. } => !bar,
        }
    }

    fn put(&mut self, group: Group, target: Target) {
        match target {
            Target::Beside(near, side) => {
                let lost = self.main.beside(near, side, group);
                debug_assert!(lost.is_none());
            }
            Target::Into(near, before) => {
                let Some(into) = self.group_mut(near) else { return };
                let at = before.and_then(|b| into.panels.iter().position(|p| *p == b)).unwrap_or(into.panels.len());
                into.shown = at + group.shown.min(group.panels.len() - 1);
                into.panels.splice(at..at, group.panels);
            }
            Target::Edge(side) => {
                let old = std::mem::replace(&mut self.main, one(Panel::Picture));
                let mut parts = vec![(1.0 - LESS, old), (LESS, Place::Group(group))];
                if side.first() {
                    parts.reverse();
                }
                self.main = split(side.across(), parts);
            }
            Target::Float { at, size } => self.floats.push(Float { group, at, size }),
        }
        self.tidy();
    }

    pub fn arrange(&self, room: Rect) -> Arranged {
        let mut out = Arranged::default();
        self.main.arrange(room, &mut vec![], &mut out);
        out
    }

    /// The sizes of what a line resizes: the nearest parts that aren't bars.
    pub fn sizes(&mut self, divider: &Divider, room: Rect) -> Option<(f32, f32)> {
        let (sizes, a, b) = self.beside_line(divider, room)?;
        Some((sizes[a], sizes[b]))
    }
    /// Gives the part before a line a new size, if there is room.
    pub fn resize(&mut self, divider: &Divider, room: Rect, size: f32) {
        let Some((sizes, a, b)) = self.beside_line(divider, room) else { return };
        let Some(Place::Split { across, parts }) = self.main.at_mut(&divider.path) else { return };
        let least = |i: usize| if *across { parts[i].1.least().x } else { parts[i].1.least().y };
        let both = sizes[a] + sizes[b];
        let (low, high) = (least(a), both - least(b));
        if low > high {
            return;
        }
        parts.iter_mut().zip(&sizes).for_each(|(p, size)| p.0 = if p.1.only_bars() { 0.0 } else { *size });
        parts[a].0 = size.clamp(low, high);
        parts[b].0 = both - parts[a].0;
        let sum: f32 = parts.iter().map(|p| p.0).sum();
        parts.iter_mut().for_each(|p| p.0 /= sum);
    }
    fn beside_line(&mut self, divider: &Divider, room: Rect) -> Option<(Vec<f32>, usize, usize)> {
        let mut at = room;
        for depth in 0..divider.path.len() {
            let Some(Place::Split { across, parts }) = self.main.at_mut(&divider.path[..depth]) else { return None };
            let sizes = Place::sizes(*across, parts, at);
            let size = *sizes.get(divider.path[depth])?;
            // Only the size matters here.
            at = Rect::from_min_size(at.min, if *across { vec2(size, at.height()) } else { vec2(at.width(), size) });
        }
        let Some(Place::Split { across, parts }) = self.main.at_mut(&divider.path) else { return None };
        let fluid = |i: &usize| !parts[*i].1.only_bars();
        let a = (0..=divider.after.min(parts.len() - 1)).rev().find(fluid)?;
        let b = (divider.after + 1..parts.len()).find(fluid)?;
        Some((Place::sizes(*across, parts, at), a, b))
    }

    /// Whether every panel is there at most once, and what always shows is there.
    fn is_valid(&self) -> bool {
        let groups = self.groups();
        let all: Vec<Panel> = groups.iter().flat_map(|g| g.panels.clone()).collect();
        let count = |panel: Panel| all.iter().filter(|p| **p == panel).count();
        let mut docked = vec![];
        self.main.groups(&mut docked);
        let always = |p: Panel| docked.iter().any(|g| g.panels == [p]);
        Panel::ALWAYS.into_iter().chain(Panel::FREE).all(|p| if p.is_free() { count(p) <= 1 } else { count(p) == 1 && always(p) })
            && self.floats.iter().all(|f| [f.at.x, f.at.y, f.size.x, f.size.y].iter().all(|n| n.is_finite()))
    }

    fn read(v: Value) -> json::Result<Layout> {
        let mut f = Fields::new(v)?;
        let float = |v: Value| {
            let mut f = Fields::new(v)?;
            let pair = |v: Value| -> json::Result<Vec2> {
                let all = json::list(&v, |n| n.as_float())?;
                <[f32; 2]>::try_from(all).map(Vec2::from).or_else(|_| json::err("expected two numbers"))
            };
            Ok(Float { at: f.read("at", pair)?, size: f.read("size", pair)?, group: read_group(&mut f)? })
        };
        let mut out = Layout { main: f.read("main", Place::read)?, floats: f.read_or("floating", vec![], |v| json::list_owned(v, float))? };
        out.floats.retain(|f| !f.group.panels.is_empty());
        out.tidy();
        if out.is_valid() { Ok(out) } else { json::err("the panels don't fit together") }
    }
    fn write(&self) -> Value {
        let float = |f: &Float| {
            let mut out = write_group(&f.group);
            let pair = |v: Vec2| Value::Array(vec![Value::float(v.x), Value::float(v.y)]);
            out.extend([("at".into(), pair(f.at)), ("size".into(), pair(f.size))]);
            Value::Object(out)
        };
        Value::Object(vec![("main".into(), self.main.write()), ("floating".into(), Value::Array(self.floats.iter().map(float).collect()))])
    }
}

const BUILT_IN: [&str; 4] = ["Animation", "Drawing", "Nodes", "Motion"];

/// A named arrangement of panels. Changes stay with it until it is reset.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub name: String,
    pub layout: Layout,
    /// What resetting goes back to. Built-in ones have that in the program.
    saved: Option<Layout>,
}

impl Workspace {
    pub fn is_built_in(&self) -> bool {
        self.saved.is_none()
    }
    fn original(&self) -> Option<Layout> {
        self.saved.clone().or_else(|| Layout::built_in(&self.name))
    }
    /// Whether anything was moved since it was saved.
    pub fn is_changed(&self) -> bool {
        self.original().is_some_and(|o| o != self.layout)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspaces {
    /// The built-in ones come first.
    all: Vec<Workspace>,
    current: usize,
}

impl Default for Workspaces {
    fn default() -> Workspaces {
        let all = BUILT_IN.iter().filter_map(|name| Some(Workspace { name: name.to_string(), layout: Layout::built_in(name)?, saved: None }));
        Workspaces { all: all.collect(), current: 0 }
    }
}

impl Workspaces {
    pub fn all(&self) -> &[Workspace] {
        &self.all
    }
    pub fn index(&self) -> usize {
        self.current
    }
    pub fn current(&self) -> &Workspace {
        &self.all[self.current]
    }
    pub fn layout(&mut self) -> &mut Layout {
        &mut self.all[self.current].layout
    }
    pub fn choose(&mut self, index: usize) {
        self.current = index.min(self.all.len() - 1);
    }
    pub fn reset(&mut self) {
        if let Some(original) = self.current().original() {
            *self.layout() = original;
        }
    }
    /// Makes the way things are now what resetting goes back to.
    pub fn save(&mut self) {
        let now = &mut self.all[self.current];
        if now.saved.is_some() {
            now.saved = Some(now.layout.clone());
        }
    }
    /// Whether a new workspace, or this one with `renaming`, can have a name.
    pub fn is_free(&self, name: &str, renaming: bool) -> bool {
        let taken = self.all.iter().enumerate().any(|(i, w)| w.name.eq_ignore_ascii_case(name.trim()) && !(renaming && i == self.current));
        !name.trim().is_empty() && !taken
    }
    /// Keeps the way things are now as a new workspace. The one that was open
    /// goes back to how it was saved.
    pub fn add(&mut self, name: &str) {
        if self.is_free(name, false) {
            let layout = self.current().layout.clone();
            self.reset();
            self.all.push(Workspace { name: name.trim().into(), saved: Some(layout.clone()), layout });
            self.current = self.all.len() - 1;
        }
    }
    pub fn rename(&mut self, name: &str) {
        if self.is_free(name, true) && !self.current().is_built_in() {
            self.all[self.current].name = name.trim().into();
        }
    }
    pub fn delete(&mut self) {
        if !self.current().is_built_in() {
            self.all.remove(self.current);
            self.current = 0;
        }
    }

    pub fn read(v: Value) -> json::Result<Workspaces> {
        let mut f = Fields::new(v)?;
        let mut out = Workspaces::default();
        for item in f.read("all", |v| json::list_owned(v, Ok))? {
            let mut f = Fields::new(item)?;
            let name = f.string("name")?;
            let saved = f.optional("saved").and_then(|v| Layout::read(v).ok());
            // One that can't be read is as it was saved.
            let Some(layout) = f.optional("now").and_then(|v| Layout::read(v).ok()).or(saved.clone()) else { continue };
            match out.all.iter_mut().find(|w| w.name == name) {
                Some(own) if own.is_built_in() => own.layout = layout,
                Some(_) => {}
                None => out.all.push(Workspace { name, saved: Some(saved.unwrap_or(layout.clone())), layout }),
            }
        }
        let current = f.string("current")?;
        out.current = out.all.iter().position(|w| w.name == current).unwrap_or(0);
        Ok(out)
    }
    pub fn write(&self) -> Value {
        let one = |w: &Workspace| {
            let mut out = vec![("name".into(), Value::text(&w.name)), ("now".into(), w.layout.write())];
            out.extend(w.saved.as_ref().map(|s| ("saved".into(), s.write())));
            Value::Object(out)
        };
        Value::Object(vec![("current".into(), Value::text(&self.current().name)), ("all".into(), Value::Array(self.all.iter().map(one).collect()))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Panel::*;

    const ROOM: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1280.0, 800.0) };

    fn rect(layout: &Layout, panel: Panel) -> Rect {
        layout.arrange(ROOM).groups.into_iter().find(|(g, _)| g.panels.contains(&panel)).unwrap().1
    }
    fn start() -> Layout {
        Layout::simple()
    }

    /// The parts fill the room, and never overlap.
    fn check(layout: &Layout) {
        assert!(layout.is_valid(), "{layout:?}");
        let all = layout.arrange(ROOM);
        let rects: Vec<Rect> = all.groups.iter().map(|g| g.1).chain(all.dividers.iter().map(|d| d.rect)).collect();
        assert!((rects.iter().map(|r| r.area()).sum::<f32>() - ROOM.area()).abs() < 20.0, "{layout:?}");
        for (i, a) in rects.iter().enumerate() {
            assert!(ROOM.expand(0.1).contains_rect(*a) && a.is_positive(), "{a} {layout:?}");
            assert!(rects[..i].iter().all(|b| !a.shrink(0.1).intersects(b.shrink(0.1))), "{layout:?}");
        }
        for (group, rect) in &all.groups {
            if group.is_bar() {
                assert_eq!(rect.height(), group.panels[0].height());
            }
        }
        // Joined splits never go in the same direction as the one around them.
        fn mixed(place: &Place, around: Option<bool>) -> bool {
            match place {
                Place::Group(g) => !g.panels.is_empty(),
                Place::Split { across, parts } => parts.len() > 1 && around != Some(*across) && parts.iter().all(|p| mixed(&p.1, Some(*across)) && !(*across && p.1.only_bars())),
            }
        }
        assert!(mixed(&layout.main, None), "{layout:?}");
    }

    #[test]
    fn built_in_workspaces_are_as_they_should_be() {
        for name in BUILT_IN {
            check(&Layout::built_in(name).unwrap());
        }
        let layout = Layout::built_in("Animation").unwrap();
        assert!(rect(&layout, Picture).right() < rect(&layout, Graph).left());
        assert!(rect(&layout, Playback).bottom() < rect(&layout, Timeline).top());
        assert_eq!(rect(&layout, Tools).top(), 0.0);
    }

    #[test]
    fn panels_go_where_they_are_dropped() {
        let mut layout = start();
        layout.move_to(Group::of(Graph), Target::Beside(Picture, Side::Left));
        assert!(rect(&layout, Graph).right() < rect(&layout, Picture).left());
        check(&layout);
        layout.move_to(Group::of(Timeline), Target::Beside(Graph, Side::Bottom));
        assert_eq!(rect(&layout, Timeline).x_range(), rect(&layout, Graph).x_range());
        check(&layout);
        layout.move_to(Group::of(Graph), Target::Into(Timeline, Some(Timeline)));
        let group = |layout: &Layout, p: Panel| layout.groups().into_iter().find(|g| g.panels.contains(&p)).unwrap().clone();
        assert_eq!(group(&layout, Graph), Group { panels: vec![Graph, Timeline], shown: 0 });
        check(&layout);
        // Both together, and then one of them out of its own group.
        layout.move_to(group(&layout, Graph), Target::Edge(Side::Right));
        assert_eq!((rect(&layout, Graph).height(), rect(&layout, Graph).right()), (800.0, 1280.0));
        layout.move_to(Group::of(Timeline), Target::Beside(Timeline, Side::Bottom));
        assert!(rect(&layout, Timeline).top() > rect(&layout, Graph).bottom());
        check(&layout);
        // A group can't go beside itself, and nothing goes into the picture.
        let before = layout.clone();
        layout.move_to(Group::of(Graph), Target::Beside(Graph, Side::Left));
        layout.move_to(Group::of(Graph), Target::Into(Picture, None));
        layout.move_to(Group::of(Picture), Target::Edge(Side::Left));
        assert_eq!(layout, before);
        layout.move_to(Group::of(Graph), Target::Float { at: vec2(50.0, 50.0), size: vec2(300.0, 300.0) });
        assert!(layout.floats(Graph) && !layout.floats(Timeline));
        layout.move_to(Group::of(Timeline), Target::Into(Graph, None));
        assert_eq!(layout.floats[0].group, Group { panels: vec![Graph, Timeline], shown: 1 });
        check(&layout);
        layout.close(&[Graph, Timeline]);
        assert!(layout.floats.is_empty());
        check(&layout);
    }

    #[test]
    fn bars_are_never_beside_something() {
        let mut layout = start();
        layout.move_to(Group::of(Playback), Target::Beside(Graph, Side::Bottom));
        assert_eq!(rect(&layout, Playback).x_range(), rect(&layout, Graph).x_range());
        check(&layout);
        for wrong in [Target::Edge(Side::Left), Target::Beside(Picture, Side::Right), Target::Into(Graph, None), Target::Float { at: Vec2::ZERO, size: Vec2::ZERO }] {
            let before = layout.clone();
            layout.move_to(Group::of(Playback), wrong);
            assert_eq!(layout, before);
        }
        // Without the graph, the bar would be alone beside the picture.
        layout.close(&[Graph]);
        assert_eq!(rect(&layout, Playback).x_range(), rect(&layout, Picture).x_range());
        check(&layout);
    }

    #[test]
    fn lines_resize_what_is_around_them_and_nothing_gets_too_small() {
        let mut layout = start();
        let line = |layout: &Layout, across: bool| layout.arrange(ROOM).dividers.into_iter().rfind(|d| d.across == across && d.moves).unwrap();
        // The line above the timeline also moves the bar above it.
        let across = line(&layout, false);
        let (above, below) = layout.sizes(&across, ROOM).unwrap();
        layout.resize(&across, ROOM, above + 50.0);
        let now = layout.sizes(&across, ROOM).unwrap();
        assert!((now.0 - above - 50.0).abs() < 0.1 && (now.1 - below + 50.0).abs() < 0.1, "{now:?}");
        layout.resize(&across, ROOM, 5000.0);
        assert!((rect(&layout, Timeline).height() - Timeline.least().y).abs() < 1.0);
        let inner = line(&layout, true);
        layout.resize(&inner, ROOM, 0.0);
        assert!((rect(&layout, Picture).width() - Picture.least().x).abs() < 1.0);
        check(&layout);
        // The line below the tools does nothing.
        assert!(layout.arrange(ROOM).dividers.iter().any(|d| !d.moves));
        // A tiny window still works.
        let tiny = layout.arrange(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 120.0)));
        assert!(tiny.groups.iter().all(|(_, r)| r.width() >= 0.0 && r.height() >= 0.0));
    }

    #[test]
    fn a_closed_panel_comes_back_where_it_was() {
        let mut layout = start();
        layout.move_to(Group::of(Graph), Target::Beside(Picture, Side::Left));
        let (before, place) = (layout.clone(), rect(&layout, Graph));
        layout.close(&[Graph]);
        let after = layout.clone();
        let line = layout.arrange(ROOM).dividers.into_iter().find(|d| d.moves).unwrap();
        layout.resize(&line, ROOM, 500.0);
        let below = rect(&layout, Timeline);
        assert!(layout.reopen(Graph, &before, &after));
        // The timeline keeps the size that it got meanwhile.
        assert_eq!((rect(&layout, Graph).x_range(), rect(&layout, Timeline)), (place.x_range(), below));
        layout.close(&[Graph]);
        layout.move_to(Group::of(Timeline), Target::Beside(Picture, Side::Right));
        assert!(!layout.reopen(Graph, &before, &after));
        layout.open(Graph);
        assert!(layout.has(Graph));
    }

    #[test]
    fn panels_open_beside_the_ones_they_belong_to() {
        let mut layout = start();
        layout.open(Functions);
        let shares = |layout: &Layout, a: Panel, b: Panel| layout.groups().iter().any(|g| g.panels.contains(&a) && g.panels.contains(&b));
        assert!(shares(&layout, Functions, Timeline) && layout.shows(Functions));
        // Nodes are dragged from the library into the graph, so both show.
        layout.open(Library);
        assert!(layout.shows(Library) && layout.shows(Graph) && rect(&layout, Library).right() < rect(&layout, Picture).left());
        layout.open(Groups);
        layout.open(Drawings);
        layout.open(History);
        assert!(shares(&layout, Groups, Library) && shares(&layout, History, Drawings) && !shares(&layout, Drawings, Graph));
        check(&layout);
    }

    #[test]
    fn any_order_of_moves_keeps_everything_in_place() {
        let mut seed = 11u64;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut layout = start();
        for _ in 0..5000 {
            let panel = Panel::ALL[random(15)];
            let (near, side) = (Panel::ALL[random(15)], [Side::Left, Side::Right, Side::Top, Side::Bottom][random(4)]);
            let group = layout.groups().into_iter().find(|g| g.panels.contains(&panel)).cloned();
            match random(8) {
                0 => layout.close(&[panel]),
                1 => layout.open(panel),
                2 => {
                    let all = layout.arrange(ROOM);
                    let line = &all.dividers[random(all.dividers.len())];
                    layout.resize(line, ROOM, random(1200) as f32);
                }
                n => {
                    let Some(whole) = group else { continue };
                    // Not beside something that floats, or isn't there.
                    let docked = layout.has(near) && !layout.floats(near);
                    let target = match n {
                        3 | 4 if docked => Target::Beside(near, side),
                        5 if layout.has(near) => Target::Into(near, None),
                        6 => Target::Edge(side),
                        7 => Target::Float { at: vec2(10.0, 10.0), size: vec2(300.0, 200.0) },
                        _ => continue,
                    };
                    layout.move_to(if random(2) == 0 { whole } else { Group::of(panel) }, target);
                }
            }
            assert!(layout.is_valid(), "{layout:?}");
        }
        check(&{
            layout.floats.clear();
            layout
        });
    }

    #[test]
    fn workspaces_remember_changes_and_can_be_reset_saved_and_read_again() {
        let mut all = Workspaces::default();
        all.layout().close(&[Graph]);
        assert!(all.current().is_changed());
        all.choose(1);
        all.choose(0);
        assert!(!all.current().layout.has(Graph));
        assert!(!all.is_free("animation", false) && !all.is_free("  ", false));
        // A new one takes the changes along.
        all.add(" Mine ");
        assert_eq!((all.current().name.as_str(), all.current().layout.has(Graph), all.current().is_changed()), ("Mine", false, false));
        assert!(!all.all()[0].is_changed());
        all.layout().move_to(Group::of(Timeline), Target::Float { at: vec2(20.0, 30.0), size: vec2(300.0, 200.0) });
        let text = json::write(&all.write());
        assert_eq!(Workspaces::read(json::parse(&text).unwrap()), Ok(all.clone()));
        all.reset();
        assert!(!all.current().layout.floats(Timeline));
        all.layout().close(&[Timeline]);
        all.save();
        all.reset();
        assert!(!all.current().layout.has(Timeline));
        all.rename("Yours");
        assert_eq!(all.current().name, "Yours");
        all.delete();
        all.delete();
        assert_eq!((all.index(), all.all().len()), (0, 4));
    }

    #[test]
    fn damaged_layouts_are_not_used() {
        let read = |text: &str| Layout::read(json::parse(text).unwrap());
        assert!(read(r#"{ "main": { "panels": ["picture"] } }"#).is_err());
        assert!(read(r#"{ "main": { "across": false, "parts": [] } }"#).is_err());
        let text = |more: &str| format!(r#"{{ "main": {{ "across": false, "parts": [{{ "share": 1, "place": {{ "panels": ["tools"] }} }}, {{ "share": 1, "place": {{ "panels": ["picture"] }} }}, {{ "share": 1, "place": {{ "panels": ["playback"] }} }}{more}] }} }}"#);
        assert!(read(&text("")).is_ok());
        assert!(read(&text(r#", { "share": 1, "place": { "panels": ["graph", "graph"] } }"#)).is_err());
        // What this version doesn't have is left out.
        assert_eq!(read(&text(r#", { "share": 1, "place": { "panels": ["scopes"] } }"#)), read(&text("")));
    }
}
