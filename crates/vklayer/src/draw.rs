//! Draws the pictures onto a game's frames, right before they're shown.
//!
//! Everything here runs inside the game, on the thread that presents its frames. Nothing may
//! panic or block for long, and whatever goes wrong, the game's own frame still has to be
//! presented: a failure only ever costs the overlay.

use std::collections::HashMap;
use std::ffi::c_void;

use ash::vk::{self, Handle};
use windows::Win32::System::SystemInformation::GetTickCount64;

use crate::surface::{Place, SLOTS, Seen, Surface};

/// How the loader wants to be told about queues and command buffers a layer made itself.
pub type SetLoaderData = unsafe extern "system" fn(vk::Device, *mut c_void) -> vk::Result;

const SHADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/overlay.spv"));
/// Milliseconds between looks for pictures while the app isn't running.
const LOOK: u64 = 1000;
/// The longest to wait for the graphics card to finish an earlier frame, in nanoseconds.
const PATIENCE: u64 = 500_000_000;

#[derive(Clone, Copy)]
pub struct Queue {
    pub handle: vk::Queue,
    pub family: u32,
    pub graphics: bool,
}

/// What every swapchain of a device draws with.
#[derive(Default)]
struct Shared {
    module: vk::ShaderModule,
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    sets: [vk::DescriptorSet; SLOTS],
}

/// A picture as the graphics card has it.
struct Tile {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    /// Where its pixels are put before they're copied into the image.
    staging: vk::Buffer,
    staging_memory: vk::DeviceMemory,
    mapped: *mut u8,
    width: u32,
    height: u32,
    /// Its colours are read as sRGB, for swapchains that are written that way.
    srgb: bool,
    generation: Option<u32>,
    /// The frame whose commands last copied pixels in, which have to be done before more go in.
    copied: vk::Fence,
    /// Where it goes, while it's to be drawn.
    place: Option<Place>,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            staging: vk::Buffer::null(),
            staging_memory: vk::DeviceMemory::null(),
            mapped: std::ptr::null_mut(),
            width: 0,
            height: 0,
            srgb: false,
            generation: None,
            copied: vk::Fence::null(),
            place: None,
        }
    }
}

/// What drawing onto one image of a swapchain takes.
struct Frame {
    commands: vk::CommandBuffer,
    /// Signalled once the commands have run.
    fence: vk::Fence,
    /// Signalled for the game's present to wait on.
    done: vk::Semaphore,
}

/// A swapchain that can be drawn onto.
#[derive(Default)]
struct Target {
    extent: vk::Extent2D,
    srgb: bool,
    views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    pass: vk::RenderPass,
    pipeline: vk::Pipeline,
    pool: vk::CommandPool,
    /// The queue family `pool` and `frames` were made for.
    family: u32,
    frames: Vec<Frame>,
    /// Something failed on it: it's left alone from then on.
    broken: bool,
}

pub struct Renderer {
    device: ash::Device,
    swapchain: ash::khr::swapchain::DeviceFn,
    memory: vk::PhysicalDeviceMemoryProperties,
    set_loader_data: Option<SetLoaderData>,
    queues: Vec<Queue>,
    shared: Option<Shared>,
    tiles: [Tile; SLOTS],
    surfaces: [Option<Surface>; SLOTS],
    looked: u64,
    targets: HashMap<u64, Target>,
    pixels: Vec<u8>,
}

// Only ever used under the lock its device is kept behind.
unsafe impl Send for Renderer {}

fn is_srgb(format: vk::Format) -> bool {
    matches!(
        format,
        vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB | vk::Format::A8B8G8R8_SRGB_PACK32
    )
}

impl Renderer {
    pub fn new(
        device: ash::Device,
        swapchain: ash::khr::swapchain::DeviceFn,
        memory: vk::PhysicalDeviceMemoryProperties,
        set_loader_data: Option<SetLoaderData>,
        queues: Vec<Queue>,
    ) -> Self {
        Self {
            device,
            swapchain,
            memory,
            set_loader_data,
            queues,
            shared: None,
            tiles: Default::default(),
            surfaces: Default::default(),
            looked: 0,
            targets: HashMap::new(),
            pixels: Vec::new(),
        }
    }

    /// Remembers a queue the game asked for, with the family it belongs to.
    pub fn add_queue(&mut self, queue: Queue) {
        if !self.queues.iter().any(|known| known.handle == queue.handle) {
            self.queues.push(queue);
        }
    }

    unsafe fn shared(&mut self) -> Result<(), vk::Result> {
        if self.shared.is_some() {
            return Ok(());
        }
        let device = &self.device;
        let mut shared = Shared::default();
        let made = (|| unsafe {
            let code = ash::util::read_spv(&mut std::io::Cursor::new(SHADER))
                .map_err(|_| vk::Result::ERROR_INITIALIZATION_FAILED)?;
            let module = vk::ShaderModuleCreateInfo::default().code(&code);
            shared.module = device.create_shader_module(&module, None)?;

            let sampler = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
            shared.sampler = device.create_sampler(&sampler, None)?;

            let binding = |index, kind| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(index)
                    .descriptor_type(kind)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            };
            let bindings = [
                binding(0, vk::DescriptorType::SAMPLED_IMAGE),
                binding(1, vk::DescriptorType::SAMPLER),
            ];
            let set_layout = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
            shared.set_layout = device.create_descriptor_set_layout(&set_layout, None)?;

            let set_layouts = [shared.set_layout];
            let layout = vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts);
            shared.layout = device.create_pipeline_layout(&layout, None)?;

            let size = |kind| vk::DescriptorPoolSize {
                ty: kind,
                descriptor_count: SLOTS as u32,
            };
            let sizes = [
                size(vk::DescriptorType::SAMPLED_IMAGE),
                size(vk::DescriptorType::SAMPLER),
            ];
            let pool = vk::DescriptorPoolCreateInfo::default()
                .max_sets(SLOTS as u32)
                .pool_sizes(&sizes);
            shared.pool = device.create_descriptor_pool(&pool, None)?;

            let layouts = [shared.set_layout; SLOTS];
            let sets = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(shared.pool)
                .set_layouts(&layouts);
            for (set, made) in shared
                .sets
                .iter_mut()
                .zip(device.allocate_descriptor_sets(&sets)?)
            {
                *set = made;
            }
            Ok(())
        })();
        match made {
            Ok(()) => {
                self.shared = Some(shared);
                Ok(())
            }
            Err(e) => {
                unsafe { self.destroy_shared(&shared) };
                Err(e)
            }
        }
    }

    unsafe fn destroy_shared(&self, shared: &Shared) {
        let device = &self.device;
        unsafe {
            // Its sets go with the pool.
            device.destroy_descriptor_pool(shared.pool, None);
            device.destroy_pipeline_layout(shared.layout, None);
            device.destroy_descriptor_set_layout(shared.set_layout, None);
            device.destroy_sampler(shared.sampler, None);
            device.destroy_shader_module(shared.module, None);
        }
    }

    /// The game made a swapchain: get ready to draw onto its images.
    pub unsafe fn swapchain_created(
        &mut self,
        info: &vk::SwapchainCreateInfoKHR<'_>,
        swapchain: vk::SwapchainKHR,
    ) {
        // The images have to allow being drawn to, which games' always do.
        if !info
            .image_usage
            .contains(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            || unsafe { self.shared() }.is_err()
        {
            return;
        }
        let mut target = Target {
            extent: info.image_extent,
            srgb: is_srgb(info.image_format),
            ..Default::default()
        };
        match unsafe { self.build(&mut target, info.image_format, swapchain) } {
            Ok(()) => {
                self.targets.insert(swapchain.as_raw(), target);
            }
            Err(_) => unsafe { self.destroy_target(&target) },
        }
    }

    unsafe fn build(
        &self,
        target: &mut Target,
        format: vk::Format,
        swapchain: vk::SwapchainKHR,
    ) -> Result<(), vk::Result> {
        let device = &self.device;
        let Some(shared) = &self.shared else {
            return Err(vk::Result::ERROR_INITIALIZATION_FAILED);
        };
        unsafe {
            let handle = device.handle();
            let get = self.swapchain.get_swapchain_images_khr;
            let mut count = 0;
            get(handle, swapchain, &mut count, std::ptr::null_mut()).result()?;
            let mut images = vec![vk::Image::null(); count as usize];
            get(handle, swapchain, &mut count, images.as_mut_ptr()).result()?;
            images.truncate(count as usize);

            // What the game drew stays; the picture goes on top of it.
            let attachments = [vk::AttachmentDescription::default()
                .format(format)
                .samples(vk::SampleCountFlags::TYPE_1)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE)
                .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
                .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
                .initial_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .final_layout(vk::ImageLayout::PRESENT_SRC_KHR)];
            let colour = [vk::AttachmentReference {
                attachment: 0,
                layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            }];
            let subpasses = [vk::SubpassDescription::default()
                .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
                .color_attachments(&colour)];
            let dependencies = [vk::SubpassDependency::default()
                .src_subpass(vk::SUBPASS_EXTERNAL)
                .dst_subpass(0)
                .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(
                    vk::AccessFlags::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                )];
            let pass = vk::RenderPassCreateInfo::default()
                .attachments(&attachments)
                .subpasses(&subpasses)
                .dependencies(&dependencies);
            target.pass = device.create_render_pass(&pass, None)?;

            for image in images {
                let view = vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format)
                    .subresource_range(WHOLE);
                let view = device.create_image_view(&view, None)?;
                target.views.push(view);
                let views = [view];
                let framebuffer = vk::FramebufferCreateInfo::default()
                    .render_pass(target.pass)
                    .attachments(&views)
                    .width(target.extent.width)
                    .height(target.extent.height)
                    .layers(1);
                target
                    .framebuffers
                    .push(device.create_framebuffer(&framebuffer, None)?);
            }

            let stage = |stage, name| {
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(stage)
                    .module(shared.module)
                    .name(name)
            };
            let stages = [
                stage(vk::ShaderStageFlags::VERTEX, c"vs"),
                stage(vk::ShaderStageFlags::FRAGMENT, c"fs"),
            ];
            let vertices = vk::PipelineVertexInputStateCreateInfo::default();
            let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            // Where each picture goes is set as it's drawn.
            let viewport = vk::PipelineViewportStateCreateInfo::default()
                .viewport_count(1)
                .scissor_count(1);
            let raster = vk::PipelineRasterizationStateCreateInfo::default()
                .polygon_mode(vk::PolygonMode::FILL)
                .cull_mode(vk::CullModeFlags::NONE)
                .line_width(1.0);
            let samples = vk::PipelineMultisampleStateCreateInfo::default()
                .rasterization_samples(vk::SampleCountFlags::TYPE_1);
            // The pictures' colours come multiplied by their alpha. The game's own alpha is
            // left as it is.
            let blends = [vk::PipelineColorBlendAttachmentState::default()
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::ONE)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD)
                .color_write_mask(
                    vk::ColorComponentFlags::R
                        | vk::ColorComponentFlags::G
                        | vk::ColorComponentFlags::B,
                )];
            let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blends);
            let dynamic = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
            let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
            let pipeline = vk::GraphicsPipelineCreateInfo::default()
                .stages(&stages)
                .vertex_input_state(&vertices)
                .input_assembly_state(&assembly)
                .viewport_state(&viewport)
                .rasterization_state(&raster)
                .multisample_state(&samples)
                .color_blend_state(&blend)
                .dynamic_state(&dynamic)
                .layout(shared.layout)
                .render_pass(target.pass);
            let pipelines = device
                .create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline], None)
                .map_err(|(_, e)| e)?;
            target.pipeline = pipelines
                .first()
                .copied()
                .ok_or(vk::Result::ERROR_INITIALIZATION_FAILED)?;
        }
        Ok(())
    }

    /// Makes what's needed to record and submit commands for each image, on `family`.
    unsafe fn frames(&self, target: &mut Target, family: u32) -> Result<(), vk::Result> {
        if !target.frames.is_empty() {
            return if target.family == family {
                Ok(())
            } else {
                // A game presenting from two kinds of queue isn't worth following.
                Err(vk::Result::ERROR_FEATURE_NOT_PRESENT)
            };
        }
        let device = &self.device;
        unsafe {
            let pool = vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                .queue_family_index(family);
            target.pool = device.create_command_pool(&pool, None)?;
            target.family = family;
            let buffers = vk::CommandBufferAllocateInfo::default()
                .command_pool(target.pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(target.views.len() as u32);
            for commands in device.allocate_command_buffers(&buffers)? {
                // Command buffers a layer makes aren't the loader's until it's told.
                if let Some(set) = self.set_loader_data {
                    set(device.handle(), commands.as_raw() as *mut c_void).result()?;
                }
                let fence = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
                let fence = device.create_fence(&fence, None)?;
                target.frames.push(Frame {
                    commands,
                    fence,
                    done: vk::Semaphore::null(),
                });
                let done = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
                if let Some(frame) = target.frames.last_mut() {
                    frame.done = done;
                }
            }
        }
        Ok(())
    }

    unsafe fn destroy_target(&self, target: &Target) {
        let device = &self.device;
        unsafe {
            let fences: Vec<vk::Fence> = target.frames.iter().map(|frame| frame.fence).collect();
            if !fences.is_empty() {
                let _ = device.wait_for_fences(&fences, true, PATIENCE);
            }
            for frame in &target.frames {
                device.destroy_fence(frame.fence, None);
                device.destroy_semaphore(frame.done, None);
            }
            // Its command buffers go with the pool.
            device.destroy_command_pool(target.pool, None);
            device.destroy_pipeline(target.pipeline, None);
            for framebuffer in &target.framebuffers {
                device.destroy_framebuffer(*framebuffer, None);
            }
            for view in &target.views {
                device.destroy_image_view(*view, None);
            }
            device.destroy_render_pass(target.pass, None);
        }
    }

    /// The game is about to destroy a swapchain.
    pub unsafe fn swapchain_destroyed(&mut self, swapchain: vk::SwapchainKHR) {
        if let Some(target) = self.targets.remove(&swapchain.as_raw()) {
            unsafe { self.destroy_target(&target) };
        }
    }

    /// The game is about to destroy the device.
    pub unsafe fn destroy(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            for (_, target) in std::mem::take(&mut self.targets) {
                self.destroy_target(&target);
            }
            for tile in std::mem::take(&mut self.tiles) {
                self.destroy_tile(&tile);
            }
            if let Some(shared) = self.shared.take() {
                self.destroy_shared(&shared);
            }
        }
    }

    fn memory_type(&self, allowed: u32, wanted: vk::MemoryPropertyFlags) -> Option<u32> {
        (0..self.memory.memory_type_count.min(32)).find(|&index| {
            allowed & (1 << index) != 0
                && self
                    .memory
                    .memory_types
                    .get(index as usize)
                    .is_some_and(|kind| kind.property_flags.contains(wanted))
        })
    }

    unsafe fn destroy_tile(&self, tile: &Tile) {
        let device = &self.device;
        unsafe {
            device.destroy_image_view(tile.view, None);
            device.destroy_image(tile.image, None);
            device.free_memory(tile.memory, None);
            device.destroy_buffer(tile.staging, None);
            // Freeing mapped memory unmaps it.
            device.free_memory(tile.staging_memory, None);
        }
    }

    unsafe fn build_tile(&self, tile: &mut Tile) -> Result<(), vk::Result> {
        let device = &self.device;
        let none = vk::Result::ERROR_FEATURE_NOT_PRESENT;
        let format = if tile.srgb {
            vk::Format::B8G8R8A8_SRGB
        } else {
            vk::Format::B8G8R8A8_UNORM
        };
        unsafe {
            let image = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D {
                    width: tile.width,
                    height: tile.height,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED);
            tile.image = device.create_image(&image, None)?;
            let needs = device.get_image_memory_requirements(tile.image);
            let kind = self
                .memory_type(
                    needs.memory_type_bits,
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                )
                .ok_or(none)?;
            let memory = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(kind);
            tile.memory = device.allocate_memory(&memory, None)?;
            device.bind_image_memory(tile.image, tile.memory, 0)?;
            let view = vk::ImageViewCreateInfo::default()
                .image(tile.image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(WHOLE);
            tile.view = device.create_image_view(&view, None)?;

            let size = u64::from(tile.width) * u64::from(tile.height) * 4;
            let staging = vk::BufferCreateInfo::default()
                .size(size)
                .usage(vk::BufferUsageFlags::TRANSFER_SRC)
                .sharing_mode(vk::SharingMode::EXCLUSIVE);
            tile.staging = device.create_buffer(&staging, None)?;
            let needs = device.get_buffer_memory_requirements(tile.staging);
            let visible =
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
            let kind = self
                .memory_type(needs.memory_type_bits, visible)
                .ok_or(none)?;
            let memory = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(kind);
            tile.staging_memory = device.allocate_memory(&memory, None)?;
            device.bind_buffer_memory(tile.staging, tile.staging_memory, 0)?;
            tile.mapped = device
                .map_memory(tile.staging_memory, 0, size, vk::MemoryMapFlags::empty())?
                .cast();
        }
        Ok(())
    }

    /// Makes picture `slot` the given size and kind, replacing what it was.
    unsafe fn resize_tile(
        &mut self,
        queue: vk::Queue,
        slot: usize,
        (width, height): (u32, u32),
        srgb: bool,
    ) -> Result<(), vk::Result> {
        let Some(set) = self
            .shared
            .as_ref()
            .and_then(|shared| shared.sets.get(slot))
        else {
            return Err(vk::Result::ERROR_INITIALIZATION_FAILED);
        };
        let (set, sampler) = (*set, self.shared.as_ref().map(|shared| shared.sampler));
        let Some(old) = self.tiles.get_mut(slot).map(std::mem::take) else {
            return Err(vk::Result::ERROR_INITIALIZATION_FAILED);
        };
        unsafe {
            // Frames still on their way to the screen may be using the old one.
            if old.view != vk::ImageView::null() {
                self.device.queue_wait_idle(queue)?;
            }
            self.destroy_tile(&old);
            let mut tile = Tile {
                width,
                height,
                srgb,
                ..Default::default()
            };
            if let Err(e) = self.build_tile(&mut tile) {
                self.destroy_tile(&tile);
                return Err(e);
            }
            let image = [vk::DescriptorImageInfo::default()
                .image_view(tile.view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let sampler = [vk::DescriptorImageInfo::default().sampler(sampler.unwrap_or_default())];
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&image),
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&sampler),
            ];
            self.device.update_descriptor_sets(&writes, &[]);
            if let Some(place) = self.tiles.get_mut(slot) {
                *place = tile;
            }
        }
        Ok(())
    }

    /// Finds the pictures the app has made since the last look.
    fn open_surfaces(&mut self) {
        if self.surfaces.iter().all(Option::is_some) {
            return;
        }
        let now = unsafe { GetTickCount64() };
        if now.saturating_sub(self.looked) < LOOK {
            return;
        }
        self.looked = now;
        for (slot, surface) in self.surfaces.iter_mut().enumerate() {
            if surface.is_none() {
                *surface = Surface::open(slot);
            }
        }
    }

    /// Brings picture `slot` up to date with what the app shows. Returns whether its pixels
    /// have to be copied to the graphics card again.
    unsafe fn refresh(&mut self, queue: vk::Queue, slot: usize, srgb: bool) -> bool {
        let Some(tile) = self.tiles.get(slot) else {
            return false;
        };
        let usable = tile.view != vk::ImageView::null() && tile.srgb == srgb;
        let (seen, copied) = (tile.generation.filter(|_| usable), tile.copied);
        let Some(Some(surface)) = self.surfaces.get(slot) else {
            return false;
        };
        let (place, generation) = match surface.read(seen, &mut self.pixels) {
            Seen::Hidden => {
                if let Some(tile) = self.tiles.get_mut(slot) {
                    tile.place = None;
                }
                return false;
            }
            Seen::Busy => return false,
            Seen::Shown { place, generation } => (place, generation),
        };
        if seen == Some(generation) {
            if let Some(tile) = self.tiles.get_mut(slot) {
                tile.place = Some(place);
            }
            return false;
        }
        unsafe {
            // The pixels put in last time have to have left the staging memory.
            if copied != vk::Fence::null()
                && self
                    .device
                    .wait_for_fences(&[copied], true, PATIENCE)
                    .is_err()
            {
                return false;
            }
            let size = (place.width, place.height);
            let fits = self
                .tiles
                .get(slot)
                .is_some_and(|tile| usable && (tile.width, tile.height) == size);
            if !fits && self.resize_tile(queue, slot, size, srgb).is_err() {
                return false;
            }
        }
        let Some(tile) = self.tiles.get_mut(slot) else {
            return false;
        };
        let length = tile.width as usize * tile.height as usize * 4;
        if tile.mapped.is_null() || self.pixels.len() != length {
            return false;
        }
        unsafe { std::ptr::copy_nonoverlapping(self.pixels.as_ptr(), tile.mapped, length) };
        tile.generation = Some(generation);
        tile.place = Some(place);
        true
    }

    /// Presents a frame of the game, with the pictures drawn onto it if there are any.
    pub unsafe fn present(
        &mut self,
        queue: vk::Queue,
        info: *const vk::PresentInfoKHR<'_>,
    ) -> vk::Result {
        let present = self.swapchain.queue_present_khr;
        unsafe {
            let given = &*info;
            if given.swapchain_count != 1
                || given.p_swapchains.is_null()
                || given.p_image_indices.is_null()
            {
                return present(queue, info);
            }
            let waits = if given.wait_semaphore_count == 0 || given.p_wait_semaphores.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(
                    given.p_wait_semaphores,
                    given.wait_semaphore_count as usize,
                )
            };
            let key = (*given.p_swapchains).as_raw();
            let Some(mut target) = self.targets.remove(&key) else {
                return present(queue, info);
            };
            let done = if target.broken {
                None
            } else {
                self.draw(queue, &mut target, *given.p_image_indices, waits)
            };
            self.targets.insert(key, target);
            match done {
                // The game's frame now waits for the drawing instead of what it waited for,
                // which the drawing waited for in its place.
                Some(done) => {
                    let mut ours = *given;
                    ours.wait_semaphore_count = 1;
                    ours.p_wait_semaphores = &done;
                    present(queue, &ours)
                }
                None => present(queue, info),
            }
        }
    }

    /// Draws the pictures onto image `index` of `target`. Returns the semaphore that's
    /// signalled when that's done, or `None` if nothing was drawn.
    unsafe fn draw(
        &mut self,
        queue: vk::Queue,
        target: &mut Target,
        index: u32,
        waits: &[vk::Semaphore],
    ) -> Option<vk::Semaphore> {
        // The game keeps other threads off this queue for the call, so it's the one to use.
        let family = self
            .queues
            .iter()
            .find(|known| known.handle == queue && known.graphics)?
            .family;
        self.open_surfaces();
        let mut fresh = [false; SLOTS];
        for (slot, fresh) in fresh.iter_mut().enumerate() {
            *fresh = unsafe { self.refresh(queue, slot, target.srgb) };
        }
        let usable = |tile: &Tile| tile.view != vk::ImageView::null() && tile.srgb == target.srgb;
        if !self
            .tiles
            .iter()
            .any(|tile| tile.place.is_some() && usable(tile))
        {
            return None;
        }

        let drawn = unsafe { self.record(queue, target, family, index, waits, &fresh) };
        match drawn {
            Ok(done) => {
                for (tile, surface) in self.tiles.iter().zip(&self.surfaces) {
                    if let (Some(_), Some(surface)) = (tile.place, surface) {
                        surface.mark_drawn();
                    }
                }
                done
            }
            Err(_) => {
                target.broken = true;
                None
            }
        }
    }

    unsafe fn record(
        &mut self,
        queue: vk::Queue,
        target: &mut Target,
        family: u32,
        index: u32,
        waits: &[vk::Semaphore],
        fresh: &[bool; SLOTS],
    ) -> Result<Option<vk::Semaphore>, vk::Result> {
        unsafe { self.frames(target, family)? };
        let wrong = vk::Result::ERROR_INITIALIZATION_FAILED;
        let (Some(frame), Some(framebuffer), Some(shared)) = (
            target.frames.get(index as usize),
            target.framebuffers.get(index as usize),
            self.shared.as_ref(),
        ) else {
            return Err(wrong);
        };
        let device = &self.device;
        unsafe {
            // The last frame drawn onto this image is still on its way: let this one go as
            // the game made it.
            if device
                .wait_for_fences(&[frame.fence], true, PATIENCE)
                .is_err()
            {
                return Ok(None);
            }
            let commands = frame.commands;
            device.begin_command_buffer(
                commands,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;

            for (tile, _) in self.tiles.iter().zip(fresh).filter(|(_, fresh)| **fresh) {
                let barrier = |from, to, before, after| {
                    vk::ImageMemoryBarrier::default()
                        .old_layout(from)
                        .new_layout(to)
                        .src_access_mask(before)
                        .dst_access_mask(after)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .image(tile.image)
                        .subresource_range(WHOLE)
                };
                // All of it is written, so what it held doesn't matter.
                device.cmd_pipeline_barrier(
                    commands,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier(
                        vk::ImageLayout::UNDEFINED,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::AccessFlags::empty(),
                        vk::AccessFlags::TRANSFER_WRITE,
                    )],
                );
                let region = vk::BufferImageCopy::default()
                    .image_subresource(vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    })
                    .image_extent(vk::Extent3D {
                        width: tile.width,
                        height: tile.height,
                        depth: 1,
                    });
                device.cmd_copy_buffer_to_image(
                    commands,
                    tile.staging,
                    tile.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
                device.cmd_pipeline_barrier(
                    commands,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier(
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::AccessFlags::SHADER_READ,
                    )],
                );
            }

            let whole = vk::Rect2D {
                offset: vk::Offset2D::default(),
                extent: target.extent,
            };
            device.cmd_begin_render_pass(
                commands,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(target.pass)
                    .framebuffer(*framebuffer)
                    .render_area(whole),
                vk::SubpassContents::INLINE,
            );
            device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::GRAPHICS, target.pipeline);
            for (tile, set) in self.tiles.iter().zip(&shared.sets) {
                let Some(area) = tile
                    .place
                    .filter(|_| tile.view != vk::ImageView::null() && tile.srgb == target.srgb)
                    .and_then(|place| area(place, target.extent))
                else {
                    continue;
                };
                device.cmd_set_viewport(commands, 0, &[area.0]);
                device.cmd_set_scissor(commands, 0, &[area.1]);
                device.cmd_bind_descriptor_sets(
                    commands,
                    vk::PipelineBindPoint::GRAPHICS,
                    shared.layout,
                    0,
                    &[*set],
                    &[],
                );
                device.cmd_draw(commands, 3, 1, 0, 0);
            }
            device.cmd_end_render_pass(commands);
            device.end_command_buffer(commands)?;

            // It waits for what the game's present would have waited for.
            let stages = vec![vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT; waits.len()];
            let (buffers, signals) = ([commands], [frame.done]);
            let submit = vk::SubmitInfo::default()
                .wait_semaphores(waits)
                .wait_dst_stage_mask(&stages)
                .command_buffers(&buffers)
                .signal_semaphores(&signals);
            device.reset_fences(&[frame.fence])?;
            device.queue_submit(queue, &[submit], frame.fence)?;
            let (fence, done) = (frame.fence, frame.done);
            for (tile, _) in self
                .tiles
                .iter_mut()
                .zip(fresh)
                .filter(|(_, fresh)| **fresh)
            {
                tile.copied = fence;
            }
            Ok(Some(done))
        }
    }
}

const WHOLE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

/// Where a picture lands on a frame of size `extent`, which may not be the screen's: the
/// viewport it's drawn into and the part of that which is on the frame.
fn area(place: Place, extent: vk::Extent2D) -> Option<(vk::Viewport, vk::Rect2D)> {
    let across = extent.width as f32 / place.screen_width as f32;
    let down = extent.height as f32 / place.screen_height as f32;
    let viewport = vk::Viewport {
        x: place.x as f32 * across,
        y: place.y as f32 * down,
        width: place.width as f32 * across,
        height: place.height as f32 * down,
        min_depth: 0.0,
        max_depth: 1.0,
    };
    let left = viewport.x.max(0.0);
    let top = viewport.y.max(0.0);
    let right = (viewport.x + viewport.width).min(extent.width as f32);
    let bottom = (viewport.y + viewport.height).min(extent.height as f32);
    if right - left < 1.0 || bottom - top < 1.0 {
        return None;
    }
    let scissor = vk::Rect2D {
        offset: vk::Offset2D {
            x: left as i32,
            y: top as i32,
        },
        extent: vk::Extent2D {
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        },
    };
    Some((viewport, scissor))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(x: i32, y: i32, width: u32, height: u32) -> Place {
        Place {
            x,
            y,
            width,
            height,
            screen_width: 2560,
            screen_height: 1440,
        }
    }

    #[test]
    fn pictures_scale_with_the_frame() {
        let half = vk::Extent2D {
            width: 1280,
            height: 720,
        };
        let (viewport, scissor) = area(place(100, 200, 640, 1440), half).unwrap();
        assert_eq!((viewport.x, viewport.y), (50.0, 100.0));
        assert_eq!((viewport.width, viewport.height), (320.0, 720.0));
        // What hangs over the bottom is cut off.
        assert_eq!((scissor.offset.y, scissor.extent.height), (100, 620));
    }

    #[test]
    fn pictures_off_the_frame_arent_drawn() {
        let full = vk::Extent2D {
            width: 2560,
            height: 1440,
        };
        assert!(area(place(2560, 0, 100, 100), full).is_none());
        assert!(area(place(-200, 0, 100, 100), full).is_none());
        let (_, scissor) = area(place(-50, 0, 100, 100), full).unwrap();
        assert_eq!((scissor.offset.x, scissor.extent.width), (0, 50));
    }
}
