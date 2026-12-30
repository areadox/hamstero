//! Windows-Funktionen: Browser öffnen, Hinweisfenster, Verschlüsselung für den angemeldeten Benutzer (DPAPI).
#[cfg(windows)]
mod imp {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::*;
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::*};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    pub fn open(url: &str) {
        unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL) };
    }
    pub fn alert(text: &str) {
        unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("Hamstero").as_ptr(), MB_ICONWARNING) };
    }
    fn crypt(data: &[u8], lock: bool) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        unsafe {
            let ok = if lock {
                CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            };
            if ok == 0 {
                return None;
            }
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as _);
            Some(v)
        }
    }
    const NAME: &str = "EVE-Handelstool";
    /// Autostart-Eintrag des angemeldeten Benutzers, für Tests über EVE_RUNKEY umlenkbar.
    fn run_key() -> String {
        std::env::var("EVE_RUNKEY").unwrap_or_else(|_| r"Software\Microsoft\Windows\CurrentVersion".into())
    }
    fn command() -> Option<String> {
        Some(format!("\"{}\" --background", std::env::current_exe().ok()?.display()))
    }
    fn read(key: &str, kind: u32) -> Option<Vec<u8>> {
        let (mut buf, mut len) = (vec![0u8; 4096], 4096u32);
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(NAME).as_ptr(), kind, null_mut(), buf.as_mut_ptr() as _, &mut len) };
        buf.truncate(len as usize);
        (r == 0).then_some(buf)
    }
    /// Startet das Tool mit Windows? Im Task-Manager ausgeschaltet zählt als aus.
    pub fn autostart() -> Option<bool> {
        let set = read(&format!(r"{}\Run", run_key()), RRF_RT_REG_SZ).zip(command()).is_some_and(|(b, c)| {
            let text: Vec<u16> = b.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).take_while(|c| *c != 0).collect();
            String::from_utf16_lossy(&text).eq_ignore_ascii_case(&c)
        });
        let off = read(&format!(r"{}\Explorer\StartupApproved\Run", run_key()), RRF_RT_REG_BINARY).is_some_and(|b| b.first().is_some_and(|x| x & 1 == 1));
        Some(set && !off)
    }
    pub fn set_autostart(on: bool) -> bool {
        let (run, name) = (wide(&format!(r"{}\Run", run_key())), wide(NAME));
        unsafe {
            if on {
                let Some(text) = command().map(|c| wide(&c)) else { return false };
                RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(&format!(r"{}\Explorer\StartupApproved\Run", run_key())).as_ptr(), name.as_ptr());
                RegSetKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), name.as_ptr(), REG_SZ, text.as_ptr() as _, text.len() as u32 * 2) == 0
            } else {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), name.as_ptr());
                autostart() == Some(false)
            }
        }
    }
    /// Schreibt eine Datei, die nur der eigene Benutzer lesen darf. Unter Windows schützt sie der Profilordner.
    pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
        let tmp = path.with_extension("neu");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(tmp, path)
    }
    pub fn protect(d: &[u8]) -> Option<Vec<u8>> { crypt(d, true) }
    pub fn unprotect(d: &[u8]) -> Option<Vec<u8>> { crypt(d, false) }
}
/// Linux, für den Server-Betrieb. Den Login schützen dort die Dateirechte, nur der Dienst darf ihn lesen.
#[cfg(not(windows))]
mod imp {
    pub fn open(url: &str) { println!("{url}") }
    pub fn alert(text: &str) { eprintln!("{text}") }
    pub fn autostart() -> Option<bool> { None }
    pub fn set_autostart(_: bool) -> bool { false }
    /// Schreibt eine Datei, die nur der eigene Benutzer lesen darf. Unter Windows schützt sie der Profilordner.
    pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
        let tmp = path.with_extension("neu");
        use std::{io::Write, os::unix::fs::{OpenOptionsExt, PermissionsExt}};
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(tmp, path)
    }
    pub fn protect(d: &[u8]) -> Option<Vec<u8>> { Some(d.to_vec()) }
    pub fn unprotect(d: &[u8]) -> Option<Vec<u8>> { Some(d.to_vec()) }
}
pub use imp::*;
