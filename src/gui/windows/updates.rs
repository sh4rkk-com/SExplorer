use crate::core::i18n::I18n;
use crate::core::utils::widgets::{page_button, page_note, page_text, show_page};
use crate::gui::theme::ThemePalette;
use crate::gui::windows::containers::structs::{UpdateCheckStatus, UpdateInfo, UpdateWindow};
use eframe::egui;
use serde::Deserialize;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/sh4rkk-com/SExplorer/releases/latest";

const LONGEST_WAIT: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
}

pub fn start_update_check(settings: &mut UpdateWindow) {
    if matches!(settings.status, UpdateCheckStatus::Checking) {
        settings.open = true;
        return;
    }

    let (result_tx, result_rx) = mpsc::channel();
    settings.open = true;
    settings.status = UpdateCheckStatus::Checking;
    settings.result_rx = Some(result_rx);

    thread::spawn(move || {
        let result = fetch_latest_release().and_then(|release| {
            let latest_version = release.tag_name.trim_start_matches(['v', 'V']).to_string();
            let current_version = env!("CARGO_PKG_VERSION");

            let current = semver::Version::parse(current_version)
                .map_err(|error| format!("Invalid current version: {error}"))?;
            let latest = semver::Version::parse(&latest_version)
                .map_err(|error| format!("Invalid release version: {error}"))?;

            if latest > current {
                Ok(UpdateInfo {
                    version: latest_version,
                    release_url: release.html_url,
                })
            } else {
                Ok(UpdateInfo {
                    version: current_version.to_string(),
                    release_url: String::new(),
                })
            }
        });

        let _ = result_tx.send(result);
    });
}

fn fetch_latest_release() -> Result<GithubRelease, String> {
    ureq::get(LATEST_RELEASE_API)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "SExplorer")
        .timeout(LONGEST_WAIT)
        .call()
        .map_err(|error| error.to_string())?
        .into_json::<GithubRelease>()
        .map_err(|error| error.to_string())
}

pub fn draw_update_window(
    i18n: &I18n,
    ctx: &egui::Context,
    settings: &mut UpdateWindow,
    palette: &ThemePalette,
) -> Option<String> {
    if let Some(result) = settings
        .result_rx
        .as_ref()
        .and_then(|receiver| receiver.try_recv().ok())
    {
        settings.result_rx = None;
        settings.status = match result {
            Ok(info) if info.release_url.is_empty() => UpdateCheckStatus::UpToDate {
                version: info.version,
            },
            Ok(info) => UpdateCheckStatus::UpdateAvailable(info),
            Err(error) => UpdateCheckStatus::Failed(error),
        };
    }

    if !settings.open {
        return None;
    }

    if matches!(settings.status, UpdateCheckStatus::Checking) {
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    let mut download_url = None;
    let mut again = false;
    let mut close = false;
    let frame = ("update_page", 380.0, None);
    let closed = show_page(ctx, palette, &i18n.tr("check_for_updates"), frame, |ui| {
        let mut main = None;
        match &settings.status {
            UpdateCheckStatus::Idle | UpdateCheckStatus::Checking => {
                page_text(ui, palette, &i18n.tr("update_checking"));
            }
            UpdateCheckStatus::UpToDate { version } => {
                let text = format!("{} ({version})", i18n.tr("update_up_to_date"));
                page_text(ui, palette, &text);
            }
            UpdateCheckStatus::UpdateAvailable(info) => {
                let text = format!("{}: {}", i18n.tr("update_available"), info.version);
                page_text(ui, palette, &text);
                main = Some("update_download_now");
            }
            UpdateCheckStatus::Failed(error) => {
                page_text(ui, palette, &i18n.tr("update_check_failed"));
                page_note(ui, palette, error);
                main = Some("update_try_again");
            }
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            close = page_button(ui, palette, &i18n.tr("update_close"), false).clicked();
            let Some(label) = main else {
                return;
            };
            if page_button(ui, palette, &i18n.tr(label), true).clicked() {
                match &settings.status {
                    UpdateCheckStatus::UpdateAvailable(info) => {
                        download_url = Some(info.release_url.clone());
                    }
                    _ => again = true,
                }
            }
        });
    });
    settings.open = !(closed || close);
    if again {
        start_update_check(settings);
    }
    download_url
}
