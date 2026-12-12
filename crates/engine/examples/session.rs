//! cargo run --release --example session -- <clips dir> [seconds]
//!
//! Alt+F10 saves the buffer. On stdin, `s` saves, `r` starts or stops a
//! recording, `m` toggles the mic and `q` quits.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crystoleum_engine::{
    AudioLayout, AudioSource, CaptureOptions, CaptureTarget, RateControl, Session,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_NOREPEAT, RegisterHotKey, VK_F10};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY,
};

const SAVE: u32 = WM_APP;
const QUIT: u32 = WM_APP + 1;
const MUTE: u32 = WM_APP + 2;
const RECORD: u32 = WM_APP + 3;
const PAUSE: u32 = WM_APP + 4;
const DESKTOP: u32 = WM_APP + 5;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(args.first().map_or(".", String::as_str));
    let seconds: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    std::fs::create_dir_all(&dir).expect("create clips dir");

    let desktop_muted = std::sync::Arc::<std::sync::atomic::AtomicBool>::default();
    let opts = CaptureOptions {
        target: CaptureTarget::Monitor(0),
        codec: crystoleum_engine::Codec::H264,
        fps: 60,
        height: None,
        rate: RateControl::Quality {
            qp: 22,
            max_bitrate: 50_000_000,
        },
        ten_bit: false,
        full_chroma: false,
        stretch: true,
        cursor: true,
        audio: if args.iter().any(|a| a == "--no-mic") {
            vec![AudioSource::System.into()]
        } else {
            vec![
                AudioSource::System.into(),
                AudioSource::Microphone(None).into(),
            ]
        },
        audio_layout: if args.iter().any(|a| a == "--separate") {
            AudioLayout::Separate
        } else {
            AudioLayout::Mixed
        },
        frame: None,
        mic_muted: Default::default(),
        desktop_muted: desktop_muted.clone(),
        keep_muted: true,
        skip_still: false,
        levels: Default::default(),
    };
    let buffer = std::env::temp_dir().join("crystoleum-example");
    let replay = Session::start(opts, Duration::from_secs(seconds as u64), &buffer, 1 << 30)
        .unwrap_or_else(|e| {
            eprintln!("replay failed to start: {e}");
            std::process::exit(1);
        });
    let mut msg = MSG::default();
    // Creates this thread's message queue so the stdin thread can post to it.
    let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };

    match unsafe { RegisterHotKey(None, 1, MOD_ALT | MOD_NOREPEAT, VK_F10.0 as u32) } {
        Ok(()) => println!("buffering the last {seconds}s. Alt+F10 or `s` saves, `q` quits."),
        // NVIDIA's overlay owns Alt+F10 while its Instant Replay is on.
        Err(e) => println!(
            "buffering the last {seconds}s. Alt+F10 unavailable ({}), `s` saves, `q` quits.",
            e.message()
        ),
    }

    let main_thread = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
        for line in std::io::stdin().lines() {
            let msg = match line.as_deref().map(str::trim) {
                Ok("s") => SAVE,
                Ok("m") => MUTE,
                Ok("r") => RECORD,
                Ok("p") => PAUSE,
                Ok("d") => DESKTOP,
                Ok("q") | Err(_) => QUIT,
                Ok(_) => continue,
            };
            unsafe { PostThreadMessageW(main_thread, msg, Default::default(), Default::default()) }
                .expect("post to main thread");
        }
        let _ = unsafe {
            PostThreadMessageW(main_thread, QUIT, Default::default(), Default::default())
        };
    });

    let mut muted = false;
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        match msg.message {
            WM_HOTKEY | SAVE => save(&replay, &dir),
            MUTE => {
                muted = !muted;
                replay.set_mic_muted(muted);
                println!("mic {}", if muted { "muted" } else { "live" });
            }
            RECORD => record(&replay, &dir),
            DESKTOP => {
                let muted = !desktop_muted.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                println!("desktop audio {}", if muted { "muted" } else { "live" });
            }
            PAUSE => match replay.recorded() {
                Some((_, true)) => replay.resume_recording(),
                Some((_, false)) => {
                    replay.pause_recording();
                }
                None => println!("not recording"),
            },
            QUIT => break,
            _ => {}
        }
    }

    match replay.stop() {
        Ok(stats) => println!("{stats:#?}"),
        Err(e) => eprintln!("capture failed: {e}"),
    }
}

fn save(replay: &Session, dir: &Path) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock before 1970")
        .as_millis();
    let path = dir.join(format!("clip-{stamp}.mp4"));
    match replay.save_replay(&path, Some(&path.with_extension("kept.mp4"))) {
        Ok(done) => println!(
            "saved {:.1}s to {}, tracks {:?}, kept {:?}",
            done.length.as_secs_f64(),
            path.display(),
            done.tracks,
            done.kept
        ),
        Err(e) => eprintln!("save failed: {e}"),
    }
}

fn record(session: &Session, dir: &Path) {
    let result = if session.is_recording() {
        session.stop_recording().map(|done| match done {
            Some(done) => format!(
                "recorded {:.1}s, tracks {:?}, kept {:?}",
                done.length.as_secs_f64(),
                done.tracks,
                done.kept
            ),
            None => "nothing was being recorded".into(),
        })
    } else {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock before 1970")
            .as_millis();
        let path = dir.join(format!("recording-{stamp}.mp4"));
        session
            .start_recording(&path, Some(&path.with_extension("kept.mp4")))
            .map(|()| format!("recording to {}", path.display()))
    };
    match result {
        Ok(message) => println!("{message}"),
        Err(e) => eprintln!("recording failed: {e}"),
    }
}
