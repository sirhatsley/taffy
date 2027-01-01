use studio_api::shape::{Curve, ShapeSet};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

/// The most curve data, and the most grid data, to keep. Every GPU can use a
/// buffer of this size.
const MOST: usize = 120 << 20;
/// Unused data is only cleared once there is more than this.
const TIDY: usize = 16 << 20;

/// The curves and grids of every drawing used lately, whichever frame it is on.
///
/// Data is only ever added at the end, so a renderer can upload just the new
/// part. When space runs out everything starts again as a new generation.
pub struct Geometry {
    generation: u64,
    curves: Vec<Curve>,
    grids: Vec<u32>,
    /// Where each set is, by its address. Holding on to the set, even weakly,
    /// means the address can't be reused by another one.
    places: HashMap<usize, (Weak<ShapeSet>, Place)>,
}

impl Default for Geometry {
    fn default() -> Geometry {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let generation = NEXT.fetch_add(1, Ordering::Relaxed);
        Geometry { generation, curves: vec![], grids: vec![], places: HashMap::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub grid: u32,
    pub curve: u32,
}

impl Geometry {
    /// Changes when existing data moves, and is never the same for two
    /// compilers. A frame can only be drawn with the generation it was compiled for.
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn curves(&self) -> &[Curve] {
        &self.curves
    }
    /// For each drawing, which curves are where.
    pub fn grids(&self) -> &[u32] {
        &self.grids
    }

    /// Makes room if needed. Only called between frames, because places found
    /// earlier are no longer right afterwards.
    pub(crate) fn tidy(&mut self) {
        self.tidy_to(MOST, TIDY);
    }

    fn tidy_to(&mut self, most: usize, tidy: usize) {
        let size = |curves: usize, grids: usize| [curves * size_of::<Curve>(), grids * size_of::<u32>()];
        let all = size(self.curves.len(), self.grids.len());
        let mut keep: Vec<Arc<ShapeSet>> = self.places.values().filter_map(|(set, _)| set.upgrade()).collect();
        let used = size(keep.iter().map(|s| s.curve_count()).sum(), keep.iter().map(|s| s.grid().len()).sum());
        let unused: usize = all.iter().sum::<usize>() - used.iter().sum::<usize>();
        let full = all.iter().any(|n| *n > most);
        if !full && unused <= tidy.max(used.iter().sum()) {
            return;
        }
        if used.iter().any(|n| *n > most / 2) {
            // Too much is in use to keep it all. The next frames add what they need.
            keep.clear();
        }
        *self = Geometry::default();
        for set in &keep {
            self.place(set);
        }
    }

    pub(crate) fn place(&mut self, set: &Arc<ShapeSet>) -> Place {
        let place = Place { grid: self.grids.len() as u32, curve: self.curves.len() as u32 };
        match self.places.entry(Arc::as_ptr(set) as usize) {
            std::collections::hash_map::Entry::Occupied(known) => known.get().1,
            std::collections::hash_map::Entry::Vacant(new) => {
                new.insert((Arc::downgrade(set), place));
                self.grids.extend(set.grid());
                set.shapes().iter().for_each(|shape| self.curves.extend(shape.curves.iter().chain(&shape.extra)));
                place
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_api::shape::Shape;
    use studio_model::{Color, PathPoint};

    fn set(x: f32) -> Arc<ShapeSet> {
        let corner = |x, y| PathPoint { position: [x, y], ..Default::default() };
        let color = Color::Fixed { space: String::new(), rgba: [1.0; 4] };
        let contour = vec![corner(x, 0.0), corner(x + 9.0, 0.0), corner(x, 9.0)];
        Arc::new(ShapeSet::new(Shape::fill(&[contour], &color).into_iter().collect()))
    }

    #[test]
    fn drawings_are_added_once_and_cleared_when_unused() {
        let mut g = Geometry::default();
        let start = g.generation();
        let (a, b) = (set(1.0), set(2.0));
        let first = g.place(&a);
        let second = g.place(&b);
        assert_eq!((g.place(&a), g.place(&b)), (first, second));
        assert_eq!(g.curves()[second.curve as usize][0], 2.0);
        // Nothing moves while most of the data is in use.
        g.tidy_to(1 << 20, 0);
        assert_eq!((g.generation(), g.place(&b)), (start, second));
        drop(a);
        for x in 0..3 {
            g.place(&set(x as f32));
        }
        g.tidy_to(1 << 20, 0);
        assert_ne!(g.generation(), start);
        assert_eq!(g.curves().len(), b.curve_count());
        assert_eq!(g.place(&b), first);
    }

    #[test]
    fn a_full_store_starts_again() {
        let mut g = Geometry::default();
        let sets: Vec<_> = (0..20).map(|x| set(x as f32)).collect();
        for s in &sets {
            g.place(s);
        }
        g.tidy_to(200, 0);
        assert_eq!(g.curves().len(), 0);
        g.place(&sets[3]);
        assert_eq!(g.curves()[0][0], 3.0);
    }
}
