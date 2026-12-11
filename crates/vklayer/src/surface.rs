//! The pictures Crystoleum hands to a game to draw: shared memory the app writes and the layer
//! inside the game reads.
//!
//! There's one for each thing that can be on screen. A picture says which program should draw
//! it, so a game in the background leaves it alone, and the layer notes when it has drawn one,
//! so the app knows the game is taking care of it.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::core::HSTRING;

/// How many pictures there can be at once.
pub const SLOTS: usize = 3;
/// The most pixels a picture can have: a whole 1440p screen.
pub const MAX_PIXELS: usize = 2560 * 1440;

const MAGIC: u32 = 0x4352_5953;
/// A game that drew this long ago, in milliseconds, has stopped drawing.
const RECENT: u64 = 1500;

#[repr(C)]
struct Header {
    magic: AtomicU32,
    /// Odd while the app is writing.
    sequence: AtomicU32,
    /// The process that should draw the picture, or 0 for none.
    target: AtomicU32,
    /// Counts changes to the pixels.
    generation: AtomicU32,
    x: AtomicI32,
    y: AtomicI32,
    width: AtomicU32,
    height: AtomicU32,
    screen_width: AtomicU32,
    screen_height: AtomicU32,
    /// The process that last drew it, and when on Windows' tick clock.
    drawn_by: AtomicU32,
    drawn_at: AtomicU64,
}

const SIZE: usize = size_of::<Header>() + MAX_PIXELS * 4;

/// Where a picture goes, in pixels of the screen it was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub screen_width: u32,
    pub screen_height: u32,
}

/// What a game finds when it looks at a picture.
#[derive(Debug, PartialEq, Eq)]
pub enum Seen {
    /// Nothing for this program to draw.
    Hidden,
    /// It's being written right now: whatever was drawn last still holds.
    Busy,
    Shown {
        place: Place,
        generation: u32,
    },
}

pub struct Surface {
    mapping: HANDLE,
    view: *mut u8,
}

// The memory is shared with another process anyway; every access goes through atomics or
// the sequence check.
unsafe impl Send for Surface {}

impl Surface {
    fn name(slot: usize) -> HSTRING {
        HSTRING::from(format!("Local\\CrystoleumOverlay{slot}"))
    }

    fn map(mapping: HANDLE) -> Option<Self> {
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, SIZE) };
        if view.Value.is_null() {
            let _ = unsafe { CloseHandle(mapping) };
            return None;
        }
        Some(Self {
            mapping,
            view: view.Value.cast(),
        })
    }

    /// Makes the picture, for the app. Nothing is shown until something is published.
    pub fn create(slot: usize) -> Option<Self> {
        let mapping = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                SIZE as u32,
                &Self::name(slot),
            )
        }
        .ok()?;
        let surface = Self::map(mapping)?;
        surface.header().target.store(0, Ordering::Release);
        surface.header().magic.store(MAGIC, Ordering::Release);
        Some(surface)
    }

    /// Finds the picture, for a game. `None` while the app isn't running.
    pub fn open(slot: usize) -> Option<Self> {
        let mapping =
            unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, &Self::name(slot)) }.ok()?;
        let surface = Self::map(mapping)?;
        (surface.header().magic.load(Ordering::Acquire) == MAGIC).then_some(surface)
    }

    fn header(&self) -> &Header {
        unsafe { &*self.view.cast::<Header>() }
    }

    fn pixels(&self) -> *mut u8 {
        unsafe { self.view.add(size_of::<Header>()) }
    }

    /// Shows `pixels`, BGRA with the colours already multiplied by their alpha, at `place` in
    /// the program `target`. Returns false if they don't fit.
    pub fn publish(&self, target: u32, place: Place, pixels: &[u8]) -> bool {
        let count = place.width as usize * place.height as usize;
        if count == 0 || count > MAX_PIXELS || pixels.len() != count * 4 {
            return false;
        }
        let header = self.header();
        header.sequence.fetch_add(1, Ordering::AcqRel);
        header.target.store(target, Ordering::Relaxed);
        header.x.store(place.x, Ordering::Relaxed);
        header.y.store(place.y, Ordering::Relaxed);
        header.width.store(place.width, Ordering::Relaxed);
        header.height.store(place.height, Ordering::Relaxed);
        header
            .screen_width
            .store(place.screen_width, Ordering::Relaxed);
        header
            .screen_height
            .store(place.screen_height, Ordering::Relaxed);
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.pixels(), pixels.len()) };
        header.generation.fetch_add(1, Ordering::Relaxed);
        header.sequence.fetch_add(1, Ordering::AcqRel);
        true
    }

    /// Takes the picture off the screen.
    pub fn hide(&self) {
        self.header().target.store(0, Ordering::Release);
    }

    /// Looks at the picture from inside a game. Its pixels are copied into `pixels` unless
    /// `seen` says the game already has this generation of them.
    pub fn read(&self, seen: Option<u32>, pixels: &mut Vec<u8>) -> Seen {
        let header = self.header();
        if header.target.load(Ordering::Acquire) != unsafe { GetCurrentProcessId() } {
            return Seen::Hidden;
        }
        let before = header.sequence.load(Ordering::Acquire);
        if before & 1 == 1 {
            return Seen::Busy;
        }
        let place = Place {
            x: header.x.load(Ordering::Relaxed),
            y: header.y.load(Ordering::Relaxed),
            width: header.width.load(Ordering::Relaxed),
            height: header.height.load(Ordering::Relaxed),
            screen_width: header.screen_width.load(Ordering::Relaxed),
            screen_height: header.screen_height.load(Ordering::Relaxed),
        };
        let generation = header.generation.load(Ordering::Relaxed);
        let count = place.width as usize * place.height as usize;
        if count == 0 || count > MAX_PIXELS || place.screen_width == 0 || place.screen_height == 0 {
            return Seen::Hidden;
        }
        if seen != Some(generation) {
            pixels.resize(count * 4, 0);
            unsafe {
                std::ptr::copy_nonoverlapping(self.pixels(), pixels.as_mut_ptr(), count * 4);
            }
        }
        if header.sequence.load(Ordering::Acquire) != before {
            return Seen::Busy;
        }
        Seen::Shown { place, generation }
    }

    /// Notes that this game has just drawn the picture.
    pub fn mark_drawn(&self) {
        let header = self.header();
        header
            .drawn_by
            .store(unsafe { GetCurrentProcessId() }, Ordering::Relaxed);
        header
            .drawn_at
            .store(unsafe { GetTickCount64() }, Ordering::Release);
    }

    /// Whether the program `process` has drawn the picture in the last moments.
    pub fn drawn_by(&self, process: u32) -> bool {
        let header = self.header();
        let at = header.drawn_at.load(Ordering::Acquire);
        header.drawn_by.load(Ordering::Relaxed) == process
            && unsafe { GetTickCount64() }.saturating_sub(at) < RECENT
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view.cast(),
            });
            let _ = CloseHandle(self.mapping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: Place = Place {
        x: 10,
        y: 20,
        width: 2,
        height: 1,
        screen_width: 2560,
        screen_height: 1440,
    };

    #[test]
    fn a_game_only_sees_what_is_meant_for_it() {
        // A slot no running app uses.
        let app = Surface::create(SLOTS + 7).unwrap();
        let game = Surface::open(SLOTS + 7).unwrap();
        let me = unsafe { GetCurrentProcessId() };
        let mut pixels = Vec::new();
        assert_eq!(game.read(None, &mut pixels), Seen::Hidden);

        assert!(app.publish(me + 1, PLACE, &[1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(game.read(None, &mut pixels), Seen::Hidden);

        assert!(app.publish(me, PLACE, &[1, 2, 3, 4, 5, 6, 7, 8]));
        let Seen::Shown { place, generation } = game.read(None, &mut pixels) else {
            panic!("not shown");
        };
        assert_eq!(
            (place, pixels.as_slice()),
            (PLACE, &[1, 2, 3, 4, 5, 6, 7, 8][..])
        );

        // Pixels the game already has aren't copied again.
        pixels.clear();
        assert!(matches!(
            game.read(Some(generation), &mut pixels),
            Seen::Shown { .. }
        ));
        assert!(pixels.is_empty());

        assert!(!app.drawn_by(me));
        game.mark_drawn();
        assert!(app.drawn_by(me));
        app.hide();
        assert_eq!(game.read(None, &mut pixels), Seen::Hidden);
    }

    #[test]
    fn pictures_that_dont_fit_are_refused() {
        let app = Surface::create(SLOTS + 8).unwrap();
        assert!(!app.publish(1, PLACE, &[0; 4]));
        let huge = Place {
            width: 4000,
            height: 4000,
            ..PLACE
        };
        assert!(!app.publish(1, huge, &[]));
    }
}
