use crate::atlas::Atlas;
use crate::{Error, Image};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use studio_compiler::{Compiler, Frame};
use wgpu::util::DeviceExt;

/// Which part of the scene to draw, and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The scene position of the image's top left corner.
    pub origin: [f32; 2],
    /// The size of a pixel in scene units.
    pub pixel_size: f32,
    /// In pixels.
    pub size: [u32; 2],
}

impl View {
    /// Fits a whole scene of the given resolution into an image.
    pub fn whole(resolution: [u32; 2], size: [u32; 2]) -> View {
        let [x, y] = [0, 1].map(|i| resolution[i] as f32 / size[i] as f32);
        View { origin: [0.0; 2], pixel_size: x.max(y), size }
    }
}

/// The most samples to give the GPU at once. An operating system resets a GPU
/// that is busy for a second or two, so heavy work is divided.
const BATCH: u32 = 1 << 20;
/// Batches slower than this are made smaller.
const SLOW: Duration = Duration::from_millis(100);
/// Samples per pixel in one batch.
const PASS: u32 = 4;
/// The shader's workgroups are this many pixels wide and high.
const GROUP: u32 = 8;

/// Smaller tiles skip more, but take longer to list.
const TILE: u32 = 32;

/// The first problem wgpu reports outside a direct result.
type Failure = Arc<Mutex<Option<String>>>;

pub struct Renderer {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    adapter: wgpu::AdapterInfo,
    layout: wgpu::BindGroupLayout,
    pipelines: Pipelines,
    stored: Stored,
    pub(crate) atlas: Atlas,
    failure: Failure,
    /// The width and height of a tile in pixels. Affects speed only.
    pub tile_size: u32,
}

type Built = Result<wgpu::ComputePipeline, Error>;

/// Shaders that the driver has built. That can take seconds, so a window has
/// them built on another thread. See `Renderer::prepare`.
#[derive(Default)]
struct Pipelines {
    /// The ones used last are at the end. Undoing an edit finds its shader here.
    ready: Vec<(Arc<str>, Built)>,
    building: Option<(Arc<str>, mpsc::Receiver<Built>)>,
}

/// How many built shaders to keep.
const KEEP: usize = 16;

impl Pipelines {
    fn get(&mut self, shader: &Arc<str>) -> Option<&Built> {
        let i = self.ready.iter().position(|(s, _)| Arc::ptr_eq(s, shader) || s == shader)?;
        self.ready[i..].rotate_left(1);
        self.ready.last().map(|(_, built)| built)
    }
    fn add(&mut self, shader: Arc<str>, built: Built) {
        if self.ready.len() >= KEEP {
            drop(self.ready.remove(0));
        }
        self.ready.push((shader, built));
    }
    /// Takes in what the other thread has finished, or waits for it.
    fn collect(&mut self, wait: bool) {
        let Some((shader, receiver)) = self.building.take() else { return };
        let gone = || Err(Error("building a shader failed".into()));
        let built = if wait { receiver.recv().unwrap_or_else(|_| gone()) } else {
            match receiver.try_recv() {
                Ok(built) => built,
                Err(mpsc::TryRecvError::Disconnected) => gone(),
                Err(mpsc::TryRecvError::Empty) => return self.building = Some((shader, receiver)),
            }
        };
        self.add(shader, built);
    }
}

/// The compiler's geometry, as far as it has been uploaded.
struct Stored {
    generation: u64,
    curves: Growing,
    grids: Growing,
}

impl Stored {
    fn new(device: &wgpu::Device, generation: u64) -> Stored {
        Stored { generation, curves: Growing::new(device, 1 << 20), grids: Growing::new(device, 1 << 20) }
    }
}

/// A buffer that data is only ever added to.
struct Growing {
    buffer: wgpu::Buffer,
    used: usize,
}

impl Growing {
    fn new(device: &wgpu::Device, size: u64) -> Growing {
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let descriptor = wgpu::BufferDescriptor { label: Some("geometry"), size, usage, mapped_at_creation: false };
        Growing { buffer: device.create_buffer(&descriptor), used: 0 }
    }

    /// Uploads whatever is new. Images already being drawn keep their buffer.
    fn update(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8], largest: u64) {
        let size = data.len() as u64;
        if size > self.buffer.size() {
            *self = Growing::new(device, (size * 2).min(largest).max(size));
        }
        if self.used < data.len() {
            queue.write_buffer(&self.buffer, self.used as u64, &data[self.used..]);
            self.used = data.len();
        }
    }
}

/// An image being drawn. More samples can be added at any time.
pub struct Picture {
    pub(crate) view: View,
    time: f32,
    tile_size: u32,
    pub(crate) samples: u32,
    uniform: wgpu::Buffer,
    pub(crate) output: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    pipeline: wgpu::ComputePipeline,
    rows: u32,
    /// Keeps the pictures that it shows in their place.
    _pictures: Vec<Arc<()>>,
}

impl Picture {
    /// Samples per pixel so far.
    pub fn samples(&self) -> u32 {
        self.samples
    }
    pub fn view(&self) -> &View {
        &self.view
    }
}

impl Renderer {
    /// Starts the GPU. Prefers a separate graphics card over a built-in one.
    pub fn new() -> Result<Renderer, Error> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let options =
            wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&options))
            .map_err(|e| Error(format!("no usable graphics driver was found: {e}")))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Renderer::device(&adapter)))
            .map_err(|e| Error(format!("the graphics driver could not be started: {e}")))?;
        Ok(Renderer::with(adapter.get_info(), device, queue))
    }

    /// What to ask for when starting a GPU that a renderer will use.
    pub fn device(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
        let available = adapter.limits();
        // Only sizes are raised, so shaders stay within what every GPU supports.
        let required_limits = wgpu::Limits {
            max_buffer_size: available.max_buffer_size,
            max_storage_buffer_binding_size: available.max_storage_buffer_binding_size,
            max_texture_dimension_2d: available.max_texture_dimension_2d,
            ..Default::default()
        };
        wgpu::DeviceDescriptor { required_limits, ..Default::default() }
    }

    /// Uses a GPU that is already running, so that a window can share it.
    /// Errors that nothing else handles are reported by this renderer's methods.
    pub fn with(adapter: wgpu::AdapterInfo, device: wgpu::Device, queue: wgpu::Queue) -> Renderer {
        let failure = Failure::default();
        let report = |failure: &Failure| {
            let failure = failure.clone();
            move |message: String| {
                failure.lock().unwrap().get_or_insert(message);
            }
        };
        let (error, lost) = (report(&failure), report(&failure));
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| error(e.to_string())));
        device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                lost(format!("the GPU stopped responding: {message}"));
            }
        });

        // Listed in full, because a shader that ignores a buffer would
        // otherwise get a layout without it.
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &std::array::from_fn::<_, 10, _>(|i| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: match i {
                    9 => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    _ => wgpu::BindingType::Buffer {
                        ty: match i {
                            0 => wgpu::BufferBindingType::Uniform,
                            _ => wgpu::BufferBindingType::Storage { read_only: i != 8 },
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                },
                count: None,
            }),
        });
        let stored = Stored::new(&device, 0);
        let atlas = Atlas::new(&device);
        Renderer { device, queue, adapter, layout, pipelines: Pipelines::default(), stored, atlas, failure, tile_size: TILE }
    }

    /// The name of the GPU and how it is reached.
    pub fn gpu(&self) -> String {
        format!("{} ({})", self.adapter.name, self.adapter.backend)
    }

    /// Draws a complete image.
    pub fn render(&mut self, compiler: &Compiler, frame: &Frame, view: &View, samples: u32) -> Result<Image, Error> {
        let mut picture = self.start(compiler, frame, view)?;
        self.add_samples(&mut picture, samples)?;
        self.read(&picture)
    }

    /// Prepares an image without drawing anything yet.
    pub fn start(&mut self, compiler: &Compiler, frame: &Frame, view: &View) -> Result<Picture, Error> {
        self.start_with(compiler, frame, view, None)
    }

    /// Like `start`, but reuses the memory of an image that is no longer needed.
    pub fn restart(
        &mut self,
        compiler: &Compiler,
        frame: &Frame,
        view: &View,
        old: Picture,
    ) -> Result<Picture, Error> {
        // Its pictures may be needed no longer.
        let output = old.output.clone();
        drop(old);
        self.start_with(compiler, frame, view, Some(output))
    }

    fn start_with(
        &mut self,
        compiler: &Compiler,
        frame: &Frame,
        view: &View,
        output: Option<wgpu::Buffer>,
    ) -> Result<Picture, Error> {
        let [width, height] = view.size;
        let bytes = (u64::from(width) * u64::from(height)).saturating_mul(16);
        let limits = self.device.limits();
        let largest = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        if bytes == 0 || bytes > largest {
            return Err(Error(format!("this GPU can't draw an image of {width} x {height} pixels")));
        }
        let geometry = compiler.geometry();
        if frame.generation != geometry.generation() {
            return Err(Error("the frame is out of date and must be compiled again".into()));
        }
        let pipeline = self.pipeline(&frame.shader)?;

        // Where the pieces of each picture are goes after all other values.
        let mut params = std::borrow::Cow::Borrowed(&frame.params);
        let mut pictures = vec![];
        for (at, image) in &frame.pictures {
            let placed = self.atlas.place(&self.device, &self.queue, image)?;
            let (first, at) = (params.len() as u32, *at as usize);
            let params = params.to_mut();
            params[at..at + 3].copy_from_slice(&[first, image.size[0] as u32, image.size[1] as u32]);
            params.extend(placed.places.iter());
            pictures.push(placed.used);
        }

        let layers: Vec<u32> = frame.layers.iter().flat_map(|l| l.words()).collect();
        let shapes: Vec<u32> = frame
            .shapes
            .iter()
            .flat_map(|s| s.words())
            .collect();
        let tile_size = self.tile_size.max(1);
        let tiles = frame.tiles(view.origin, view.pixel_size, view.size, tile_size);
        let data: [&[u8]; 5] = [
            bytemuck::cast_slice(&layers),
            bytemuck::cast_slice(&frame.slots),
            bytemuck::cast_slice(&params),
            bytemuck::cast_slice(&shapes),
            bytemuck::cast_slice(&tiles),
        ];
        let curves: &[u8] = bytemuck::cast_slice(geometry.curves());
        let grids: &[u8] = bytemuck::cast_slice(geometry.grids());
        if data.iter().chain([&curves, &grids]).any(|d| d.len() as u64 > largest) {
            return Err(Error("this frame has too many shapes for the GPU".into()));
        }
        if self.stored.generation != frame.generation {
            self.stored = Stored::new(&self.device, frame.generation);
        }
        self.stored.curves.update(&self.device, &self.queue, curves, largest);
        self.stored.grids.update(&self.device, &self.queue, grids, largest);
        let buffers = data.map(|data| {
            // Bindings can't be empty, and the largest item is 32 bytes.
            let contents = if data.is_empty() { &[0; 32] } else { data };
            let usage = wgpu::BufferUsages::STORAGE;
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage })
        });
        let buffer = |size, usage| {
            self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
        };
        let uniform = buffer(48, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let output = output
            .filter(|b| b.size() == bytes)
            .unwrap_or_else(|| buffer(bytes, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC));
        let [layers, slots, params, shapes, tiles] = &buffers;
        let Stored { curves, grids, .. } = &self.stored;
        let all = [&uniform, layers, slots, params, shapes, &curves.buffer, tiles, &grids.buffer, &output];
        let all = all.into_iter().enumerate();
        let mut entries: Vec<_> =
            all.map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        entries.push(wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&self.atlas.view) });
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &entries,
        });
        self.check()?;
        Ok(Picture {
            view: *view,
            time: frame.time,
            tile_size,
            samples: 0,
            uniform,
            output,
            bindings,
            pipeline,
            rows: u32::MAX,
            _pictures: pictures,
        })
    }

    /// Adds samples to every pixel, and waits until they are done.
    pub fn add_samples(&self, picture: &mut Picture, samples: u32) -> Result<(), Error> {
        let end = picture.samples + samples;
        while picture.samples < end {
            let count = PASS.min(end - picture.samples);
            let mut row = 0;
            while row < picture.view.size[1] {
                row += self.batch(picture, row, count)?;
            }
            picture.samples += count;
        }
        Ok(())
    }

    /// Adds samples up to a total, but stops early once some time has passed.
    /// Always adds at least one, so there is something to show.
    pub fn refine(&self, picture: &mut Picture, total: u32, time: Duration) -> Result<(), Error> {
        let start = Instant::now();
        while picture.samples < total {
            // How long the next pass will take isn't known, so begin with one
            // sample and then assume they take about as long as the last.
            let pass = Instant::now();
            self.add_samples(picture, 1)?;
            if start.elapsed() + pass.elapsed() > time {
                break;
            }
        }
        Ok(())
    }

    /// Draws some rows, and returns how many.
    fn batch(&self, picture: &mut Picture, row: u32, samples: u32) -> Result<u32, Error> {
        let [width, height] = picture.view.size;
        let most = (BATCH / (width * samples)).clamp(GROUP, height.max(GROUP));
        picture.rows = picture.rows.clamp(GROUP, most) / GROUP * GROUP;

        let [x, y] = picture.view.origin.map(f32::to_bits);
        let (pixel, time) = (picture.view.pixel_size.to_bits(), picture.time.to_bits());
        let uniform = [x, y, pixel, time, width, height, picture.tile_size, picture.samples, samples, 0, 0, row];
        self.queue.write_buffer(&picture.uniform, 0, bytemuck::cast_slice(&uniform));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&picture.pipeline);
        pass.set_bind_group(0, &picture.bindings, &[]);
        pass.dispatch_workgroups(width.div_ceil(GROUP), picture.rows.min(height - row).div_ceil(GROUP), 1);
        drop(pass);

        let start = Instant::now();
        self.queue.submit([encoder.finish()]);
        self.wait()?;
        let drawn = picture.rows;
        if start.elapsed() > SLOW {
            picture.rows /= 2;
        } else if start.elapsed() < SLOW / 4 {
            picture.rows = picture.rows.saturating_mul(2);
        }
        Ok(drawn)
    }

    /// Copies an image back from the GPU.
    pub fn read(&self, picture: &Picture) -> Result<Image, Error> {
        let size = picture.output.size();
        let usage = wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST;
        let copy =
            self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&picture.output, 0, &copy, 0, size);
        self.queue.submit([encoder.finish()]);
        copy.map_async(wgpu::MapMode::Read, .., |_| {});
        self.wait()?;
        let mapped = copy.get_mapped_range(..).map_err(|e| Error(format!("the image could not be read back: {e}")))?;
        let sums: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
        let samples = picture.samples.max(1) as f32;
        Ok(Image { size: picture.view.size, pixels: sums.iter().map(|p| p.map(|n| n / samples)).collect() })
    }

    /// Whether a frame can be drawn without waiting for its shader. If not, the
    /// shader is built on another thread, and `done` is called there afterwards.
    /// Call this again then, since only one is built at a time.
    pub fn prepare(&mut self, frame: &Frame, done: impl FnOnce() + Send + 'static) -> bool {
        self.pipelines.collect(false);
        if self.pipelines.get(&frame.shader).is_some() {
            return true;
        }
        if self.pipelines.building.is_none() {
            let (send, receive) = mpsc::channel();
            let (device, layout, shader) = (self.device.clone(), self.layout.clone(), frame.shader.clone());
            let work = move || {
                // Nobody listens anymore if the window was closed.
                let _ = send.send(build(&device, &layout, &shader));
                done();
            };
            // Shader compilers can need more than the usual stack.
            let thread = std::thread::Builder::new().name("shader".into()).stack_size(16 << 20);
            match thread.spawn(work) {
                Ok(_) => self.pipelines.building = Some((frame.shader.clone(), receive)),
                // Then it is built while starting the picture.
                Err(_) => return true,
            }
        }
        false
    }

    /// Returns the pipeline for a shader, and waits for it if necessary.
    fn pipeline(&mut self, shader: &Arc<str>) -> Built {
        if self.pipelines.building.as_ref().is_some_and(|(s, _)| s == shader) {
            self.pipelines.collect(true);
        }
        if let Some(built) = self.pipelines.get(shader) {
            return built.clone();
        }
        let built = build(&self.device, &self.layout, shader);
        self.pipelines.add(shader.clone(), built.clone());
        built
    }

    fn wait(&self) -> Result<(), Error> {
        let result = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.check()?;
        result.map(|_| ()).map_err(|e| Error(format!("the GPU did not finish: {e}")))
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        self.failure.lock().unwrap().take().map_or(Ok(()), |e| Err(Error(e)))
    }
}

/// Has the driver build a shader.
fn build(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, shader: &str) -> Built {
    // These only catch errors from this thread, so they don't mix with drawing.
    use wgpu::ErrorFilter::{Internal, OutOfMemory, Validation};
    let scopes = [Internal, OutOfMemory, Validation].map(|filter| device.push_error_scope(filter));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("scene"),
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    // This says what is wrong with a shader, which the errors don't.
    let messages = pollster::block_on(module.get_compilation_info()).messages;
    let wrong = messages.into_iter().find(|m| m.message_type == wgpu::CompilationMessageType::Error);
    let pipeline = wrong.is_none().then(|| {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(layout)],
            ..Default::default()
        });
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&layout),
            module: &module,
            entry_point: Some("studio_main"),
            compilation_options: Default::default(),
            cache: None,
        })
    });
    // The last one goes first.
    let errors: Vec<wgpu::Error> = scopes.into_iter().rev().filter_map(|s| pollster::block_on(s.pop())).collect();
    match (wrong, errors.first(), pipeline) {
        (Some(m), ..) => Err(Error(format!("a node's shader is not valid: {}", m.message.trim()))),
        (_, Some(e), _) => Err(Error(e.to_string())),
        (_, _, pipeline) => pipeline.ok_or(Error("building a shader failed".into())),
    }
}
