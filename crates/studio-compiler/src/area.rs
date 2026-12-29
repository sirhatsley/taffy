/// A rectangle in scene units, used to skip things that can't be visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Area {
    pub const EMPTY: Area = Area { min: [f32::INFINITY; 2], max: [f32::NEG_INFINITY; 2] };
    pub const EVERYWHERE: Area = Area { min: [f32::NEG_INFINITY; 2], max: [f32::INFINITY; 2] };

    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0] || self.min[1] > self.max[1]
    }

    /// The smallest area that contains both.
    pub fn union(self, other: Area) -> Area {
        Area {
            min: [0, 1].map(|i| self.min[i].min(other.min[i])),
            max: [0, 1].map(|i| self.max[i].max(other.max[i])),
        }
    }

    /// This with some space added on every side.
    pub fn grown(self, by: f32) -> Area {
        if self.is_empty() { self } else { Area { min: self.min.map(|n| n - by), max: self.max.map(|n| n + by) } }
    }

    pub(crate) fn has_nan(&self) -> bool {
        self.min.iter().chain(&self.max).any(|n| n.is_nan())
    }
}
