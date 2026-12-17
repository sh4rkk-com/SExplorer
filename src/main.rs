#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod core;
mod gui;

use crate::core::indexer::{
    WindowSizeMode, load_window_position_on_start, load_window_was_maximized_on_start,
    load_windows_size_mode_on_start,
};
use crate::core::launch::{
    Instance, LaunchError, acquire_or_forward, existing_directories, parse_args,
    resident_is_running,
};
use crate::core::utils::fonts::apply_custom_font_definitions;
use crate::core::window_family;
use crate::gui::MainWindow;
use crate::gui::windows::windowsoverrides::set_egui_ctx;
use eframe::{NativeOptions, egui};
use std::os::windows::ffi::OsStrExt;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, MB_ICONERROR, MB_OK, MessageBoxW, SM_CXSCREEN, SM_CYSCREEN,
};
use windows::core::PCWSTR;

fn main() -> eframe::Result<()> {
    let launch_options = match parse_args(std::env::args()) {
        Ok(options) => options,
        Err(error) => {
            show_launch_error(&error);
            return Ok(());
        }
    };
    let launch_paths = match existing_directories(&launch_options) {
        Ok(paths) => paths,
        Err(error) => {
            show_launch_error(&error);
            return Ok(());
        }
    };

    if let Some(on) = launch_options.set_default {
        std::process::exit(apply_default(on));
    }

    if launch_options.quit {
        window_family::request_quit();
        return Ok(());
    }

    /* Started by another SExplorer to wait hidden until a window is needed. */
    let spare = launch_options.new_window && launch_options.background;
    let instance_guard = if spare {
        if !window_family::start_as_spare() {
            return Ok(());
        }
        None
    } else if launch_options.new_window {
        None
    } else {
        match acquire_or_forward(&launch_paths, launch_options.background) {
            Ok(Instance::Resident(guard)) => Some(guard),
            Ok(Instance::Extra) => None,
            Ok(Instance::Done) => return Ok(()),
            Err(error) => {
                show_launch_error(&error);
                return Ok(());
            }
        }
    };
    let start_hidden = spare || (instance_guard.is_some() && launch_options.background);
    if !start_hidden {
        window_family::start_in_use();
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    crate::gui::windows::windowsoverrides::set_resident(instance_guard.is_some(), start_hidden);

    if instance_guard.is_some() {
        crate::gui::windows::windowsoverrides::watch_win_e();
    }

    let icon = load_icon();
    let window_size_mode = load_windows_size_mode_on_start();
    let was_maximized = load_window_was_maximized_on_start();
    let should_maximize = was_maximized || matches!(window_size_mode, WindowSizeMode::FullScreen);

    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) } as f32;
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) } as f32;

    let window_size = match window_size_mode {
        WindowSizeMode::FullScreen => egui::Vec2::new(screen_w, screen_h),
        WindowSizeMode::Custom { width, height } => {
            egui::Vec2::new(width.min(screen_w), height.min(screen_h))
        }
    };

    let pos_x = ((screen_w - window_size.x) * 0.5).max(0.0);
    let pos_y = ((screen_h - window_size.y) * 0.5).max(0.0);

    let saved_position = load_window_position_on_start();
    let initial_position = saved_position
        .map(|(x, y)| egui::pos2(x as f32, y as f32))
        .unwrap_or_else(|| egui::pos2(pos_x, pos_y));

    let mut viewport = egui::ViewportBuilder::default()
        .with_maximized(should_maximize)
        .with_icon(icon)
        .with_title_shown(false)
        .with_decorations(false)
        .with_transparent(true)
        .with_clamp_size_to_monitor_size(true);

    // Supplying normal-window geometry alongside a maximized viewport can
    // make Windows briefly realize the restore rectangle before maximizing.
    if !should_maximize {
        viewport = viewport
            .with_inner_size(window_size)
            .with_position(initial_position);
    }

    // Before the graphics device exists, or the driver won't see it this launch.
    // SExplorer: disabled, writes a profile into the NVIDIA driver settings.
    // crate::core::nvidia_profile::ensure_gsync_disabled();

    let options = NativeOptions {
        viewport,
        wgpu_options: low_latency_wgpu_options(),
        ..Default::default()
    };

    eframe::run_native(
        "SExplorer",
        options,
        Box::new(|cc| {
            let mut fonts = egui::FontDefinitions::default();

            apply_custom_font_definitions(&mut fonts);

            cc.egui_ctx.set_fonts(fonts);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            set_egui_ctx(&cc.egui_ctx);

            Ok(Box::new(MainWindow::new_with_paths(launch_paths.clone())))
        }),
    )
}

// Real hardware first (a discrete GPU, then integrated), then DX12 among
// adapters of the same kind. The software renderer must not win on backend alone.
fn adapter_rank(
    device_type: eframe::wgpu::DeviceType,
    backend: eframe::wgpu::Backend,
) -> (u8, bool) {
    use eframe::wgpu::{Backend, DeviceType};

    let hardware = match device_type {
        DeviceType::DiscreteGpu => 3,
        DeviceType::IntegratedGpu => 2,
        DeviceType::VirtualGpu | DeviceType::Other => 1,
        DeviceType::Cpu => 0,
    };
    (hardware, backend == Backend::Dx12)
}

// Keep the hover highlight on the cursor. With Vulkan, or with vsync (eframe's
// default), what's on screen trails the mouse, which is easy to see when
// moving over the item list on a 60 Hz display. Prefer a DX12 adapter and
// present without vsync. eframe already queues at most one frame
// (`SurfaceConfig::LOW_LATENCY`); this keeps that.
// Eden repaints on demand, so this only costs anything while the UI changes;
// animations ask for their next frame at ANIMATION_FRAME_INTERVAL instead of
// right away, so they don't run uncapped.
fn low_latency_wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{SurfaceConfig, WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    use eframe::wgpu;

    let mut setup = WgpuSetupCreateNew::without_display_handle();
    /* A DirectComposition swapchain carries alpha, so the tab strip can show the
    system Mica backdrop the way File Explorer does. Without DX12 the surface
    stays opaque and the UI paints a solid tab strip instead. */
    setup
        .instance_descriptor
        .backend_options
        .dx12
        .presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    /* Probing Vulkan and OpenGL drivers as well cost hundreds of milliseconds
    on every launch, and DX12 is the backend chosen anyway. Every Windows 10 and
    11 PC has a DX12 adapter, if only the WARP software one. */
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    setup.native_adapter_selector = Some(std::sync::Arc::new(|adapters, surface| {
        adapters
            .iter()
            .filter(|adapter| surface.is_none_or(|surface| adapter.is_surface_supported(surface)))
            .max_by_key(|adapter| {
                let info = adapter.get_info();
                adapter_rank(info.device_type, info.backend)
            })
            .cloned()
            .ok_or_else(|| "no graphics adapter can present to this window".to_owned())
    }));

    WgpuConfiguration {
        surface: SurfaceConfig {
            present_mode: wgpu::PresentMode::AutoNoVsync,
            desired_maximum_frame_latency: Some(1),
        },
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

/* Also starts the copy that waits in memory, or ends it, so the change counts at once.
Returns the exit code: SIGN_OUT_NEEDED when Windows gets Win+E back only at the next
sign-in. */
fn apply_default(on: bool) -> i32 {
    const SIGN_OUT_NEEDED: i32 = 2;
    if !on {
        crate::core::default_app::turn_off();
        window_family::request_quit();
        for _ in 0..30 {
            if !resident_is_running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let unanswered = crate::gui::windows::windowsoverrides::win_e_is_unanswered();
        return if unanswered { SIGN_OUT_NEEDED } else { 0 };
    }
    let Ok(exe) = std::env::current_exe() else {
        return 1;
    };
    if let Err(err) = crate::core::default_app::turn_on(&exe) {
        eprintln!("Could not make SExplorer the default: {err}");
        return 1;
    }
    let _ = std::process::Command::new(exe).arg("--background").spawn();
    0
}

fn show_launch_error(error: &LaunchError) {
    let message = error.message();

    #[cfg(windows)]
    {
        let text: Vec<u16> = std::ffi::OsStr::new(&message)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let title: Vec<u16> = std::ffi::OsStr::new("SExplorer")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let _ = MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    #[cfg(not(windows))]
    eprintln!("{message}");
}

static ICON_BYTES: &[u8] = include_bytes!("assets/icon.ico");

fn load_icon() -> egui::IconData {
    /* SExplorer stands in for File Explorer, so its window and taskbar button
    use the icon of the system's own explorer.exe, read at runtime. */
    #[cfg(windows)]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let explorer = std::path::Path::new(&windir).join("explorer.exe");
        if let Some((rgba, width, height)) = crate::core::icons::icon_rgba_at_size(&explorer, 256) {
            return egui::IconData {
                rgba,
                width,
                height,
            };
        }
    }
    match image::load_from_memory(ICON_BYTES) {
        Ok(img) => {
            let rgba = img.into_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData {
            rgba: vec![0u8; 64 * 64 * 4],
            width: 64,
            height: 64,
        },
    }
}

#[cfg(test)]
#[path = "../tests/unit/gpu.rs"]
mod tests;
