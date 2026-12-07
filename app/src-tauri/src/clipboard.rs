//! Puts files on the clipboard the way Explorer's Copy does, so they can be pasted into a chat.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::core::Result;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Shell::DROPFILES;

pub fn copy_files(paths: &[PathBuf]) -> Result<()> {
    // A DROPFILES header followed by the path list: wide strings, each null-terminated, with an
    // extra null closing the list.
    let wide: Vec<u16> = paths
        .iter()
        .flat_map(|path| path.as_os_str().encode_wide().chain([0]))
        .chain([0])
        .collect();
    let header = size_of::<DROPFILES>();
    let size = header + wide.len() * size_of::<u16>();

    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size)?;
        let filled = fill(memory, header, &wide);
        let placed = filled.and_then(|()| place(memory));
        if placed.is_err() {
            // The clipboard only owns the memory once SetClipboardData has succeeded.
            let _ = GlobalFree(Some(memory));
        }
        placed
    }
}

unsafe fn fill(memory: HGLOBAL, header: usize, wide: &[u16]) -> Result<()> {
    unsafe {
        let base = GlobalLock(memory).cast::<u8>();
        if base.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        base.cast::<DROPFILES>().write_unaligned(DROPFILES {
            pFiles: header as u32,
            fWide: true.into(),
            ..Default::default()
        });
        std::ptr::copy_nonoverlapping(
            wide.as_ptr().cast::<u8>(),
            base.add(header),
            size_of_val(wide),
        );
        // Returns an "error" with a success code when the lock count reaches zero.
        let _ = GlobalUnlock(memory);
        Ok(())
    }
}

unsafe fn place(memory: HGLOBAL) -> Result<()> {
    unsafe {
        OpenClipboard(None)?;
        let result = EmptyClipboard()
            .and_then(|()| SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(memory.0))).map(|_| ()));
        let _ = CloseClipboard();
        result
    }
}
