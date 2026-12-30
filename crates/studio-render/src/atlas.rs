//! Keeps pictures from files on the GPU. They are cut into squares, so that
//! pictures of any size share one texture, and shaders can use any number of them.

use crate::Error;
use std::sync::{Arc, Weak};
use studio_compiler::Image;

/// The width of a square, and how many of them are beside each other. The shader
/// knows the first one.
const SIDE: u32 = 256;
const ACROSS: u32 = 8;
const EACH: u32 = ACROSS * ACROSS;
/// Half a gigabyte, at 16 MB for each.
const ROOMY: u32 = 32;

struct Held {
    /// Holding on to it, even weakly, means that no other picture can get the same
    /// address.
    image: Weak<Image>,
    /// Shared with every image being drawn that uses this.
    used: Arc<()>,
    places: Arc<[u32]>,
}

/// A picture that stays where it is as long as this exists.
pub struct Placed {
    pub places: Arc<[u32]>,
    pub used: Arc<()>,
}

pub struct Atlas {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    layers: u32,
    free: Vec<u32>,
    /// The ones used last are at the end.
    held: Vec<Held>,
    /// Up to this many layers, pictures stay although nothing shows them.
    roomy: u32,
}

fn texture(device: &wgpu::Device, side: u32, layers: u32) -> (wgpu::Texture, wgpu::TextureView) {
    use wgpu::TextureUsages as Usages;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("pictures"),
        size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: Usages::TEXTURE_BINDING | Usages::COPY_DST | Usages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    (texture, view)
}

impl Atlas {
    /// It takes up no space until there is a picture.
    pub fn new(device: &wgpu::Device) -> Atlas {
        let (texture, view) = texture(device, 1, 1);
        Atlas { texture, view, layers: 0, free: vec![], held: vec![], roomy: ROOMY }
    }

    /// Finds out where a picture is, and uploads it if it is new.
    pub fn place(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, image: &Arc<Image>) -> Result<Placed, Error> {
        if let Some(i) = self.held.iter().position(|h| h.image.as_ptr() == Arc::as_ptr(image)) {
            self.held[i..].rotate_left(1);
            let held = self.held.last().expect("it was just found");
            return Ok(Placed { places: held.places.clone(), used: held.used.clone() });
        }
        let [width, height] = image.size.map(|n| n as u32);
        let (columns, rows) = (width.div_ceil(SIDE), height.div_ceil(SIDE));
        let places = self.room(device, queue, (columns * rows) as usize)?;
        let bytes: &[u8] = bytemuck::cast_slice(&image.pixels);
        for (i, place) in places.iter().enumerate() {
            let (column, row) = (i as u32 % columns, i as u32 / columns);
            let (x, y) = (column * SIDE, row * SIDE);
            let to = wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: (place & 0xff) * SIDE, y: (place >> 8 & 0xff) * SIDE, z: place >> 16 },
                aspect: wgpu::TextureAspect::All,
            };
            let layout = wgpu::TexelCopyBufferLayout { offset: (u64::from(y) * u64::from(width) + u64::from(x)) * 4, bytes_per_row: Some(width * 4), rows_per_image: None };
            let size = wgpu::Extent3d { width: SIDE.min(width - x), height: SIDE.min(height - y), depth_or_array_layers: 1 };
            queue.write_texture(to, bytes, layout, size);
        }
        let (places, used) = (Arc::<[u32]>::from(places), Arc::new(()));
        self.held.push(Held { image: Arc::downgrade(image), used: used.clone(), places: places.clone() });
        Ok(Placed { places, used })
    }

    /// Takes some free squares, and makes more if there aren't enough.
    fn room(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, count: usize) -> Result<Vec<u32>, Error> {
        let most = device.limits().max_texture_array_layers;
        // First, pictures that are gone, such as frames of a video that has moved on.
        self.drop_unused(count, |h| h.image.strong_count() == 0);
        if self.free.len() < count && self.layers >= self.roomy {
            self.drop_unused(count, |_| true);
        }
        if self.free.len() < count {
            let more = (count - self.free.len()).div_ceil(EACH as usize) as u32;
            let layers = (self.layers + more).max(self.layers * 2).min(most.max(self.layers));
            self.grow(device, queue, layers);
        }
        if self.free.len() < count {
            self.drop_unused(count, |_| true);
        }
        if self.free.len() < count {
            return Err(Error("the pictures on this frame are too large for the GPU".into()));
        }
        Ok(self.free.split_off(self.free.len() - count))
    }

    /// Forgets pictures that nothing being drawn uses, the oldest first, until
    /// there is enough space.
    fn drop_unused(&mut self, count: usize, which: impl Fn(&Held) -> bool) {
        let free = &mut self.free;
        self.held.retain(|held| {
            let keep = free.len() >= count || Arc::strong_count(&held.used) > 1 || !which(held);
            if !keep {
                free.extend(held.places.iter());
            }
            keep
        });
    }

    /// What was being drawn keeps the old texture.
    fn grow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layers: u32) {
        if layers <= self.layers {
            return;
        }
        let (texture, view) = texture(device, SIDE * ACROSS, layers);
        if self.layers > 0 {
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_texture(self.texture.as_image_copy(), texture.as_image_copy(), self.texture.size());
            queue.submit([encoder.finish()]);
        }
        let new = (self.layers..layers).flat_map(|layer| (0..EACH).map(move |i| (layer << 16) | ((i / ACROSS) << 8) | (i % ACROSS)));
        // The first ones are taken first.
        let mut free: Vec<u32> = new.rev().collect();
        free.append(&mut self.free);
        (self.texture, self.view, self.layers, self.free) = (texture, view, layers, free);
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// This needs a graphics driver.
    #[test]
    fn pictures_make_room_for_others_unless_they_are_in_use() {
        let renderer = crate::Renderer::new().unwrap();
        let (device, queue) = (&renderer.device, &renderer.queue);
        let mut atlas = Atlas::new(device);
        atlas.roomy = 2;
        // Each takes up half a layer.
        let image = || Arc::new(Image { name: String::new(), size: [2048, 1000], pixels: vec![[0; 4]; 2_048_000] });
        let all: Vec<_> = (0..6).map(|_| image()).collect();
        let first = atlas.place(device, queue, &all[0]).unwrap();
        let mut last = vec![];
        for i in &all[1..4] {
            last = atlas.place(device, queue, i).unwrap().places.to_vec();
        }
        assert_eq!((atlas.layers, atlas.held.len(), last.len()), (2, 4, 32));
        // The second one was used longest ago, and the first one still is.
        atlas.place(device, queue, &all[4]).unwrap();
        assert_eq!((atlas.layers, atlas.held.len()), (2, 4));
        assert_eq!(atlas.place(device, queue, &all[0]).unwrap().places, first.places);
        assert_eq!(atlas.place(device, queue, &all[3]).unwrap().places[..], last[..]);
        // With all of them in use, there are more layers.
        let used: Vec<_> = all.iter().map(|i| atlas.place(device, queue, i).unwrap()).collect();
        assert!(atlas.layers == 4 && atlas.held.len() == 6);
        let mut places: Vec<u32> = used.iter().flat_map(|p| p.places.iter().copied()).collect();
        places.sort();
        places.dedup();
        assert_eq!(places.len(), 6 * 32);
        renderer.check().unwrap();
    }
}
