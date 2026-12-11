//! cargo run --release -p crystoleum-vklayer --example window -- [seconds]
//!
//! A bare Vulkan window that clears itself to one colour, for trying the layer on. It also
//! plays the app's part: it publishes a test picture for itself to draw. Run it with the
//! layer switched on:
//!
//!   VK_LAYER_PATH=<folder with the layer's json> VK_INSTANCE_LAYERS=VK_LAYER_CRYSTOLEUM_overlay

use std::time::{Duration, Instant};

use ash::vk;
use crystoleum_vklayer::surface::{Place, Surface};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

const SIZE: (u32, u32) = (800, 600);

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// A picture with a different opaque colour in each quarter and a see-through middle.
fn picture(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let middle = (width / 4..width * 3 / 4).contains(&x)
                && (height / 4..height * 3 / 4).contains(&y);
            // Blue, green, red, alpha, the colours multiplied by the alpha.
            let pixel = match (middle, x < width / 2, y < height / 2) {
                (true, _, _) => [0, 0, 0, 0],
                (_, true, true) => [0, 0, 255, 255],
                (_, false, true) => [0, 255, 0, 255],
                (_, true, false) => [255, 0, 0, 255],
                (_, false, false) => [128, 128, 128, 128],
            };
            pixels.extend_from_slice(&pixel);
        }
    }
    pixels
}

fn main() {
    let seconds: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    unsafe { run(Duration::from_secs(seconds)) }.expect("vulkan");
}

unsafe fn run(length: Duration) -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = w!("CrystoleumLayerTest");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        });
        // On top, so it can be looked at even behind a game.
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class,
            w!("Layer test"),
            WS_POPUP,
            60,
            60,
            SIZE.0 as i32,
            SIZE.1 as i32,
            None,
            None,
            Some(module.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let entry = ash::Entry::load()?;
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
        let extensions = [
            ash::khr::surface::NAME.as_ptr(),
            ash::khr::win32_surface::NAME.as_ptr(),
        ];
        let instance = entry.create_instance(
            &vk::InstanceCreateInfo::default()
                .application_info(&app)
                .enabled_extension_names(&extensions),
            None,
        )?;
        let surfaces = ash::khr::surface::Instance::new(&entry, &instance);
        let surface = ash::khr::win32_surface::Instance::new(&entry, &instance)
            .create_win32_surface(
                &vk::Win32SurfaceCreateInfoKHR::default()
                    .hinstance(module.0 as isize)
                    .hwnd(hwnd.0 as isize),
                None,
            )?;

        let card = *instance
            .enumerate_physical_devices()?
            .first()
            .ok_or("no graphics card")?;
        let family = instance
            .get_physical_device_queue_family_properties(card)
            .iter()
            .enumerate()
            .position(|(index, family)| {
                family.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                    && surfaces
                        .get_physical_device_surface_support(card, index as u32, surface)
                        .unwrap_or(false)
            })
            .ok_or("no queue to present from")? as u32;
        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&priorities)];
        let device_extensions = [ash::khr::swapchain::NAME.as_ptr()];
        let device = instance.create_device(
            card,
            &vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_extension_names(&device_extensions),
            None,
        )?;
        let queue = device.get_device_queue(family, 0);

        let formats = surfaces.get_physical_device_surface_formats(card, surface)?;
        let srgb = std::env::var_os("TEST_SRGB").is_some();
        let wanted = if srgb {
            vk::Format::B8G8R8A8_SRGB
        } else {
            vk::Format::B8G8R8A8_UNORM
        };
        let format = formats
            .iter()
            .find(|f| f.format == wanted)
            .or(formats.first())
            .ok_or("no surface format")?;
        let extent = vk::Extent2D {
            width: SIZE.0,
            height: SIZE.1,
        };
        let swapchains = ash::khr::swapchain::Device::new(&instance, &device);
        let swapchain = swapchains.create_swapchain(
            &vk::SwapchainCreateInfoKHR::default()
                .surface(surface)
                .min_image_count(3)
                .image_format(format.format)
                .image_color_space(format.color_space)
                .image_extent(extent)
                .image_array_layers(1)
                .image_usage(
                    vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST,
                )
                .pre_transform(vk::SurfaceTransformFlagsKHR::IDENTITY)
                .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                .present_mode(vk::PresentModeKHR::FIFO),
            None,
        )?;
        let images = swapchains.get_swapchain_images(swapchain)?;

        let pool = device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                .queue_family_index(family),
            None,
        )?;
        let commands = device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .command_buffer_count(1),
        )?[0];
        let acquired = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
        let rendered = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
        let fence = device.create_fence(
            &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
            None,
        )?;

        // The app's part: a picture for this very program, as if the screen were the window.
        let picture_size = (200, 120);
        let shared = Surface::create(2).ok_or("no shared picture")?;
        let place = Place {
            x: 40,
            y: 30,
            width: picture_size.0,
            height: picture_size.1,
            screen_width: SIZE.0,
            screen_height: SIZE.1,
        };
        shared.publish(
            std::process::id(),
            place,
            &picture(picture_size.0, picture_size.1),
        );

        let whole = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let start = Instant::now();
        let mut frames = 0u32;
        while start.elapsed() < length {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            device.wait_for_fences(&[fence], true, u64::MAX)?;
            device.reset_fences(&[fence])?;
            let (index, _) =
                swapchains.acquire_next_image(swapchain, u64::MAX, acquired, vk::Fence::null())?;
            let image = images[index as usize];
            device.begin_command_buffer(commands, &vk::CommandBufferBeginInfo::default())?;
            let barrier = |from, to, before, after| {
                vk::ImageMemoryBarrier::default()
                    .old_layout(from)
                    .new_layout(to)
                    .src_access_mask(before)
                    .dst_access_mask(after)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(whole)
            };
            device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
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
            // A dark blue that no part of the picture has.
            let colour = vk::ClearColorValue {
                float32: [0.0, 0.0, 0.25, 1.0],
            };
            device.cmd_clear_color_image(
                commands,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &colour,
                &[whole],
            );
            device.cmd_pipeline_barrier(
                commands,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::empty(),
                )],
            );
            device.end_command_buffer(commands)?;
            let (waits, signals, buffers) = ([acquired], [rendered], [commands]);
            let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            device.queue_submit(
                queue,
                &[vk::SubmitInfo::default()
                    .wait_semaphores(&waits)
                    .wait_dst_stage_mask(&stages)
                    .command_buffers(&buffers)
                    .signal_semaphores(&signals)],
                fence,
            )?;
            let (chains, indices) = ([swapchain], [index]);
            swapchains.queue_present(
                queue,
                &vk::PresentInfoKHR::default()
                    .wait_semaphores(&signals)
                    .swapchains(&chains)
                    .image_indices(&indices),
            )?;
            frames += 1;
            // Halfway through, the picture moves and changes size, as the app's do.
            if frames == 120 {
                let bigger = Place {
                    x: 300,
                    y: 200,
                    width: 320,
                    height: 240,
                    ..place
                };
                shared.publish(std::process::id(), bigger, &picture(320, 240));
            }
        }
        println!(
            "{frames} frames, format {:?}, layer drew: {}",
            format.format,
            shared.drawn_by(std::process::id())
        );

        device.device_wait_idle()?;
        device.destroy_fence(fence, None);
        device.destroy_semaphore(acquired, None);
        device.destroy_semaphore(rendered, None);
        device.destroy_command_pool(pool, None);
        swapchains.destroy_swapchain(swapchain, None);
        device.destroy_device(None);
        surfaces.destroy_surface(surface, None);
        instance.destroy_instance(None);
    }
    Ok(())
}
