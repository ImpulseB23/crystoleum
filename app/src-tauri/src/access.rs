//! Permission to read frame events. Windows gives it to administrators and to members of its
//! Performance Log Users group, so instead of running the whole app as administrator the account
//! is added to that group once.

use std::ffi::c_void;

use serde::Serialize;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_MEMBER_IN_ALIAS, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
};
use windows::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, MAX_PREFERRED_LENGTH, NetApiBufferFree, NetLocalGroupAddMembers,
    NetLocalGroupGetMembers,
};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, EqualSid, GetTokenInformation, LookupAccountSidW,
    PSID, SECURITY_MAX_SID_SIZE, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
    WELL_KNOWN_SID_TYPE, WinBuiltinAdministratorsSid, WinBuiltinPerfLoggingUsersSid,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, Result, w};

/// Makes a second, elevated copy of the app add an account to the group and exit.
pub const FLAG: &str = "--allow-frame-events";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Ready,
    /// The account is in the group, which counts from the next sign-in.
    SignOut,
    Missing,
}

struct Sid(Vec<u8>);

impl Sid {
    fn well_known(kind: WELL_KNOWN_SID_TYPE) -> Result<Self> {
        let mut length = SECURITY_MAX_SID_SIZE;
        let mut bytes = vec![0; length as usize];
        let sid = PSID(bytes.as_mut_ptr().cast());
        unsafe { CreateWellKnownSid(kind, None, Some(sid), &mut length) }?;
        Ok(Self(bytes))
    }

    fn get(&self) -> PSID {
        PSID(self.0.as_ptr() as *mut c_void)
    }

    /// The running app has the rights of this group.
    fn held(&self) -> bool {
        let mut member = BOOL(0);
        unsafe { CheckTokenMembership(None, self.get(), &mut member) }.is_ok() && member.as_bool()
    }
}

/// Gives `with` the SID of the account running the app.
fn with_user<T>(with: impl FnOnce(PSID) -> Result<T>) -> Result<T> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // TOKEN_USER and the SID it points to, in memory aligned for the pointer.
        let mut buffer = [0u64; 32];
        let mut length = 0;
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        read?;
        with((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// The group's name, which is translated on other languages of Windows.
fn group() -> Result<HSTRING> {
    let sid = Sid::well_known(WinBuiltinPerfLoggingUsersSid)?;
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut name_length, mut domain_length) = (name.len() as u32, domain.len() as u32);
    unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid.get(),
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_length,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_length,
            &mut SID_NAME_USE::default(),
        )?;
    }
    Ok(HSTRING::from_wide(&name[..name_length as usize]))
}

fn in_group() -> Result<bool> {
    let group = group()?;
    with_user(|user| unsafe {
        let mut members = std::ptr::null_mut();
        let (mut count, mut total) = (0, 0);
        let status = NetLocalGroupGetMembers(
            PCWSTR::null(),
            &group,
            0,
            &mut members,
            MAX_PREFERRED_LENGTH,
            &mut count,
            &mut total,
            None,
        );
        WIN32_ERROR(status).ok()?;
        let found = count > 0
            && std::slice::from_raw_parts(
                members.cast::<LOCALGROUP_MEMBERS_INFO_0>(),
                count as usize,
            )
            .iter()
            .any(|member| EqualSid(member.lgrmi0_sid, user).is_ok());
        NetApiBufferFree(Some(members.cast()));
        Ok(found)
    })
}

pub fn access() -> Access {
    let held = |kind| Sid::well_known(kind).is_ok_and(|sid| sid.held());
    if held(WinBuiltinPerfLoggingUsersSid) || held(WinBuiltinAdministratorsSid) {
        Access::Ready
    } else if in_group().unwrap_or(false) {
        Access::SignOut
    } else {
        Access::Missing
    }
}

/// Asks for it with Windows' own administrator prompt. Returns what's allowed afterwards, which
/// is unchanged if the prompt was declined.
pub fn request() -> std::result::Result<Access, String> {
    let user = with_user(|sid| unsafe {
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut text)?;
        let copy = text.to_hstring().to_string_lossy();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(copy)
    })
    .map_err(|e| e.message())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let parameters = HSTRING::from(format!("{FLAG} {user}"));
    let result = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = elevated(&HSTRING::from(exe.as_path()), &parameters);
        if com.is_ok() {
            CoUninitialize();
        }
        result
    };
    match result.and_then(|code| WIN32_ERROR(code).ok()) {
        Err(e) if e.code() != ERROR_CANCELLED.to_hresult() => Err(e.message()),
        _ => Ok(access()),
    }
}

/// Runs a program as administrator and returns its exit code.
unsafe fn elevated(exe: &HSTRING, parameters: &HSTRING) -> Result<u32> {
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            ..Default::default()
        };
        ShellExecuteExW(&mut info)?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        read?;
        Ok(code)
    }
}

/// What the elevated copy does: adds `account`, a SID, to the group. Returns a Windows error code
/// to exit with. The account is passed along because a different one may have answered the
/// administrator prompt.
pub fn grant(account: &str) -> u32 {
    let add = || -> Result<u32> {
        let group = group()?;
        let mut member = LOCALGROUP_MEMBERS_INFO_0::default();
        unsafe {
            ConvertStringSidToSidW(&HSTRING::from(account), &mut member.lgrmi0_sid)?;
            let status =
                NetLocalGroupAddMembers(PCWSTR::null(), &group, 0, (&raw const member).cast(), 1);
            LocalFree(Some(HLOCAL(member.lgrmi0_sid.0)));
            Ok(status)
        }
    };
    match add() {
        Ok(status) if status == ERROR_MEMBER_IN_ALIAS.0 => 0,
        Ok(status) => status,
        // The Windows error inside the HRESULT.
        Err(e) => e.code().0 as u32 & 0xffff,
    }
}
