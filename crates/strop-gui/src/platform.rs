//! Native resources and process creation. Do not launch through cmd.exe or a WSL shell.
use crate::settings::Settings;
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    env,
    ffi::OsString,
    io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*};

/// GPUI has already multiplied WM_MOUSE(H)WHEEL / WHEEL_DELTA by the
/// user's scroll lines/chars setting. Undo that factor, including page mode.
/// Query the same SPI setting so changes apply without restarting strop.
pub fn wheel_notches(p: gpui::Point<f32>) -> io::Result<[f64; 2]> {
    fn axis(delta: f32, setting: u32) -> io::Result<f64> {
        if delta == 0.0 {
            return Ok(0.0);
        }
        let mut amount = 0u32;
        // The two SPI_GETWHEELSCROLL* requests write one UINT to pvParam.
        if unsafe { SystemParametersInfoW(setting, 0, (&raw mut amount).cast(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(if amount == 0 {
            0.0
        } else {
            f64::from(delta) / f64::from(amount as f32)
        })
    }
    Ok([
        axis(p.x, SPI_GETWHEELSCROLLCHARS)?,
        axis(p.y, SPI_GETWHEELSCROLLLINES)?,
    ])
}

pub fn settings_file() -> Result<PathBuf, String> {
    env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("strop/gui.toml"))
        .ok_or_else(|| "APPDATA missing; using default GUI settings".into())
}
fn wsl(settings: &Settings) -> Command {
    let mut c = Command::new("wsl.exe");
    c.creation_flags(0x08000000); // CREATE_NO_WINDOW: the window owns all UI.
    if let Some(d) = &settings.distro {
        c.arg("-d").arg(d);
    }
    if let Some(u) = &settings.user {
        c.arg("-u").arg(u);
    }
    c.arg("--cd").arg(&settings.cwd).arg("--exec");
    c
}
fn launch_error(e: io::Error) -> String {
    if e.kind() == io::ErrorKind::NotFound {
        "WSL is missing: wsl.exe was not found".into()
    } else {
        format!("could not launch WSL: {e}")
    }
}
fn path_operand(settings: &Settings, operand: OsString) -> Result<OsString, String> {
    if !Path::new(&operand)
        .components()
        .any(|c| matches!(c, std::path::Component::Prefix(_)))
    {
        return Ok(operand);
    }
    let out = wsl(settings)
        .arg("wslpath")
        .arg("-u")
        .arg(&operand)
        .output()
        .map_err(launch_error)?;
    if !out.status.success() {
        return Err(format!(
            "could not convert {operand:?} with wslpath: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let text = String::from_utf8(out.stdout).map_err(|_| "wslpath returned non-UTF-8 output")?;
    let path = text.strip_suffix('\n').unwrap_or(&text);
    if !path.starts_with('/') {
        return Err(format!(
            "wslpath did not return an absolute WSL path for {operand:?}"
        ));
    }
    Ok(path.into())
}
pub fn launch(settings: &Settings, operand: Option<OsString>) -> Result<Child, String> {
    if let Some(wanted) = &settings.distro {
        let out = Command::new("wsl.exe")
            .creation_flags(0x08000000)
            .args(["--list", "--quiet"])
            .output()
            .map_err(launch_error)?;
        let names = if out.stdout.contains(&0) {
            String::from_utf16_lossy(
                &out.stdout
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect::<Vec<_>>(),
            )
        } else {
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        if !out.status.success()
            || !names
                .trim_start_matches('\u{feff}')
                .lines()
                .any(|x| x.trim().eq_ignore_ascii_case(wanted))
        {
            return Err(format!("WSL distribution {wanted:?} is unavailable"));
        }
    }
    let mut c = wsl(settings);
    c.arg(&settings.strop).arg("--ui-stdio");
    if let Some(op) = operand {
        c.arg("--").arg(path_operand(settings, op)?);
    }
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(launch_error)
}
// Icons are not LR_SHARED: a cached system handle need not have the requested
// dimensions. Own one HICON per pixel size until the window has been destroyed.
#[derive(Default)]
pub struct Icons {
    sizes: Vec<(i32, HICON)>,
    dpi: Option<u32>,
}
impl Drop for Icons {
    fn drop(&mut self) {
        for (_, handle) in self.sizes.drain(..) {
            // LoadImageW returned a non-shared icon owned by this cache.
            unsafe {
                DestroyIcon(handle);
            }
        }
    }
}
impl Icons {
    pub fn install(&mut self, window: &Window) -> Result<(), String> {
        let dpi = (window.scale_factor() * 96.).round() as u32;
        if self.dpi == Some(dpi) {
            return Ok(());
        }
        let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window)
            .map_err(|e| e.to_string())?
            .as_raw()
        else {
            return Err("missing Win32 window".into());
        };
        // GPUI owns this HWND. Resource 1 is our compiled icon group. Keep both
        // handles live across WM_SETICON; the owner outlives Application::run.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
                let n = windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(metric, dpi);
                let icon =
                    if let Some((_, existing)) = self.sizes.iter().find(|(size, _)| *size == n) {
                        *existing
                    } else {
                        let handle = LoadImageW(module, 1usize as _, IMAGE_ICON, n, n, 0);
                        if handle.is_null() {
                            return Err(io::Error::last_os_error().to_string());
                        }
                        self.sizes.push((n, handle));
                        handle
                    };
                SendMessageW(h.hwnd.get() as _, WM_SETICON, kind as usize, icon as isize);
            }
        }
        self.dpi = Some(dpi);
        Ok(())
    }
}
