//! What something draws, for tests: no window is needed for that.

use std::time::Duration;

use nsh_gpu::{GpuFrame, GpuFrameParts, GpuRenderer, wgpu};

/// None where there is no GPU.
pub fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    Some(pollster::block_on(adapter.request_device(&Default::default())).unwrap())
}

/// Its pixels, row by row, after so many seconds.
pub fn drawn(gpu: &(wgpu::Device, wgpu::Queue), what: &mut impl GpuRenderer, (w, h): (u32, u32), scale: f32, time: f32) -> Vec<u8> {
    let (device, queue) = gpu;
    // A row of a copy is a multiple of 256 bytes.
    let row = (w * 4).next_multiple_of(256);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let out = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let view = target.create_view(&Default::default());
    let (time, mut events) = (Duration::from_secs_f32(time), Vec::new());
    what.render(&mut GpuFrame::new(GpuFrameParts::new(device, queue, &view, format, (w, h), scale, time, &mut encoder, &mut events)));
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &out,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = out.slice(..).get_mapped_range().unwrap();
    bytes.chunks(row as usize).flat_map(|r| r[..(w * 4) as usize].to_vec()).collect()
}
