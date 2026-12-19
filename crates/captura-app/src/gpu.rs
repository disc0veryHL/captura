//! GPU live preview of the photo pipeline: the shader in `preview.wgsl` runs the per-pixel part
//! (exposure, tone, colour, filters, vignette, grain) on a geometry-rendered picture every frame.
//! Edits that need a blur (clarity, sharpen, glow) and the final save stay on the CPU path.

use captura_core::pipeline::{GpuParams, GPU_LUT_LEN};
use eframe::egui::TextureId;
use eframe::egui_wgpu::{self, wgpu};
use image::RgbaImage;
use wgpu::util::DeviceExt;

const FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Option<std::sync::Arc<eframe::egui::mutex::RwLock<egui_wgpu::Renderer>>>,
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    ubuf: wgpu::Buffer,
    lbuf: wgpu::Buffer,
    src: Option<wgpu::TextureView>,
    out: Option<(wgpu::Texture, wgpu::TextureView, [u32; 2])>,
    bind: Option<wgpu::BindGroup>,
    tex_id: Option<TextureId>,
}

impl Gpu {
    pub fn new(rs: egui_wgpu::RenderState) -> Gpu { Gpu::from_parts(rs.device.clone(), rs.queue.clone(), Some(rs.renderer.clone())) }

    pub fn from_parts(device: wgpu::Device, queue: wgpu::Queue, renderer: Option<std::sync::Arc<eframe::egui::mutex::RwLock<egui_wgpu::Renderer>>>) -> Gpu {
        let d = &device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("preview"), source: wgpu::ShaderSource::Wgsl(include_str!("preview.wgsl").into()) });
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("preview-bgl"), entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None },
        ] });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("preview"), layout: Some(&layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(FMT.into())] }),
            primitive: wgpu::PrimitiveState::default(), depth_stencil: None, multisample: wgpu::MultisampleState::default(), multiview: None, cache: None,
        });
        let ubuf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("preview-u"), size: 48, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let lbuf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("preview-luts"), contents: &vec![0u8; GPU_LUT_LEN * 4], usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST });
        Gpu { device: device.clone(), queue: queue.clone(), renderer, pipeline, bgl, ubuf, lbuf, src: None, out: None, bind: None, tex_id: None }
    }

    /// Upload the geometry-rendered picture the shader reads (call when rotation, crop, … change).
    pub fn upload_source(&mut self, img: &RgbaImage) {
        let (d, q) = (&self.device, &self.queue);
        let size = wgpu::Extent3d { width: img.width(), height: img.height(), depth_or_array_layers: 1 };
        let tex = d.create_texture(&wgpu::TextureDescriptor { label: Some("preview-src"), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: FMT, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
        q.write_texture(wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }, img.as_raw(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * img.width()), rows_per_image: Some(img.height()) }, size);
        self.src = Some(tex.create_view(&Default::default()));
        let dims = [img.width(), img.height()];
        if self.out.as_ref().map(|o| o.2 != dims).unwrap_or(true) {
            let o = d.create_texture(&wgpu::TextureDescriptor { label: Some("preview-out"), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: FMT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
            let v = o.create_view(&Default::default());
            if let Some(r) = &self.renderer {
                let mut r = r.write();
                match self.tex_id { Some(id) => r.update_egui_texture_from_wgpu_texture(d, &v, wgpu::FilterMode::Linear, id), None => self.tex_id = Some(r.register_native_texture(d, &v, wgpu::FilterMode::Linear)) }
            }
            self.out = Some((o, v, dims));
        }
        self.bind = None;
    }

    /// Run the shader with `p`; returns the egui texture holding the result and its size.
    pub fn apply(&mut self, p: &GpuParams) -> Option<(TextureId, [u32; 2])> {
        let (d, q) = (&self.device, &self.queue);
        let (src, (_, out_view, dims)) = (self.src.as_ref()?, self.out.as_ref()?);
        let u: [f32; 12] = [0.0, 0.0, p.sat, p.vib, p.vig, p.grain, p.gscale, p.filter as f32, p.amount, 0.0, 0.0, 0.0];
        q.write_buffer(&self.ubuf, 0, bytemuck_cast(&u));
        q.write_buffer(&self.lbuf, 0, bytemuck_cast(&p.luts));
        if self.bind.is_none() {
            self.bind = Some(d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview-bg"), layout: &self.bgl, entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 1, resource: self.ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.lbuf.as_entire_binding() },
            ] }));
        }
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("preview"), color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: out_view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, self.bind.as_ref()?, &[]);
            pass.draw(0..3, 0..1);
        }
        q.submit([enc.finish()]);
        Some((self.tex_id.unwrap_or(TextureId::default()), *dims))
    }

    #[cfg(test)]
    fn read_back(&self) -> RgbaImage {
        let (d, q) = (&self.device, &self.queue);
        let (tex, _, dims) = self.out.as_ref().unwrap();
        let bpr = (dims[0] * 4).next_multiple_of(256);
        let buf = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * dims[1]) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }, wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(dims[1]) } }, wgpu::Extent3d { width: dims[0], height: dims[1], depth_or_array_layers: 1 });
        q.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        d.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
        let data = slice.get_mapped_range();
        let mut out = RgbaImage::new(dims[0], dims[1]);
        for y in 0..dims[1] { let row = &data[(y * bpr) as usize..(y * bpr + dims[0] * 4) as usize]; out.as_mut()[(y * dims[0] * 4) as usize..((y + 1) * dims[0] * 4) as usize].copy_from_slice(row); }
        out
    }
}

fn bytemuck_cast(f: &[f32]) -> &[u8] {
    // SAFETY: f32 has no padding and any bit pattern is a valid u8 sequence.
    unsafe { std::slice::from_raw_parts(f.as_ptr() as *const u8, std::mem::size_of_val(f)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use captura_core::pipeline::{self, Edits, FilterSel};

    fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let inst = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let ad = pollster_block(inst.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let (d, q) = pollster_block(ad.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        Some((d, q))
    }
    fn pollster_block<T>(f: impl std::future::Future<Output = T>) -> T {
        use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
        fn raw() -> RawWaker { RawWaker::new(std::ptr::null(), &RawWakerVTable::new(|_| raw(), |_| {}, |_| {}, |_| {})) }
        let waker = unsafe { Waker::from_raw(raw()) };
        let mut cx = Context::from_waker(&waker);
        let mut f = Box::pin(f);
        loop { if let Poll::Ready(v) = f.as_mut().poll(&mut cx) { return v; } std::thread::yield_now(); }
    }

    /// The shader must agree with the CPU pipeline (the one used for saving) within rounding.
    #[test]
    fn shader_matches_cpu_pipeline() {
        let Some((d, q)) = device() else { eprintln!("no GPU adapter, skipping"); return };
        let mut gpu = Gpu::from_parts(d, q, None);
        let src = RgbaImage::from_fn(64, 48, |x, y| image::Rgba([(x * 4) as u8, (y * 5) as u8, ((x + y) * 2) as u8, 255]));
        gpu.upload_source(&src);
        let mut cases = vec![];
        let mut e = Edits::default(); e.adj.exposure = 0.3; e.adj.contrast = 0.4; e.adj.saturation = 0.3; e.adj.temp = 0.2; cases.push(e);
        let mut e = Edits::default(); e.adj.shadows = 0.5; e.adj.highlights = -0.4; e.adj.vibrance = 0.5; e.adj.vignette = 0.5; cases.push(e);
        for (i, (id, _)) in pipeline::FILTERS.iter().enumerate() {
            if *id == "glow" { continue; }
            let mut e = Edits::default(); e.filter = Some(FilterSel { id: id.to_string(), amount: Some(0.8) }); e.adj.blacks = 0.2; let _ = i; cases.push(e);
        }
        for e in cases {
            let p = pipeline::gpu_params(&e, 64, 48).unwrap();
            gpu.apply(&p).unwrap();
            let got = gpu.read_back();
            let mut want = src.clone();
            pipeline::process_pixels(&mut want, &e);
            let worst = got.as_raw().iter().zip(want.as_raw()).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
            assert!(worst <= 3, "filter {:?}: worst channel difference {worst}", e.filter.as_ref().map(|f| f.id.clone()));
        }
    }
}
