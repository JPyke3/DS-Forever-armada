use std::borrow::Cow;
use std::path::Path;

use super::menu::{Entry, Value};
use super::*;
use crate::launch::vela::{Blocker, Launch, Mode, Npu};
use crate::launch::{LaunchChoice, LaunchPreferences};
use crate::launcher::{ProtonPicker, Setting};

impl Setting {
    fn title(self) -> &'static str {
        match self {
            Self::FrameLimit => "Frame limit",
            Self::VideoMemory => "Video memory cap",
            Self::LowMemory => "Low-memory graphics",
            Self::Vela => "Vela",
            Self::RenderScale => "3D render scale",
            Self::Region => "Game region",
            Self::Enhancements => "Respec enhancements",
        }
    }

    fn choices(self, launcher: &Launcher) -> Vec<Entry<'static>> {
        let preferences = launcher.launch_preferences;
        let option = |(label, choice)| {
            Entry::new(label, Action::LaunchChoice(choice))
                .current(preferences.is_some_and(|prefs| prefs.selected(choice)))
        };
        let choices: &[_] = match self {
            Self::FrameLimit => &LaunchChoice::FRAME,
            Self::VideoMemory => &LaunchChoice::VIDEO_MEMORY,
            Self::LowMemory => &LaunchChoice::LOW_MEMORY,
            Self::RenderScale => &LaunchChoice::GAME_RESOLUTION,
            Self::Vela => {
                return Mode::ALL
                    .into_iter()
                    .map(|mode| {
                        let mut entry = option((mode.label(), LaunchChoice::Vela(mode)));
                        entry.enabled = preferences.is_some()
                            && (mode == Mode::Off
                                || launcher.vela.as_ref().is_some_and(|vela| {
                                    matches!(vela.next_launch(mode), Launch::Request(..))
                                }));
                        entry
                    })
                    .collect();
            }
            Self::Region => {
                return Region::ALL
                    .into_iter()
                    .map(|region| {
                        Entry::new(region.label(), Action::Region(region))
                            .current(launcher.region == Some(region))
                    })
                    .collect();
            }
            Self::Enhancements => {
                return [("Off", false), ("On", true)]
                    .into_iter()
                    .map(|(label, enabled)| {
                        Entry::new(label, Action::Enhancements(enabled))
                            .current(launcher.enhancements == enabled)
                    })
                    .collect();
            }
        };
        choices.iter().copied().map(option).collect()
    }
}

fn proton_name(directory: &Path) -> Cow<'_, str> {
    directory
        .file_name()
        .unwrap_or(directory.as_os_str())
        .to_string_lossy()
}

pub(super) fn rows<'a>(launcher: &Launcher, page: &'a SettingsPage) -> Vec<Entry<'a>> {
    let picker = |setting: Setting| {
        let mut entry = Entry::new(setting.title(), Action::Pick(setting));
        if let Some(saved) = setting
            .choices(launcher)
            .into_iter()
            .find(|choice| matches!(choice.value, Value::Current))
        {
            entry.value = Value::Text(saved.label);
        }
        entry
    };
    match page {
        SettingsPage::Root(proton) => {
            let mut version = Entry::new(PROTON_VERSION, Action::ProtonVersion);
            version.value = Value::Text(
                proton
                    .as_deref()
                    .map_or_else(|| tr("Automatic").into(), proton_name),
            );
            vec![
                Entry::new("Graphics", Action::Graphics),
                version,
                match launcher.displays.enhancement_slot() {
                    EnhancementSlot::Single => Entry::new("Experimental", Action::Experimental),
                    EnhancementSlot::Dual => picker(Setting::Enhancements),
                },
                picker(Setting::Region),
            ]
        }
        SettingsPage::Graphics => {
            let mut rows = vec![picker(Setting::Vela)];
            if launcher.launch_preferences.is_some() {
                rows.extend([
                    picker(Setting::RenderScale),
                    picker(Setting::FrameLimit),
                    picker(Setting::VideoMemory),
                    picker(Setting::LowMemory),
                    Entry::new(
                        LaunchChoice::RECOMMENDED_LABEL,
                        Action::LaunchChoice(LaunchChoice::RecommendedGraphics),
                    ),
                ]);
            }
            rows
        }
        SettingsPage::Experimental => vec![picker(Setting::Enhancements)],
        SettingsPage::Picker(setting) => setting.choices(launcher),
        SettingsPage::Proton(picker) => {
            let mut rows = vec![
                Entry::new("Automatic", Action::ProtonChoice(None)).current(picker.saved.is_none()),
            ];
            for (index, path) in picker.directories().iter().enumerate() {
                rows.push(
                    Entry {
                        label: proton_name(path),
                        action: Action::ProtonChoice(Some(index)),
                        value: Value::None,
                        enabled: true,
                    }
                    .current(picker.saved.as_ref() == Some(path)),
                );
            }
            rows
        }
    }
}

pub(in crate::launcher) fn preferred(launcher: &Launcher, page: &SettingsPage) -> Option<Action> {
    let rows = rows(launcher, page);
    rows.iter()
        .filter(|entry| entry.enabled)
        .min_by_key(|entry| !matches!(entry.value, Value::Current))
        .map(|entry| entry.action)
}

pub(super) fn title(page: &SettingsPage) -> Option<&'static str> {
    match page {
        SettingsPage::Root(_) => None,
        SettingsPage::Graphics => Some("Graphics"),
        SettingsPage::Experimental => Some("Experimental"),
        SettingsPage::Picker(setting) => Some(setting.title()),
        SettingsPage::Proton(_) => Some(PROTON_VERSION),
    }
}

pub(super) fn help(launcher: &Launcher, page: &SettingsPage) -> String {
    if let Some(error) = &launcher.settings_error {
        return error.clone();
    }
    let help = contextual_help(launcher, page);
    if matches!(page, SettingsPage::Graphics)
        && launcher.focused_action() != Some(Action::Pick(Setting::FrameLimit))
        && let Some(note) = launcher
            .launch_preferences
            .and_then(LaunchPreferences::frame_limit_note)
    {
        return format!("{help}\n{}", tr(note));
    }
    help
}

fn contextual_help(launcher: &Launcher, page: &SettingsPage) -> String {
    let focus = launcher.focused_action();
    if let SettingsPage::Proton(picker) = page {
        let help = proton_help(picker);
        if focus == Some(Action::ProtonChoice(None)) {
            return format!("{}\n{help}", tr("Automatic (Armada default)"));
        }
        return help;
    }
    if matches!(page, SettingsPage::Graphics) && launcher.launch_preferences.is_none() {
        return tr("Set up this game in the Respec launcher first.").into();
    }
    if let SettingsPage::Picker(Setting::Vela) = page {
        return vela_help(launcher);
    }
    let setting = match (page, focus) {
        (_, Some(Action::Graphics)) => {
            return tr("Set frame rate, video memory and graphics options.").into();
        }
        (_, Some(Action::ProtonVersion)) => {
            return tr("Choose a Proton version for this client.").into();
        }
        (_, Some(Action::Experimental)) => {
            return tr("Try the companion and add-ons on one screen.").into();
        }
        (_, Some(Action::Enhancements(false))) => {
            return tr("Play without the companion or Respec add-ons.").into();
        }
        (_, Some(Action::Enhancements(true))) => {
            return tr("Play with the companion and Respec add-ons.").into();
        }
        (_, Some(Action::LaunchChoice(LaunchChoice::RecommendedGraphics))) => {
            return tr(LaunchChoice::RECOMMENDED_SUMMARY).into();
        }
        (_, Some(Action::Pick(setting))) => setting,
        (SettingsPage::Picker(setting), _) => *setting,
        _ => unreachable!("Settings rows have contextual help"),
    };
    tr(match setting {
        Setting::Region => "Choose the region for this client.",
        Setting::Enhancements => "Use the companion and Respec add-ons.",
        Setting::FrameLimit => launcher.launch_preferences
            .and_then(LaunchPreferences::frame_limit_note)
            .unwrap_or("Limit frames per second the next time you play."),
        Setting::VideoMemory => "Limit the video memory available to WoW on the next launch.",
        Setting::LowMemory => "Reduce graphics memory use the next time you play.",
        Setting::RenderScale => "At 1080p, 67% renders the world at 720p and 50% at 540p. The UI stays at full resolution. Applies at launch. Smart Graphics may adjust the scale in-game.",
        Setting::Vela => match &launcher.vela {
            None => "Checking Vela availability…",
            Some(vela) => match vela.next_launch(Mode::Enhance) {
                Launch::Request(..) if vela.npu == Npu::Ready => "NPU ready",
                Launch::Request(..) => "NPU unavailable",
                Launch::Unavailable(Blocker::External) => "Managed externally",
                Launch::Unavailable(Blocker::LoaderOverride) => "Custom Vulkan paths",
                _ => "Vela unavailable",
            },
        },
    }).into()
}

fn proton_help(picker: &ProtonPicker) -> String {
    let installed = match &picker.installed {
        Ok(installed) => installed,
        Err(error) => return error.clone(),
    };
    let mut help = match installed.effective_directory(picker.saved.as_deref()) {
        Ok(directory) => tr_format(
            "The next launch uses {version}.",
            &[("version", &proton_name(directory))],
        ),
        Err(error) => error,
    };
    if installed.has_override() {
        help.push(' ');
        help.push_str(tr("DSF_PROTON takes precedence over this setting."));
    }
    help
}

fn vela_help(launcher: &Launcher) -> String {
    let Some(vela) = &launcher.vela else {
        return tr("Checking Vela availability…").into();
    };
    let mode = launcher.launch_preferences.unwrap_or_default().vela;
    let next = match vela.next_launch(mode) {
        Launch::Off => "Vela off",
        Launch::Request(Mode::Enhance, _) => "Try Enhance · Experimental",
        Launch::Request(Mode::Cunny, _) => "Try CuNNy · Experimental",
        Launch::Request(Mode::Off, _) => unreachable!(),
        Launch::Unavailable(Blocker::External) => "Use external Vela settings",
        Launch::Unavailable(Blocker::LoaderOverride) => "Keep custom Vulkan layer paths",
        Launch::Unavailable(Blocker::LayerMissing | Blocker::NpuUnavailable) => {
            "Vela off · Saved mode unavailable"
        }
    };
    let installed = match (vela.version.as_deref(), vela.npu) {
        (_, Npu::LayerMissing) => tr("Vela Vulkan layer unavailable").to_owned(),
        (Some(version), _) => tr_format(
            "Vela {version} installed · Top screen only",
            &[("version", &version)],
        ),
        _ => tr("Vela installed · Top screen only").to_owned(),
    };
    let reason = match vela.npu {
        Npu::LayerMissing => "Install the Vela plugin to use Enhance or CuNNy.",
        Npu::UnsupportedChip => {
            "Vela does not support this chip for NPU processing. CuNNy and frame generation are unavailable."
        }
        Npu::ServiceFailed => {
            "The NPU service failed to start. Check the service in Vela. CuNNy and frame generation are unavailable."
        }
        Npu::CuNNyUnavailable => "The CuNNy model is unavailable. Check the NPU service in Vela.",
        Npu::Ready => {
            "CuNNy uses the NPU. It can change how WoW renders. Frame generation is controlled in Vela."
        }
    };
    let mut lines = vec![format!("{} · {}", tr("Next launch"), tr(next)), installed];
    if matches!(
        vela.next_launch(Mode::Enhance),
        Launch::Unavailable(Blocker::LoaderOverride)
    ) {
        lines.push(tr("Custom Vulkan paths prevent Respec from adding the Vela layer.").into());
    }
    if launcher.focused_action() == Some(Action::LaunchChoice(LaunchChoice::Vela(Mode::Enhance))) {
        lines.push(
            tr("Experimental. Enhance smooths edges without the NPU. It can reduce FPS.").into(),
        );
    }
    lines.push(tr(reason).into());
    lines.join("\n")
}
