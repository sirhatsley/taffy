//! Divides an image into square tiles and lists the layers that touch each one.

use crate::area::Area;
use crate::compile::Frame;
use std::ops::Range;

impl Frame {
    /// Returns the `studio_tiles` buffer: for each tile, row by row, where its
    /// list of layers starts, then where the last list ends, then the lists.
    ///
    /// `origin` is the scene position of the image's corner, `pixel_size` the
    /// size of a pixel in scene units, and `size` and `tile` are in pixels.
    pub fn tiles(&self, origin: [f32; 2], pixel_size: f32, size: [u32; 2], tile: u32) -> Vec<u32> {
        let count = size.map(|n| n.div_ceil(tile));
        let total = count[0] as usize * count[1] as usize;
        let spans: Vec<[Range<u32>; 2]> =
            self.areas.iter().map(|area| [0, 1].map(|i| span(area, i, origin[i], pixel_size, tile, count[i]))).collect();
        let touched = |spans: &[Range<u32>; 2]| {
            let [across, down] = spans.clone();
            down.flat_map(move |y| across.clone().map(move |x| (y * count[0] + x) as usize))
        };

        let mut lengths = vec![0u32; total];
        spans.iter().flat_map(touched).for_each(|t| lengths[t] += 1);
        let mut at = total as u32 + 1;
        let mut out = Vec::with_capacity(total + 1);
        for length in lengths {
            out.push(at);
            at += length;
        }
        out.push(at);
        let mut next = out[..total].to_vec();
        out.resize(at as usize, 0);
        for (layer, spans) in spans.iter().enumerate() {
            for t in touched(spans) {
                out[next[t] as usize] = layer as u32;
                next[t] += 1;
            }
        }
        out
    }
}

/// The tiles an area touches along one axis.
fn span(area: &Area, axis: usize, origin: f32, pixel_size: f32, tile: u32, count: u32) -> Range<u32> {
    if area.is_empty() {
        return 0..0;
    }
    let (origin, pixel, tile) = (f64::from(origin), f64::from(pixel_size), f64::from(tile));
    // Allows for rounding in the shader, which finds sample positions as 32-bit floats.
    let slack = 1e-6 * (origin.abs() + f64::from(count) * tile * pixel);
    let start = (f64::from(area.min[axis]) - slack - origin) / pixel / tile;
    let end = (f64::from(area.max[axis]) + slack - origin) / pixel / tile;
    // Conversion to an integer stops at 0 and at the largest value.
    (start.floor() as u32).min(count)..((end.floor() + 1.0) as u32).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(areas: &[[f32; 4]]) -> Frame {
        let areas = areas.iter().map(|a| Area { min: [a[0], a[1]], max: [a[2], a[3]] }).collect();
        Frame { areas, ..Frame::default() }
    }
    fn lists(words: &[u32], count: usize) -> Vec<&[u32]> {
        (0..count).map(|t| &words[words[t] as usize..words[t + 1] as usize]).collect()
    }

    #[test]
    fn tiles_list_the_layers_that_touch_them_in_order() {
        let mut f = frame(&[[10.0, 10.0, 20.0, 20.0], [30.0, 0.0, 34.0, 5.0], [-9.0, -9.0, -1.0, 90.0]]);
        f.areas.extend([Area::EVERYWHERE, Area::EMPTY]);
        // Three tiles across and two down; the last ones are partly outside.
        let words = f.tiles([0.0; 2], 1.0, [70, 40], 32);
        assert_eq!(lists(&words, 6), [&[0, 1, 3][..], &[1, 3], &[3], &[3], &[3], &[3]]);
        // The same scene, moved and at half size.
        let words = f.tiles([-64.0, 0.0], 2.0, [70, 40], 32);
        assert_eq!(lists(&words, 6), [&[2, 3][..], &[0, 1, 3], &[3], &[2, 3], &[3], &[3]]);
    }

    #[test]
    fn one_huge_tile_holds_everything() {
        let f = frame(&[[1.0, 1.0, 2.0, 2.0], [5.0, 5.0, 6.0, 6.0]]);
        assert_eq!(f.tiles([0.0; 2], 1.0, [70, 40], u32::MAX), [2, 4, 0, 1]);
    }
}
