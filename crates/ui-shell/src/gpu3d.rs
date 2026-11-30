//! A depth-buffered 3D pass inside the egui frame (wgpu paint callback): triangles shaded by a
//! fixed light and edge lines, tested against the depth buffer eframe gives the frame
//! (`NativeOptions::depth_buffer`), so solids hide each other per pixel instead of by the
//! painter's sort of whole faces. The view draws its overlays (labels, grips, legend) with the
//! egui painter after it.

use std::sync::Arc;

use eframe::egui_wgpu::{self, wgpu};

/// The depth format eframe is asked for (`depth_buffer: 32`).
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// One vertex of a triangle: position (m), normal, colour (sRGB, as egui's).
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4],
}

/// One end of an edge line.
#[derive(Clone, Copy, Debug)]
pub struct LineVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

/// What a frame draws: triangles (three vertices each) and lines (two each).
#[derive(Default, Debug)]
pub struct Scene {
    pub triangles: Vec<Vertex>,
    pub lines: Vec<LineVertex>,
}

impl Scene {
    pub fn push_triangle(&mut self, p: [[f32; 3]; 3], n: [[f32; 3]; 3], color: [f32; 4]) {
        for i in 0..3 {
            self.triangles.push(Vertex {
                pos: p[i],
                normal: n[i],
                color,
            });
        }
    }
    pub fn push_line(&mut self, a: [f32; 3], b: [f32; 3], color: [f32; 4]) {
        self.lines.push(LineVertex { pos: a, color });
        self.lines.push(LineVertex { pos: b, color });
    }
}

const SHADER: &str = r#"
struct U { view_proj: mat4x4<f32>, light: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;

struct TriIn { @location(0) pos: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) color: vec4<f32> };
struct TriOut { @builtin(position) clip: vec4<f32>, @location(0) normal: vec3<f32>, @location(1) color: vec4<f32> };

@vertex fn vs_tri(v: TriIn) -> TriOut {
    var o: TriOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.normal = v.normal;
    o.color = v.color;
    return o;
}

@fragment fn fs_tri(i: TriOut) -> @location(0) vec4<f32> {
    // the 3D view's light: 0.55 + 0.45·cos
    let k = 0.55 + 0.45 * max(dot(normalize(i.normal), u.light.xyz), 0.0);
    return vec4<f32>(i.color.rgb * k, i.color.a);
}

struct LineIn { @location(0) pos: vec3<f32>, @location(1) color: vec4<f32> };
struct LineOut { @builtin(position) clip: vec4<f32>, @location(0) color: vec4<f32> };

@vertex fn vs_line(v: LineIn) -> LineOut {
    var o: LineOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    // pulled a hair towards the eye so edges win over the faces they bound
    o.clip.z = o.clip.z - 0.0004 * o.clip.w;
    o.color = v.color;
    return o;
}

@fragment fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    return i.color;
}
"#;

/// The GPU objects, kept in egui's callback resources.
struct Gpu {
    tri: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    tri_buf: Option<(wgpu::Buffer, u32)>,
    line_buf: Option<(wgpu::Buffer, u32)>,
}

/// Creates the pipelines once, when the app starts on wgpu.
pub fn init(rs: &egui_wgpu::RenderState) {
    let device = &rs.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("gpu3d"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gpu3d uniform"),
        size: 80,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("gpu3d"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("gpu3d"),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("gpu3d"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let target = [Some(wgpu::ColorTargetState {
        format: rs.target_format,
        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
    })];
    let depth = |bias: i32| {
        Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: bias,
                slope_scale: if bias > 0 { 1.0 } else { 0.0 },
                clamp: 0.0,
            },
        })
    };
    let f32x3 = wgpu::VertexFormat::Float32x3;
    let f32x4 = wgpu::VertexFormat::Float32x4;
    let tri_attrs = [
        wgpu::VertexAttribute {
            format: f32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: f32x3,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: f32x4,
            offset: 24,
            shader_location: 2,
        },
    ];
    let line_attrs = [
        wgpu::VertexAttribute {
            format: f32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: f32x4,
            offset: 12,
            shader_location: 1,
        },
    ];
    let pipeline = |label: &str,
                    vs: &str,
                    fs: &str,
                    stride: u64,
                    attrs: &[wgpu::VertexAttribute],
                    topology: wgpu::PrimitiveTopology,
                    bias: i32| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: stride,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &target,
            }),
            primitive: wgpu::PrimitiveState {
                topology,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth(bias),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let tri = pipeline(
        "gpu3d triangles",
        "vs_tri",
        "fs_tri",
        40,
        &tri_attrs,
        wgpu::PrimitiveTopology::TriangleList,
        2,
    );
    let line = pipeline(
        "gpu3d lines",
        "vs_line",
        "fs_line",
        28,
        &line_attrs,
        wgpu::PrimitiveTopology::LineList,
        0,
    );
    rs.renderer.write().callback_resources.insert(Gpu {
        tri,
        line,
        uniform,
        bind,
        tri_buf: None,
        line_buf: None,
    });
}

/// A frame's draw: the scene and the camera, as a paint callback.
pub struct Draw {
    pub scene: Arc<Scene>,
    /// Column-major view-projection matrix (world → clip, depth 0..1).
    pub view_proj: [[f32; 4]; 4],
    pub light: [f32; 3],
}

fn bytes_f32(v: impl Iterator<Item = f32>) -> Vec<u8> {
    v.flat_map(f32::to_ne_bytes).collect()
}

impl egui_wgpu::CallbackTrait for Draw {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        res: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(gpu) = res.get_mut::<Gpu>() else {
            return vec![];
        };
        let mut u: Vec<f32> = self.view_proj.iter().flatten().copied().collect();
        u.extend([self.light[0], self.light[1], self.light[2], 0.0]);
        queue.write_buffer(&gpu.uniform, 0, &bytes_f32(u.into_iter()));
        let upload = |data: Vec<u8>, count: u32, label: &str| -> Option<(wgpu::Buffer, u32)> {
            if count == 0 {
                return None;
            }
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: data.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, &data);
            Some((buf, count))
        };
        let tris = bytes_f32(self.scene.triangles.iter().flat_map(|v| {
            v.pos
                .into_iter()
                .chain(v.normal)
                .chain(v.color)
                .collect::<Vec<_>>()
        }));
        gpu.tri_buf = upload(tris, self.scene.triangles.len() as u32, "gpu3d tris");
        let lines = bytes_f32(
            self.scene
                .lines
                .iter()
                .flat_map(|v| v.pos.into_iter().chain(v.color).collect::<Vec<_>>()),
        );
        gpu.line_buf = upload(lines, self.scene.lines.len() as u32, "gpu3d lines");
        vec![]
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        res: &egui_wgpu::CallbackResources,
    ) {
        let Some(gpu) = res.get::<Gpu>() else { return };
        pass.set_bind_group(0, &gpu.bind, &[]);
        if let Some((buf, n)) = &gpu.tri_buf {
            pass.set_pipeline(&gpu.tri);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..*n, 0..1);
        }
        if let Some((buf, n)) = &gpu.line_buf {
            pass.set_pipeline(&gpu.line);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..*n, 0..1);
        }
    }
}
