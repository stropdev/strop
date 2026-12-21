//! Native resources and process creation. Do not launch through cmd.exe or a WSL shell.
use crate::{
    dropped, operand,
    settings::Settings,
    startup::{self, Probe},
};
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};
use windows_sys::Win32::{
    Foundation::HMODULE, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};

/// GPUI has already multiplied WM_MOUSE(H)WHEEL / WHEEL_DELTA by the user's scroll
/// lines/chars setting. Undo that factor (page mode included) to get wheel notches. The
/// setting is read per event so a change applies without restarting strop.
pub fn wheel_notches(p: gpui::Point<f32>) -> io::Result<[f64; 2]> {
    fn axis(delta: f32, setting: SYSTEM_PARAMETERS_INFO_ACTION) -> io::Result<f64> {
        if delta == 0.0 {
            return Ok(0.0);
        }
        let mut amount = 0u32;
        // SAFETY: both wheel-scroll queries write one UINT through `pvParam`, and
        // `amount` is a live u32 for the whole call.
        if unsafe { SystemParametersInfoW(setting, 0, (&raw mut amount).cast(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(if amount == 0 {
            0.0
        } else {
            f64::from(delta) / f64::from(amount)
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
    let Some(text) = operand.to_str() else {
        return Ok(operand);
    };
    let cwd = env::current_dir().ok();
    let windows_cwd = cwd.as_deref().and_then(Path::to_str);
    let operand = match operand::decide(text, windows_cwd, &settings.cwd, |p| Path::new(p).exists())
    {
        operand::Decision::PassThrough => return Ok(operand),
        operand::Decision::Refuse(message) => return Err(message),
        operand::Decision::Convert(absolute) => OsString::from(absolute),
    };
    wslpath(settings, &operand)
}
/// A dropped file's path (#409) as the editor reads it. A process spawn: the caller keeps it
/// off the window's thread.
pub fn dropped_path(settings: &Settings, path: &Path) -> Result<String, String> {
    let operand = dropped::operand(path)?;
    let converted = wslpath(settings, OsStr::new(&operand))?;
    converted
        .into_string()
        .map_err(|name| format!("wslpath returned a name that is not Unicode: {name:?}"))
}
fn wslpath(settings: &Settings, operand: &OsStr) -> Result<OsString, String> {
    let out = wsl(settings)
        .arg("wslpath")
        .arg("-u")
        .arg(operand)
        .output()
        .map_err(launch_error)?;
    if !out.status.success() {
        return Err(format!(
            "could not convert {operand:?} with wslpath: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let text = String::from_utf8(out.stdout)
        .map_err(|error| format!("wslpath returned non-UTF-8 output: {error}"))?;
    let path = text.strip_suffix('\n').unwrap_or(&text);
    if !path.starts_with('/') {
        return Err(format!(
            "wslpath did not return an absolute WSL path for {operand:?}"
        ));
    }
    Ok(path.into())
}
/// Find the editor, and check the user and `cwd`, with one `wsl.exe --exec sh -c` probe
/// (see `startup`); the answer is the command to launch.
fn resolve_command(settings: &Settings) -> Result<String, String> {
    let out = wsl(settings)
        .args(["sh", "-c", startup::PROBE, "_"])
        .arg(&settings.cwd)
        .arg(&settings.strop)
        .arg(if settings.strop == startup::DEFAULT_COMMAND {
            "1"
        } else {
            "0"
        })
        .arg(if settings.session.is_some() { "1" } else { "0" })
        .output()
        .map_err(launch_error)?;
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    startup::classify(
        &startup::Settings {
            cwd: &settings.cwd,
            strop: &settings.strop,
            user: settings.user.as_deref(),
            session: settings.session.as_deref(),
        },
        &Probe {
            code: out.status.code(),
            stdout: &stdout,
            stderr: &stderr,
        },
    )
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
    let command = resolve_command(settings)?;
    let mut c = wsl(settings);
    let operand = operand.map(|op| path_operand(settings, op)).transpose()?;
    c.arg(command)
        .args(startup::launch_args(settings.session.as_deref(), operand));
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
            destroy(handle);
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
        let module = module();
        for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let n = system_metric(metric, dpi);
            let icon = if let Some((_, existing)) = self.sizes.iter().find(|(size, _)| *size == n) {
                *existing
            } else {
                let handle = load_icon(module, n);
                if handle.is_null() {
                    return Err(io::Error::last_os_error().to_string());
                }
                self.sizes.push((n, handle));
                handle
            };
            set_icon(h.hwnd.get(), kind as usize, icon);
        }
        self.dpi = Some(dpi);
        Ok(())
    }
}

// One unsafe operation each, so each safety argument is checked on its own.
fn destroy(handle: HICON) {
    // SAFETY: LoadImageW returned a non-shared icon owned by this cache, and
    // it is taken out of the cache before this call, so it is destroyed once.
    unsafe {
        DestroyIcon(handle);
    }
}
fn module() -> HMODULE {
    // SAFETY: a null name asks for this process's own module; nothing is read through it.
    unsafe { GetModuleHandleW(std::ptr::null()) }
}
fn system_metric(index: SYSTEM_METRICS_INDEX, dpi: u32) -> i32 {
    // SAFETY: a plain query of a system metric at a DPI; no pointers.
    unsafe { windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(index, dpi) }
}
fn load_icon(module: HMODULE, size: i32) -> HICON {
    // SAFETY: `module` is this process's module, resource 1 is the icon group
    // `build.rs` embeds, and no file name is read (an integer resource id).
    unsafe { LoadImageW(module, 1usize as _, IMAGE_ICON, size, size, 0) }
}
fn set_icon(hwnd: isize, kind: usize, icon: HICON) {
    // SAFETY: `hwnd` is GPUI's live window and `icon` is a handle this cache
    // keeps alive until the window has been destroyed.
    unsafe {
        SendMessageW(hwnd as _, WM_SETICON, kind, icon as isize);
    }
}
