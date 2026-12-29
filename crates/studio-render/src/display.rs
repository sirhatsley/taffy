use crate::renderer::{Picture, Renderer};
use wgpu::util::DeviceExt;

/// Shows pictures in a window, over a white page.
pub struct Display {
    pipeline: wgpu::RenderPipeline,
}

/// A picture ready to be drawn into a window.
#[derive(Clone)]
pub struct Shown {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
}

const SHADER: &str = "
struct Info {
    origin: vec2f,
    page: vec2f,
    size: vec2f,
    pixel_size: f32,
    samples: f32,
}
@group(0) @binding(0) var<uniform> info: Info;
@group(0) @binding(1) var<storage, read> image: array<vec4f>;

struct Corner { @builtin(position) at: vec4f, @location(0) place: vec2f }

@vertex fn corner(@builtin(vertex_index) i: u32) -> Corner {
    let place = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0;
    return Corner(vec4f(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0), place);
}

@fragment fn color(corner: Corner) -> @location(0) vec4f {
    let pixel = min(floor(corner.place * info.size), info.size - 1.0);
    let c = image[u32(pixel.y) * u32(info.size.x) + u32(pixel.x)] / info.samples;
    let p = info.origin + (pixel + 0.5) * info.pixel_size;
    let on_page = all(p >= vec2f(0.0)) && all(p < info.page);
    let back = select(0.0058, 1.0, on_page);
    let linear = clamp(c.rgb + (1.0 - c.a) * back, vec3f(0.0), vec3f(1.0));
    if (!ENCODE) { return vec4f(linear, 1.0); }
    let curved = 1.055 * pow(linear, vec3f(1.0 / 2.4)) - 0.055;
    return vec4f(select(curved, linear * 12.92, linear <= vec3f(0.0031308)), 1.0);
}
";

impl Display {
    /// `format` is the format of the window's surface.
    pub fn new(renderer: &Renderer, format: wgpu::TextureFormat) -> Display {
        // Some formats convert colors for the display by themselves.
        let source = format!("const ENCODE = {};\n{SHADER}", !format.is_srgb());
        let module = renderer.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("display"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = renderer.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("display"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("corner"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("color"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Display { pipeline }
    }

    /// `page` is the size of the page in scene units.
    pub fn show(&self, renderer: &Renderer, picture: &Picture, page: [f32; 2]) -> Shown {
        let view = picture.view();
        let size = view.size.map(|n| n as f32);
        let samples = picture.samples().max(1) as f32;
        let info = [view.origin[0], view.origin[1], page[0], page[1], size[0], size[1], view.pixel_size, samples];
        let info = renderer.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&info),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let entries = [&info, &picture.output].into_iter().enumerate();
        let entries: Vec<_> =
            entries.map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        let bindings = renderer.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Shown { pipeline: self.pipeline.clone(), bindings }
    }
}

impl Shown {
    /// Fills the pass's viewport, which must have the picture's size in pixels.
    pub fn draw(&self, pass: &mut wgpu::RenderPass) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}
