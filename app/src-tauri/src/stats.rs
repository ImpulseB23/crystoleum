//! The numbers in the corner of the screen: frame rate, graphics card, and what's being recorded.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_LAYER_PARAMETERS1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_SEMI_BOLD, IDWriteTextLayout};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, HWND_TOPMOST, KillTimer, MSG, PostMessageW, SW_HIDE, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow, WINEVENT_OUTOFCONTEXT,
    WM_APP, WM_TIMER,
};
use windows::core::{Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crystoleum_vklayer::surface::{Place, Surface};

use crate::canvas::{self, Graphics};
use crate::frames::{Frames, Rate};
use crate::settings::{self, Stat};
use crate::{App, clock, lock};

/// Which of the pictures games can draw is the numbers'.
const SLOT: usize = 0;
const REFRESH: u32 = WM_APP;
const UPDATE: usize = 1;
const EVERY_MS: u32 = 1000;
/// Loads and bitrates measured over less time than this jump around too much to show.
const SETTLED_MS: u128 = 500;

// Sizes are in pixels at 100% scaling and 100% text size.
const MARGIN: f32 = 14.0;
const TEXT: f32 = 14.0;
const ROW: f32 = 19.0;
const GAP: f32 = 12.0;
/// Room around the text for its outline.
const EDGE: f32 = 3.0;
const OUTLINE: f32 = 1.1;
/// The widest a value gets, so the columns stay put while the numbers change.
const WIDEST: &str = "000.0 GB";

/// The window, for `switched` to reach it.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Handle to the stats window, which lives on its own thread.
#[derive(Clone, Copy)]
pub struct Stats(isize);

impl Stats {
    /// Creates the (hidden) window. `refresh` shows it if the settings say so.
    pub fn start(app: AppHandle) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("crystoleum-stats".into())
            .spawn(move || {
                STATE.set(Some(State {
                    app,
                    graphics: None,
                    meters: None,
                    picture: None,
                }));
                let hwnd = unsafe { canvas::window(w!("CrystoleumStats"), Some(window_proc)) };
                let _ = tx.send(hwnd.as_ref().map(|h| h.0 as isize).map_err(Clone::clone));
                if let Ok(hwnd) = hwnd {
                    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
                    let mut msg = MSG::default();
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                        unsafe { DispatchMessageW(&msg) };
                    }
                }
            })
            .expect("spawn stats thread");
        rx.recv()
            .expect("stats thread reports its window")
            .map(Self)
    }

    /// The settings changed.
    pub fn refresh(self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as _)), REFRESH, WPARAM(0), LPARAM(0)) };
    }
}

struct State {
    app: AppHandle,
    graphics: Option<Graphics>,
    meters: Option<Meters>,
    /// The numbers as a picture for a game to draw itself, where the window can't be seen.
    /// Made the first time the setting for that is found on.
    picture: Option<Surface>,
}

/// What the numbers are read from. Only exists while they're on screen.
struct Meters {
    /// Tells the window when another program comes to the front.
    switches: HWINEVENTHOOK,
    frames: Option<Frames>,
    /// Absent without an NVIDIA card.
    card: Option<Nvml>,
    /// The program in front, other than this app.
    process: u32,
    counted: Counters,
    /// Share of the processor that's busy, in percent.
    load: Option<f64>,
    /// What the encoder puts out, in megabits per second.
    bitrate: Option<f64>,
}

/// Totals that only ever grow. Two of them make a rate.
struct Counters {
    at: Instant,
    /// Idle and total processor time.
    processor: (u64, u64),
    encoded: Option<u64>,
}

impl Counters {
    fn now(encoded: Option<u64>) -> Self {
        Self {
            at: Instant::now(),
            processor: processor_times(),
            encoded,
        }
    }

    fn load(&self, before: &Self) -> Option<f64> {
        let idle = self.processor.0.checked_sub(before.processor.0)?;
        let total = self.processor.1.checked_sub(before.processor.1)?;
        (total > 0).then(|| (1.0 - idle as f64 / total as f64) * 100.0)
    }

    fn bitrate(&self, before: &Self) -> Option<f64> {
        // The encoder's count starts over when capture restarts.
        let bytes = self.encoded?.checked_sub(before.encoded?)?;
        let seconds = self.at.duration_since(before.at).as_secs_f64();
        Some(bytes as f64 * 8.0 / 1_000_000.0 / seconds)
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

unsafe extern "system" fn switched(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    Stats(WINDOW.load(Ordering::Relaxed)).refresh();
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Placing the window sends it messages while the state is in use below, so only the ones
    // that arrive through the queue may touch the state.
    if !matches!(msg, REFRESH | WM_TIMER) {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    STATE.with_borrow_mut(|state| {
        let Some(state) = state else { return };
        // A reset graphics card or a changed driver: the next update starts over.
        if let Err(e) = unsafe { state.update(hwnd) } {
            log::warn!("stats: {}", e.message());
            state.graphics = None;
        }
    });
    LRESULT(0)
}

impl State {
    unsafe fn update(&mut self, hwnd: HWND) -> Result<()> {
        let app = self.app.state::<App>();
        let (options, games, in_game) = {
            let settings = lock(&app.settings);
            (
                settings.stats.clone(),
                settings.game_features,
                settings.vulkan_overlay,
            )
        };
        if in_game && self.picture.is_none() {
            self.picture = Surface::create(SLOT);
        }
        if !options.enabled || options.items.is_empty() {
            if let Some(picture) = &self.picture {
                picture.hide();
            }
            if self.meters.take().is_some() {
                self.graphics = None;
                unsafe {
                    let _ = KillTimer(Some(hwnd), UPDATE);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            return Ok(());
        }
        let meters = self.meters.get_or_insert_with(|| {
            unsafe { SetTimer(Some(hwnd), UPDATE, EVERY_MS, None) };
            Meters::new()
        });
        let mut front = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
        if games && options.only_in_games && !lock(&app.capture).is_game(front) {
            if let Some(picture) = &self.picture {
                picture.hide();
            }
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            return Ok(());
        }
        if front != 0 && front != std::process::id() {
            meters.process = front;
        }
        let lines = meters.read(&app, &options);
        // A game that draws the picture itself doesn't need the window as well.
        let picture = self.picture.as_ref().filter(|_| in_game);
        let drawn = picture.is_some_and(|picture| picture.drawn_by(front));
        let read = picture.is_some();
        let made = unsafe { self.draw(hwnd, &options, &lines, !drawn, read) }?;
        if let (Some(picture), Some((place, pixels))) = (&self.picture, made) {
            picture.publish(front, place, &pixels);
        }
        Ok(())
    }

    unsafe fn draw(
        &mut self,
        hwnd: HWND,
        options: &settings::Stats,
        lines: &[(&str, String)],
        window: bool,
        read: bool,
    ) -> Result<Option<(Place, Vec<u8>)>> {
        unsafe {
            let (area, dpi) = canvas::screen(options.corner);
            let scale = dpi * options.size as f32 / 100.0;
            if self.graphics.is_none() {
                self.graphics = Some(Graphics::new(hwnd, (1, 1))?);
            }
            let graphics = self.graphics.as_mut().expect("graphics were just made");
            let text = |graphics: &Graphics, text: &str| {
                let text: Vec<u16> = text.encode_utf16().collect();
                let weight = DWRITE_FONT_WEIGHT_SEMI_BOLD;
                graphics.line(&text, weight, TEXT * scale, 400.0 * scale)
            };
            let mut rows: Vec<(IDWriteTextLayout, IDWriteTextLayout, f32)> = Vec::new();
            let mut labels = 0f32;
            let mut values = text(graphics, WIDEST)?.1;
            for (label, value) in lines {
                let (label, label_width) = text(graphics, label)?;
                let (value, value_width) = text(graphics, value)?;
                labels = labels.max(label_width);
                values = values.max(value_width);
                rows.push((label, value, value_width));
            }
            let edge = EDGE * scale;
            let width = (labels + values + GAP * scale + edge * 2.0).ceil();
            let height = (ROW * scale * rows.len() as f32 + edge * 2.0).ceil();
            graphics.resize((width as u32, height as u32))?;

            let margin = MARGIN * dpi;
            let panel = self.app.state::<App>().panel.covers() as f32;
            let x = if options.corner.is_left() {
                area.left as f32 + panel + margin
            } else {
                area.right as f32 - margin - width
            };
            let y = if options.corner.is_top() {
                area.top as f32 + margin
            } else {
                area.bottom as f32 - margin - height
            };
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x as i32,
                y as i32,
                width as i32,
                height as i32,
                SWP_NOACTIVATE
                    | if window {
                        SWP_SHOWWINDOW
                    } else {
                        SWP_HIDEWINDOW
                    },
            )?;

            let pixels = graphics.frame_read(read, |g| {
                let black = g.brush((0.0, 0.0, 0.0), 1.0)?;
                let white = g.brush((1.0, 1.0, 1.0), 1.0)?;
                let put =
                    |x: f32, y: f32, layout: &IDWriteTextLayout, brush: &ID2D1SolidColorBrush| {
                        let at = Vector2 { x, y };
                        g.context
                            .DrawTextLayout(at, layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    };
                let write = |x: f32, y: f32, layout: &IDWriteTextLayout| {
                    for step in 0..8 {
                        let (sin, cos) = (step as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                        let reach = OUTLINE * scale;
                        put(x + reach * cos, y + reach * sin, layout, &black);
                    }
                    put(x, y, layout, &white);
                };
                // Faded as one layer, so the outline doesn't show through the letters.
                g.context.PushLayer(
                    &D2D1_LAYER_PARAMETERS1 {
                        contentBounds: D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: width,
                            bottom: height,
                        },
                        maskTransform: Matrix3x2::identity(),
                        opacity: options.opacity as f32 / 100.0,
                        ..Default::default()
                    },
                    None,
                );
                for (i, (label, value, value_width)) in rows.iter().enumerate() {
                    let y = edge + ROW * scale * i as f32;
                    write(edge, y, label);
                    write(width - edge - value_width, y, value);
                }
                g.context.PopLayer();
                Ok(())
            })?;
            let place = Place {
                x: x as i32 - area.left,
                y: y as i32 - area.top,
                width: width as u32,
                height: height as u32,
                screen_width: (area.right - area.left) as u32,
                screen_height: (area.bottom - area.top) as u32,
            };
            Ok(pixels.map(|pixels| (place, pixels)))
        }
    }
}

impl Meters {
    fn new() -> Self {
        Self {
            switches: unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(switched),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            },
            // Denied until the account may read frame events; Settings offers to allow it.
            frames: Frames::start()
                .inspect_err(|e| log::info!("no frame events: {}", e.message()))
                .ok(),
            card: Nvml::init().ok(),
            process: 0,
            counted: Counters::now(None),
            load: None,
            bitrate: None,
        }
    }

    /// One line for each chosen number that has something to say.
    fn read(&mut self, app: &App, options: &settings::Stats) -> Vec<(&'static str, String)> {
        let (status, encoded) = {
            let capture = lock(&app.capture);
            (capture.status(), capture.encoded_bytes())
        };
        if self.counted.at.elapsed().as_millis() >= SETTLED_MS {
            let now = Counters::now(encoded);
            self.load = now.load(&self.counted);
            self.bitrate = now.bitrate(&self.counted);
            self.counted = now;
        }
        let rate = self.frames.as_ref().and_then(|f| f.rate(self.process));
        let card = self.card.as_ref().and_then(|n| n.device_by_index(0).ok());

        // The frame rate keeps its line when there's nothing to measure, so the list doesn't jump.
        let of_rate = |show: fn(&Rate) -> Option<String>| {
            Some(rate.as_ref().and_then(show).unwrap_or("\u{2013}".into()))
        };
        let value = |stat: Stat| match stat {
            Stat::Fps => of_rate(|r| Some(format!("{:.0}", r.fps))),
            Stat::Low => of_rate(|r| r.low.map(|low| format!("{low:.0}"))),
            Stat::FrameTime => of_rate(|r| Some(format!("{:.1} ms", r.frame_ms))),
            Stat::Gpu => Some(format!("{}%", card.as_ref()?.utilization_rates().ok()?.gpu)),
            Stat::GpuTemperature => {
                let celsius = card.as_ref()?.temperature(TemperatureSensor::Gpu).ok()?;
                Some(format!("{celsius} \u{b0}C"))
            }
            Stat::GpuMemory => Some(gigabytes(card.as_ref()?.memory_info().ok()?.used)),
            Stat::GpuPower => {
                let milliwatts = card.as_ref()?.power_usage().ok()?;
                Some(format!("{} W", (milliwatts + 500) / 1000))
            }
            Stat::Cpu => self.load.map(|load| format!("{load:.0}%")),
            Stat::Memory => memory_used().map(gigabytes),
            Stat::Bitrate => self.bitrate.map(|mbps| format!("{mbps:.0} Mbps")),
            Stat::Replay => status.replaying.then(|| clock(status.buffered_seconds)),
            Stat::Recording => status.recorded_seconds.map(clock),
        };
        options
            .items
            .iter()
            .filter_map(|&stat| Some((stat.label(), value(stat)?)))
            .collect()
    }
}

impl Drop for Meters {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.switches) };
    }
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
}

/// Idle and total processor time since Windows started.
fn processor_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = Default::default();
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    // Kernel time includes the idle time.
    (ticks(idle), ticks(kernel) + ticks(user))
}

fn memory_used() -> Option<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys - status.ullAvailPhys)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn counters(at: Instant, processor: (u64, u64), encoded: Option<u64>) -> Counters {
        Counters {
            at,
            processor,
            encoded,
        }
    }

    #[test]
    fn rates_come_from_two_readings() {
        let start = Instant::now();
        let before = counters(start, (100, 1000), Some(1_000_000));
        let now = counters(
            start + Duration::from_secs(2),
            (400, 1400),
            Some(11_000_000),
        );
        assert!((now.load(&before).unwrap() - 25.0).abs() < 0.001);
        assert!((now.bitrate(&before).unwrap() - 40.0).abs() < 0.001);
        let restarted = counters(now.at + Duration::from_secs(1), (500, 1500), Some(10));
        assert_eq!(restarted.bitrate(&now), None);
    }
}
