//! Puts files or a picture on the clipboard, so they can be pasted into a chat.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crystoleum_engine::Image;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows::Win32::UI::Shell::DROPFILES;
use windows::core::{Result, w};

/// The files, the way Explorer's Copy puts them.
pub fn copy_files(paths: &[PathBuf]) -> Result<()> {
    place(&[(CF_HDROP.0 as u32, drop_list(paths))])
}

/// A picture saved at `file`. It goes on as that file, like `copy_files`, so it pastes the same
/// as a clip copied in the app; and as the picture itself for programs that only take pictures,
/// as a PNG, which browsers and chat apps take first, and as a device-independent bitmap.
pub fn copy_image(image: &Image, png: &[u8], file: &Path) -> Result<()> {
    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    place(&[
        (CF_HDROP.0 as u32, drop_list(&[file.to_path_buf()])),
        (png_format, png.to_vec()),
        (CF_DIB.0 as u32, dib(image)),
    ])
}

fn drop_list(paths: &[PathBuf]) -> Vec<u8> {
    // A DROPFILES header followed by the path list: wide strings, each null-terminated, with an
    // extra null closing the list.
    let wide: Vec<u16> = paths
        .iter()
        .flat_map(|path| path.as_os_str().encode_wide().chain([0]))
        .chain([0])
        .collect();
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let mut bytes = as_bytes(&header).to_vec();
    bytes.extend(wide.iter().flat_map(|unit| unit.to_le_bytes()));
    bytes
}

/// A 24-bit bitmap: a header, then rows from the bottom up, each padded to a multiple of four
/// bytes. 24 bits, not 32, because programs disagree about what a 32-bit bitmap's fourth byte
/// means and some show the picture as transparent.
fn dib(image: &Image) -> Vec<u8> {
    let row = (image.width as usize * 3).next_multiple_of(4);
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: image.width as i32,
        biHeight: image.height as i32,
        biPlanes: 1,
        biBitCount: 24,
        biSizeImage: (row * image.height as usize) as u32,
        ..Default::default()
    };
    let mut bytes = as_bytes(&header).to_vec();
    bytes.reserve(row * image.height as usize);
    for line in image.pixels.chunks(image.width as usize * 4).rev() {
        let start = bytes.len();
        bytes.extend(
            line.chunks(4)
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]),
        );
        bytes.resize(start + row, 0);
    }
    bytes
}

fn as_bytes<T>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) }
}

/// Replaces what's on the clipboard with `items`, each a format and its data.
fn place(items: &[(u32, Vec<u8>)]) -> Result<()> {
    unsafe {
        let mut memory = Vec::new();
        for (_, bytes) in items {
            match global(bytes) {
                Ok(handle) => memory.push(handle),
                Err(e) => {
                    for handle in memory {
                        let _ = GlobalFree(Some(handle));
                    }
                    return Err(e);
                }
            }
        }
        OpenClipboard(None)?;
        let mut result = EmptyClipboard();
        let mut handles = memory.into_iter();
        for ((format, _), handle) in items.iter().zip(handles.by_ref()) {
            if result.is_err() {
                let _ = GlobalFree(Some(handle));
                continue;
            }
            // The clipboard only owns the memory once SetClipboardData has succeeded.
            result = SetClipboardData(*format, Some(HANDLE(handle.0))).map(|_| ());
            if result.is_err() {
                let _ = GlobalFree(Some(handle));
            }
        }
        let _ = CloseClipboard();
        result
    }
}

unsafe fn global(bytes: &[u8]) -> Result<HGLOBAL> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let base = GlobalLock(memory).cast::<u8>();
        if base.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), base, bytes.len());
        // Returns an "error" with a success code when the lock count reaches zero.
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_rows_run_bottom_up_and_are_padded() {
        // 3 by 2: the top row red, the bottom row blue, in BGRA.
        let image = Image {
            width: 3,
            height: 2,
            pixels: [[0, 0, 255, 255]; 3]
                .into_iter()
                .chain([[255, 0, 0, 255]; 3])
                .flatten()
                .collect(),
        };
        let bytes = dib(&image);
        let header = size_of::<BITMAPINFOHEADER>();
        // 3 pixels of 3 bytes padded to 12.
        assert_eq!(bytes.len(), header + 12 * 2);
        // The first row stored is the bottom one: blue.
        assert_eq!(&bytes[header..header + 3], &[255, 0, 0]);
        assert_eq!(&bytes[header + 12..header + 15], &[0, 0, 255]);
    }
}
