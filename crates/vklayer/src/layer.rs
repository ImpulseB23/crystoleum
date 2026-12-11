//! The part the Vulkan loader talks to: it puts this layer between a game and the graphics
//! driver for the handful of calls the overlay needs, and passes every other call on untouched.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use ash::vk::{self, Handle};

use crate::draw::{Queue, Renderer, SetLoaderData};

/// `VkLayerFunction`: what an entry in a create info's chain carries.
const LINK_INFO: i32 = 0;
const LOADER_DATA_CALLBACK: i32 = 1;

/// `VkNegotiateLayerInterface`
#[repr(C)]
pub struct Negotiate {
    kind: i32,
    next: *mut c_void,
    version: u32,
    get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    get_physical_device_proc_addr: *const c_void,
}

/// `VkLayerInstanceCreateInfo` and `VkLayerDeviceCreateInfo`, which only differ in what
/// `payload` points to.
#[repr(C)]
struct LayerInfo {
    kind: vk::StructureType,
    next: *const c_void,
    function: i32,
    payload: *mut c_void,
}

/// `VkLayerInstanceLink`
#[repr(C)]
struct InstanceLink {
    next: *mut InstanceLink,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    get_physical_device_proc_addr: *const c_void,
}

/// `VkLayerDeviceLink`
#[repr(C)]
struct DeviceLink {
    next: *mut DeviceLink,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
}

struct InstanceData {
    instance: ash::Instance,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
}

struct DeviceData {
    device: ash::Device,
    swapchain: ash::khr::swapchain::DeviceFn,
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    /// Which of its queue families can draw.
    graphics: Vec<bool>,
    renderer: Mutex<Renderer>,
}

/// Everything the game has made that this layer sits in front of, by handle.
#[derive(Default)]
struct State {
    instances: HashMap<u64, Arc<InstanceData>>,
    /// The instance each graphics card was listed by.
    cards: HashMap<u64, u64>,
    devices: HashMap<u64, Arc<DeviceData>>,
    /// The device each queue belongs to.
    queues: HashMap<u64, u64>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn device(handle: vk::Device) -> Option<Arc<DeviceData>> {
    state().devices.get(&handle.as_raw()).cloned()
}

/// The entry of `kind` and `function` in a create info's chain.
unsafe fn layer_info(
    mut next: *const c_void,
    kind: vk::StructureType,
    function: i32,
) -> Option<*mut LayerInfo> {
    while !next.is_null() {
        let info = next as *mut LayerInfo;
        unsafe {
            if (*info).kind == kind && (*info).function == function {
                return Some(info);
            }
            next = (*info).next;
        }
    }
    None
}

unsafe extern "system" fn create_instance(
    info: *const vk::InstanceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Instance,
) -> vk::Result {
    let failed = vk::Result::ERROR_INITIALIZATION_FAILED;
    unsafe {
        let kind = vk::StructureType::LOADER_INSTANCE_CREATE_INFO;
        let Some(chain) = layer_info((*info).p_next, kind, LINK_INFO) else {
            return failed;
        };
        let link = (*chain).payload as *mut InstanceLink;
        if link.is_null() {
            return failed;
        }
        let next = (*link).get_instance_proc_addr;
        // The next layer finds its own link where this one found its.
        (*chain).payload = (*link).next.cast();

        let Some(create) = next(vk::Instance::null(), c"vkCreateInstance".as_ptr()) else {
            return failed;
        };
        let create: vk::PFN_vkCreateInstance = std::mem::transmute(create);
        let result = create(info, allocator, out);
        if result != vk::Result::SUCCESS {
            return result;
        }
        let load = |name: &CStr| std::mem::transmute(next(*out, name.as_ptr()));
        let instance = ash::Instance::load_with(load, *out);
        let cards = instance.enumerate_physical_devices().unwrap_or_default();
        let mut state = state();
        for card in cards {
            state.cards.insert(card.as_raw(), (*out).as_raw());
        }
        state.instances.insert(
            (*out).as_raw(),
            Arc::new(InstanceData {
                instance,
                get_instance_proc_addr: next,
            }),
        );
        result
    }
}

unsafe extern "system" fn destroy_instance(
    instance: vk::Instance,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let data = {
        let mut state = state();
        state.cards.retain(|_, owner| *owner != instance.as_raw());
        state.instances.remove(&instance.as_raw())
    };
    if let Some(data) = data {
        unsafe { (data.instance.fp_v1_0().destroy_instance)(instance, allocator) };
    }
}

unsafe extern "system" fn create_device(
    card: vk::PhysicalDevice,
    info: *const vk::DeviceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Device,
) -> vk::Result {
    let failed = vk::Result::ERROR_INITIALIZATION_FAILED;
    unsafe {
        let kind = vk::StructureType::LOADER_DEVICE_CREATE_INFO;
        let Some(chain) = layer_info((*info).p_next, kind, LINK_INFO) else {
            return failed;
        };
        let link = (*chain).payload as *mut DeviceLink;
        if link.is_null() {
            return failed;
        }
        let (next_instance, next_device) =
            ((*link).get_instance_proc_addr, (*link).get_device_proc_addr);
        (*chain).payload = (*link).next.cast();

        let instance = {
            let state = state();
            let owner = state.cards.get(&card.as_raw());
            owner.and_then(|owner| state.instances.get(owner).cloned())
        };
        let Some(instance) = instance else {
            return failed;
        };
        let handle = instance.instance.handle();
        let Some(create) = next_instance(handle, c"vkCreateDevice".as_ptr()) else {
            return failed;
        };
        let create: vk::PFN_vkCreateDevice = std::mem::transmute(create);
        let result = create(card, info, allocator, out);
        if result != vk::Result::SUCCESS {
            return result;
        }

        let load = |name: &CStr| std::mem::transmute(next_device(*out, name.as_ptr()));
        let device = ash::Device::load_with(load, *out);
        let swapchain = ash::khr::swapchain::DeviceFn::load(load);
        let set_loader_data = layer_info((*info).p_next, kind, LOADER_DATA_CALLBACK)
            .map(|callback| (*callback).payload)
            .filter(|callback| !callback.is_null())
            .map(|callback| std::mem::transmute::<*mut c_void, SetLoaderData>(callback));
        let graphics: Vec<bool> = instance
            .instance
            .get_physical_device_queue_family_properties(card)
            .iter()
            .map(|family| family.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            .collect();
        let memory = instance
            .instance
            .get_physical_device_memory_properties(card);
        let renderer = Renderer::new(
            device.clone(),
            swapchain.clone(),
            memory,
            set_loader_data,
            Vec::new(),
        );
        state().devices.insert(
            (*out).as_raw(),
            Arc::new(DeviceData {
                device,
                swapchain,
                get_device_proc_addr: next_device,
                graphics,
                renderer: Mutex::new(renderer),
            }),
        );
        result
    }
}

unsafe extern "system" fn destroy_device(
    handle: vk::Device,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let data = {
        let mut state = state();
        state.queues.retain(|_, owner| *owner != handle.as_raw());
        state.devices.remove(&handle.as_raw())
    };
    if let Some(data) = data {
        unsafe {
            lock(&data.renderer).destroy();
            (data.device.fp_v1_0().destroy_device)(handle, allocator);
        }
    }
}

/// Notes which device and family a queue the game was handed belongs to.
fn remember_queue(handle: vk::Device, data: &DeviceData, family: u32, queue: vk::Queue) {
    if queue == vk::Queue::null() {
        return;
    }
    state().queues.insert(queue.as_raw(), handle.as_raw());
    lock(&data.renderer).add_queue(Queue {
        handle: queue,
        family,
        graphics: data.graphics.get(family as usize).copied().unwrap_or(false),
    });
}

unsafe extern "system" fn get_device_queue(
    handle: vk::Device,
    family: u32,
    index: u32,
    out: *mut vk::Queue,
) {
    let Some(data) = device(handle) else { return };
    unsafe {
        (data.device.fp_v1_0().get_device_queue)(handle, family, index, out);
        remember_queue(handle, &data, family, *out);
    }
}

unsafe extern "system" fn get_device_queue2(
    handle: vk::Device,
    info: *const vk::DeviceQueueInfo2<'_>,
    out: *mut vk::Queue,
) {
    let Some(data) = device(handle) else { return };
    unsafe {
        (data.device.fp_v1_1().get_device_queue2)(handle, info, out);
        remember_queue(handle, &data, (*info).queue_family_index, *out);
    }
}

unsafe extern "system" fn create_swapchain(
    handle: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::SwapchainKHR,
) -> vk::Result {
    let Some(data) = device(handle) else {
        return vk::Result::ERROR_DEVICE_LOST;
    };
    unsafe {
        let result = (data.swapchain.create_swapchain_khr)(handle, info, allocator, out);
        if result == vk::Result::SUCCESS {
            lock(&data.renderer).swapchain_created(&*info, *out);
        }
        result
    }
}

unsafe extern "system" fn destroy_swapchain(
    handle: vk::Device,
    swapchain: vk::SwapchainKHR,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let Some(data) = device(handle) else { return };
    unsafe {
        lock(&data.renderer).swapchain_destroyed(swapchain);
        (data.swapchain.destroy_swapchain_khr)(handle, swapchain, allocator);
    }
}

unsafe extern "system" fn queue_present(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let data = {
        let state = state();
        let owner = state.queues.get(&queue.as_raw());
        match owner.and_then(|owner| state.devices.get(owner)) {
            Some(data) => Some((data.clone(), true)),
            // A queue that wasn't seen being handed out. With one device it can only be that
            // one's, and the frame is passed on as it is.
            None if state.devices.len() == 1 => state
                .devices
                .values()
                .next()
                .map(|data| (data.clone(), false)),
            None => None,
        }
    };
    match data {
        Some((data, true)) => unsafe { lock(&data.renderer).present(queue, info) },
        Some((data, false)) => unsafe { (data.swapchain.queue_present_khr)(queue, info) },
        None => vk::Result::ERROR_DEVICE_LOST,
    }
}

/// This layer's own version of the function called `name`, if it has one.
fn hooked(name: &CStr, device_level: bool) -> vk::PFN_vkVoidFunction {
    macro_rules! own {
        ($function:expr) => {
            Some(unsafe {
                std::mem::transmute::<*const (), unsafe extern "system" fn()>(
                    $function as *const (),
                )
            })
        };
    }
    match (name.to_bytes(), device_level) {
        (b"vkGetInstanceProcAddr", false) => own!(get_instance_proc_addr),
        (b"vkCreateInstance", false) => own!(create_instance),
        (b"vkDestroyInstance", false) => own!(destroy_instance),
        (b"vkCreateDevice", false) => own!(create_device),
        (b"vkGetDeviceProcAddr", _) => own!(get_device_proc_addr),
        (b"vkDestroyDevice", _) => own!(destroy_device),
        (b"vkGetDeviceQueue", _) => own!(get_device_queue),
        (b"vkGetDeviceQueue2", _) => own!(get_device_queue2),
        (b"vkCreateSwapchainKHR", _) => own!(create_swapchain),
        (b"vkDestroySwapchainKHR", _) => own!(destroy_swapchain),
        (b"vkQueuePresentKHR", _) => own!(queue_present),
        _ => None,
    }
}

unsafe extern "system" fn get_instance_proc_addr(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    if let Some(own) = hooked(unsafe { CStr::from_ptr(name) }, false) {
        return Some(own);
    }
    let data = state().instances.get(&instance.as_raw()).cloned()?;
    unsafe { (data.get_instance_proc_addr)(instance, name) }
}

unsafe extern "system" fn get_device_proc_addr(
    handle: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    if let Some(own) = hooked(unsafe { CStr::from_ptr(name) }, true) {
        return Some(own);
    }
    let data = device(handle)?;
    unsafe { (data.get_device_proc_addr)(handle, name) }
}

/// Where the Vulkan loader starts: it asks which version of the layer interface to use and
/// how to reach the layer's functions.
///
/// # Safety
/// Called by the Vulkan loader with a valid `VkNegotiateLayerInterface`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    negotiate: *mut Negotiate,
) -> vk::Result {
    const INTERFACE: u32 = 2;
    unsafe {
        if negotiate.is_null() || (*negotiate).version < INTERFACE {
            return vk::Result::ERROR_INITIALIZATION_FAILED;
        }
        (*negotiate).version = INTERFACE;
        (*negotiate).get_instance_proc_addr = Some(get_instance_proc_addr);
        (*negotiate).get_device_proc_addr = Some(get_device_proc_addr);
        (*negotiate).get_physical_device_proc_addr = std::ptr::null();
    }
    vk::Result::SUCCESS
}
