//! cargo run --release -p crystoleum-hook --example inject -- <pid> <path to crystoleum_hook.dll>
//!
//! Asks a running program to load the hook, the ordinary way: a thread in it that calls
//! `LoadLibraryW`.

use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx};
use windows::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, INFINITE, OpenProcess, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_WRITE, WaitForSingleObject,
};
use windows::core::{Result, s, w};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let pid: u32 = args
        .next()
        .and_then(|s| s.parse().ok())
        .expect("a process id");
    let library = std::path::PathBuf::from(args.next().expect("the path of the hook"));
    let path: Vec<u16> = library.as_os_str().encode_wide().chain([0]).collect();
    let bytes = path.len() * 2;
    unsafe {
        let process = OpenProcess(
            PROCESS_CREATE_THREAD
                | PROCESS_QUERY_INFORMATION
                | PROCESS_VM_OPERATION
                | PROCESS_VM_WRITE,
            false,
            pid,
        )?;
        let there = VirtualAllocEx(
            process,
            None,
            bytes,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        WriteProcessMemory(process, there, path.as_ptr().cast(), bytes, None)?;
        // kernel32 sits at the same address in every program, so its LoadLibraryW does too.
        let load = GetProcAddress(GetModuleHandleW(w!("kernel32.dll"))?, s!("LoadLibraryW"))
            .expect("kernel32 has LoadLibraryW");
        let thread = CreateRemoteThread(
            process,
            None,
            0,
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
            >(load)),
            Some(there),
            0,
            None,
        )?;
        WaitForSingleObject(thread, INFINITE);
        let mut loaded = 0;
        GetExitCodeThread(thread, &mut loaded)?;
        println!(
            "{}",
            if loaded != 0 {
                "loaded"
            } else {
                "the program refused to load it"
            }
        );
        let _ = CloseHandle(thread);
        let _ = CloseHandle(process);
    }
    Ok(())
}
