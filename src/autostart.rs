//! Launch the daemon at login.

use std::path::{Path, PathBuf};

pub use platform::{is_enabled, refresh, set};

fn executable() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn write_entry(path: &Path, body: &str) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

#[cfg(any(target_os = "linux", test))]
fn desktop_exec(exe: &str) -> String {
    // Desktop entries unescape the string before unquoting the argument.
    let exe = exe.replace('\\', r"\\\\").replace('"', r#"\\""#).replace('$', r"\\$").replace('`', r"\\`")
        .replace('%', "%%").replace('\n', r"\n").replace('\r', r"\r");
    format!("Exec=\"{exe}\" daemon")
}

#[cfg(any(target_os = "linux", test))]
fn refresh_desktop(path: &Path, exe: &str) -> Result<(), String> {
    let body = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    // Keep user settings (in particular Hidden and X-GNOME-Autostart-enabled).
    let exec = desktop_exec(exe);
    let mut lines: Vec<_> = body.lines().collect();
    let Some(header) = lines.iter().position(|l| l.trim() == "[Desktop Entry]") else {
        return Err(format!("{}: missing [Desktop Entry]", path.display()));
    };
    let mut entry = lines[header + 1..].iter_mut().take_while(|l| !l.trim_start().starts_with('['));
    match entry.find(|l| l.split_once('=').is_some_and(|(key, _)| key.trim() == "Exec")) {
        Some(line) if *line == exec => return Ok(()),
        Some(line) => *line = &exec,
        None => lines.insert(header + 1, &exec),
    }
    write_entry(path, &(lines.join("\n") + "\n"))
}

#[test]
fn desktop_follows_a_moved_executable_only_when_installed() {
    let dir = std::env::temp_dir().join(format!("copym-desktop-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("copym.desktop");
    let exe = "/home/a b/$tools/100%/copym";
    refresh_desktop(&path, exe).unwrap();
    assert!(!path.exists());
    let body = "[Desktop Entry]\nHidden=true\nExec=\"/old/copym\" daemon\n[Desktop Action foo]\nExec=foo\n";
    std::fs::write(&path, body).unwrap();
    refresh_desktop(&path, exe).unwrap();
    let expected = body.replace("/old/copym", r"/home/a b/\\$tools/100%%/copym");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    // A matching entry (even without the final newline) needs no rewrite.
    std::fs::write(&path, expected.trim_end()).unwrap();
    refresh_desktop(&path, exe).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected.trim_end());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    fn path() -> Result<PathBuf, String> {
        Ok(dirs::config_dir().ok_or("no config dir")?.join("autostart/copym.desktop"))
    }

    pub fn is_enabled() -> bool {
        path().is_ok_and(|p| p.is_file())
    }

    pub fn refresh() -> Result<(), String> {
        refresh_desktop(&path()?, &executable()?.to_string_lossy())
    }

    pub fn set(enabled: bool) -> Result<String, String> {
        let path = path()?;
        if enabled {
            let exec = desktop_exec(&executable()?.to_string_lossy());
            let body = format!(
                "[Desktop Entry]\nType=Application\nName=copym\nComment=Clipboard manager\n\
                 {exec}\nIcon=edit-paste\nTerminal=false\nNoDisplay=true\n\
                 X-GNOME-Autostart-enabled=true\nX-KDE-autostart-phase=2\n"
            );
            std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            write_entry(&path, &body)?;
        } else {
            remove(&path)?;
        }
        Ok(path.display().to_string())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    const LABEL: &str = "io.github.xiecheesejohn.copym";
    const OLD_LABEL: &str = "io.github.copym";

    fn dir() -> Result<PathBuf, String> {
        Ok(dirs::home_dir().ok_or("no home dir")?.join("Library/LaunchAgents"))
    }

    fn paths(dir: &Path) -> [PathBuf; 2] {
        [LABEL, OLD_LABEL].map(|label| dir.join(format!("{label}.plist")))
    }

    pub fn is_enabled() -> bool {
        dir().is_ok_and(|dir| paths(&dir).iter().any(|p| p.is_file()))
    }

    fn plist(exe: &Path, log: &Path) -> Result<String, String> {
        if exe.starts_with("/Volumes") || exe.iter().any(|part| part == "AppTranslocation") {
            return Err(t!(
                "请先将 copym.app 拖入「应用程序」文件夹，从那里打开后再开启登录时自动启动。",
                "Drag copym.app to Applications and open it there before enabling start at login."
            ).into());
        }
        let esc = |p: &Path| p.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let exe = esc(exe);
        let log = esc(log);
        Ok(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>AssociatedBundleIdentifiers</key><array><string>{LABEL}</string></array>
  <key>ProgramArguments</key><array><string>{exe}</string><string>daemon</string></array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#
        ))
    }

    fn install(dir: &Path, exe: &Path, log: &Path) -> Result<(), String> {
        let body = plist(exe, log)?;
        let [path, old] = paths(dir);
        if std::fs::read_to_string(&path).ok().as_ref() != Some(&body) {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            write_entry(&path, &body)?;
        }
        // The old job may be this very daemon. Let it run until logout.
        remove(&old)
    }

    #[test]
    fn migrates_login_item_without_losing_it_on_a_temporary_launch() {
        let dir = std::env::temp_dir().join(format!("copym-agents-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let [path, old] = paths(&dir);
        let log = Path::new("/Users/A&B/log");
        std::fs::write(&old, "legacy").unwrap();
        for exe in ["/Volumes/copym/copym.app/Contents/MacOS/copym", "/private/var/folders/x/AppTranslocation/uuid/d/copym.app/Contents/MacOS/copym"] {
            assert!(install(&dir, Path::new(exe), log).unwrap_err().contains("copym.app"));
            assert_eq!(std::fs::read_to_string(&old).unwrap(), "legacy");
            assert!(!path.exists());
        }
        let exe = Path::new("/Applications/A&B <test>/copym.app/Contents/MacOS/copym");
        install(&dir, exe, log).unwrap();
        assert!(!old.exists());
        let body = std::fs::read_to_string(&path).unwrap();
        assert!(body.contains("<key>AssociatedBundleIdentifiers</key><array><string>io.github.xiecheesejohn.copym</string></array>"));
        assert!(body.contains("A&amp;B &lt;test&gt;/copym.app/Contents/MacOS/copym</string><string>daemon</string>"));
        assert_eq!(body.matches("/Users/A&amp;B/log").count(), 2);
        std::fs::write(&old, "duplicate").unwrap();
        install(&dir, exe, log).unwrap();
        assert!(!old.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    pub fn refresh() -> Result<(), String> {
        if is_enabled() {
            set(true)?;
        }
        Ok(())
    }

    pub fn set(enabled: bool) -> Result<String, String> {
        let dir = dir()?;
        let [path, old] = paths(&dir);
        if enabled {
            install(&dir, &executable()?, &crate::config::log_path())?;
        } else {
            remove(&old).and(remove(&path))?;
            let uid = unsafe { libc::getuid() };
            for label in [OLD_LABEL, LABEL] {
                // A job installed during this session may not be loaded yet.
                let _ = std::process::Command::new("/bin/launchctl").args(["bootout", &format!("gui/{uid}/{label}")]).output();
            }
        }
        Ok(path.display().to_string())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::mem::size_of_val;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
    use windows_sys::core::{PCWSTR, w};

    const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    const NAME: PCWSTR = w!("copym");

    fn command(exe: &Path) -> Vec<u16> {
        let mut cmd = std::ffi::OsString::from("\"");
        cmd.push(exe);
        cmd.push("\" daemon\0");
        cmd.encode_wide().collect()
    }

    fn read() -> Result<Option<Vec<u16>>, String> {
        let mut data = vec![0u16; 260];
        loop {
            // RegGetValueW reports bytes, including the terminating NUL.
            let mut bytes = size_of_val(data.as_slice()) as u32;
            let code = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, null_mut(), data.as_mut_ptr().cast(), &mut bytes) };
            match code {
                ERROR_FILE_NOT_FOUND => return Ok(None),
                ERROR_MORE_DATA => data.resize(bytes as usize / 2 + 1, 0),
                ERROR_SUCCESS => {
                    data.truncate(bytes as usize / 2);
                    return Ok(Some(data));
                }
                _ => return Err(std::io::Error::from_raw_os_error(code as i32).to_string()),
            }
        }
    }

    pub fn is_enabled() -> bool {
        matches!(read(), Ok(Some(_)))
    }

    pub fn refresh() -> Result<(), String> {
        if let Some(old) = read()? {
            let cmd = command(&executable()?);
            if old != cmd {
                write(&cmd)?;
            }
        }
        Ok(())
    }

    fn write(cmd: &[u16]) -> Result<(), String> {
        // RegSetKeyValueW also creates the Run subkey if it is missing.
        let code = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ, cmd.as_ptr().cast(), size_of_val(cmd) as u32) };
        if code != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(code as i32).to_string());
        }
        Ok(())
    }

    pub fn set(enabled: bool) -> Result<String, String> {
        if enabled {
            write(&command(&executable()?))?;
        } else {
            let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
            if !matches!(code, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND) {
                return Err(std::io::Error::from_raw_os_error(code as i32).to_string());
            }
        }
        Ok(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\copym".into())
    }

    #[test]
    fn quoted_run_command() {
        let cmd = command(Path::new(r"C:\程序 Files\copym.exe"));
        assert_eq!(String::from_utf16(&cmd).unwrap(), "\"C:\\程序 Files\\copym.exe\" daemon\0");
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    pub fn set(_: bool) -> Result<String, String> {
        Err("unsupported platform".into())
    }

    pub fn is_enabled() -> bool {
        false
    }

    pub fn refresh() -> Result<(), String> {
        Ok(())
    }
}

/// Windows: put "copym" in the Start menu (so Windows search finds it), pointing
/// at this exe. Rewritten on every daemon start, which also follows a moved exe.
#[cfg(windows)]
pub fn ensure_start_menu_shortcut() -> Result<std::path::PathBuf, String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // %APPDATA%\Microsoft\Windows\Start Menu\Programs
    let dir = dirs::data_dir().ok_or("no APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("copym.lnk");
    let e = |e: windows::core::Error| e.to_string();
    unsafe {
        // Ok if COM is already initialised on this thread.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(e)?;
        link.SetPath(&HSTRING::from(exe.as_os_str())).map_err(e)?;
        link.SetArguments(&HSTRING::from("show")).map_err(e)?;
        if let Some(parent) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(parent.as_os_str())).map_err(e)?;
        }
        link.SetDescription(&HSTRING::from(t!("copym 剪贴板历史", "copym clipboard history"))).map_err(e)?;
        link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0).map_err(e)?;
        let file: IPersistFile = link.cast().map_err(e)?;
        file.Save(&HSTRING::from(path.as_os_str()), true).map_err(e)?;
    }
    Ok(path)
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn start_menu_shortcut() {
        let path = super::ensure_start_menu_shortcut().unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 0, "{}", path.display());
    }
}
