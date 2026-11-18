use crate::error::Result;
use serde::Serialize;

/// What a Windows shortcut (.lnk) points at.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    /// The shortcut's own file name without `.lnk` — usually a clean game title.
    pub name: String,
    pub target: String,
    pub arguments: Option<String>,
    pub working_dir: Option<String>,
}

#[cfg(windows)]
pub fn resolve(path: &str) -> Result<Shortcut> {
    let name = std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let path = path.to_string();
    // Run on a dedicated thread so COM initialization never clashes with the UI thread's apartment.
    let (target, arguments, working_dir) = std::thread::spawn(move || read_lnk(&path))
        .join()
        .map_err(|_| "Couldn't read the shortcut")??;
    if target.is_empty() {
        return Err("This shortcut doesn't point to a file (it might be a store or web shortcut)".into());
    }
    Ok(Shortcut { name, target, arguments, working_dir })
}

#[cfg(windows)]
fn read_lnk(path: &str) -> Result<(String, Option<String>, Option<String>)> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
        STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    fn com_err(e: windows::core::Error) -> crate::error::Error {
        crate::error::Error(format!("Couldn't read the shortcut: {}", e.message()))
    }
    fn wide_to_string(buf: &[u16]) -> Option<String> {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(com_err)?;
        let result = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(com_err)?;
            link.cast::<IPersistFile>()
                .map_err(com_err)?
                .Load(&HSTRING::from(path), STGM_READ)
                .map_err(com_err)?;

            let mut buf = vec![0u16; 32768];
            // Flags 0 = expand environment variables in the target path.
            link.GetPath(&mut buf, std::ptr::null_mut(), 0).map_err(com_err)?;
            let target = wide_to_string(&buf).unwrap_or_default();

            buf.fill(0);
            link.GetArguments(&mut buf).map_err(com_err)?;
            let arguments = wide_to_string(&buf);

            buf.fill(0);
            link.GetWorkingDirectory(&mut buf).map_err(com_err)?;
            let working_dir = wide_to_string(&buf);

            Ok((target, arguments, working_dir))
        })();
        CoUninitialize();
        result
    }
}

#[cfg(not(windows))]
pub fn resolve(_path: &str) -> Result<Shortcut> {
    Err("Shortcuts are only supported on Windows".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::resolve;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    #[test]
    fn resolves_lnk_target_args_and_dir() {
        let dir = std::env::temp_dir().join(format!("shelf-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("My Game.exe");
        std::fs::write(&exe, b"").unwrap();
        let lnk = dir.join("My Cool Game.lnk");

        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(exe.as_os_str())).unwrap();
            link.SetArguments(&HSTRING::from(r#"-windowed "-cfg=a b.ini""#)).unwrap();
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str())).unwrap();
            link.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(lnk.as_os_str()), true).unwrap();
            CoUninitialize();
        }

        let s = resolve(&lnk.to_string_lossy()).unwrap();
        assert_eq!(s.name, "My Cool Game");
        assert_eq!(s.target.to_lowercase(), exe.to_string_lossy().to_lowercase());
        assert_eq!(s.arguments.as_deref(), Some(r#"-windowed "-cfg=a b.ini""#));
        assert_eq!(s.working_dir.map(|d| d.to_lowercase()), Some(dir.to_string_lossy().to_lowercase()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
