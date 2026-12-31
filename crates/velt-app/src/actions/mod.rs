//! Domain-partitioned UI action dispatch for `VeltApp`.

mod hunter;
mod memory;
mod navigation;
#[cfg(feature = "plus")]
pub(crate) mod plus;
mod process;
mod services;
mod settings;

use velt_ui::UiAction;
use windows::Win32::Foundation::HWND;

use crate::VeltApp;

pub(crate) use navigation::{confirm_restart_explorer, open_pro_inspector, submit_run_modal};

#[inline(never)]
pub(crate) fn fmt_err(prefix: &str, err: &dyn std::fmt::Display) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(prefix.len() + 32);
    s.push_str(prefix);
    s.push_str(": ");
    let _ = write!(s, "{err}");
    s
}

#[inline(never)]
pub(crate) fn concat_str(a: &str, b: &str, c: &str) -> String {
    let mut s = String::with_capacity(a.len() + b.len() + c.len());
    s.push_str(a);
    s.push_str(b);
    s.push_str(c);
    s
}

#[inline(never)]
pub(crate) fn fmt_u64(prefix: &str, val: u64, suffix: &str) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(prefix.len() + suffix.len() + 12);
    s.push_str(prefix);
    let _ = write!(s, "{val}");
    s.push_str(suffix);
    s
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DispatchFlow {
    Continue,
    ReturnEarly,
}

pub(crate) fn dispatch(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> DispatchFlow {
    // Deliberately exhaustive: adding a UI intent must select one owning
    // domain in every build, not just trip a late debug assertion.
    let handled = match action {
        UiAction::None
        | UiAction::StartWindowSpy
        | UiAction::CloseContextMenu
        | UiAction::OpenUserSessionMenu
        | UiAction::OpenContextSubmenu(..) => return DispatchFlow::Continue,
        UiAction::ToggleMessageDetails
        | UiAction::CopyMessageDetails
        | UiAction::DismissErrorToast
        | UiAction::SelectTab(..)
        | UiAction::SelectMetric(..)
        | UiAction::SelectHeroMetric(..)
        | UiAction::TogglePerfCompact
        | UiAction::SelectNetAdapter(..)
        | UiAction::SelectGpu(..)
        | UiAction::SelectNpu(..)
        | UiAction::SelectDisk(..)
        | UiAction::SetDiskViewSmart(..)
        | UiAction::RefreshDiskSmart
        | UiAction::SetMode(..)
        | UiAction::SetFilter(..)
        | UiAction::ToggleTreeView
        | UiAction::ToggleCategory(..)
        | UiAction::ToggleCpuGrid
        | UiAction::SetCpuGrid(..)
        | UiAction::SelectCpuCore(..)
        | UiAction::DismissAnomalyBanner
        | UiAction::ToggleExpandSession(..)
        | UiAction::ToggleExpandUserGroup(..)
        | UiAction::ZoomHistoryIn
        | UiAction::ZoomHistoryOut
        | UiAction::CycleSort
        | UiAction::SortBy(..)
        | UiAction::TogglePause
        | UiAction::CloseDrawer
        | UiAction::ToggleDrawer
        | UiAction::JumpSettingsSection(..)
        | UiAction::OpenProInspectorPid(..)
        | UiAction::InspectInstance(..)
        | UiAction::OpenDayHistory(..)
        | UiAction::OpenProcessMenu(..)
        | UiAction::CloseWaitChainModal
        | UiAction::ExportCsv(..)
        | UiAction::ToggleColMenu
        | UiAction::ToggleProcCol(..)
        | UiAction::OpenRunModal
        | UiAction::CloseRunModal
        | UiAction::SubmitRunModal
        | UiAction::ToggleRunAsAdmin
        | UiAction::FocusRunInput
        | UiAction::RequestRestartExplorer
        | UiAction::ConfirmRestartExplorer
        | UiAction::CancelRestartExplorer
        | UiAction::FocusSearch
        | UiAction::JumpPerfMetric(..)
        | UiAction::ClearSearch
        | UiAction::OpenPalette
        | UiAction::ClosePalette
        | UiAction::ClearPaletteInput
        | UiAction::ExecutePaletteIdx(..)
        | UiAction::FocusRuleInput
        | UiAction::FocusRuleMemory => navigation::handle(app, hwnd, action),
        #[cfg(feature = "plus")]
        UiAction::SetRunIdentity(..) => navigation::handle(app, hwnd, action),
        UiAction::ToggleLeakFilter
        | UiAction::RevealAnomaly(..)
        | UiAction::MuteAnomaly(..)
        | UiAction::IgnoreAnomalyProgram(..)
        | UiAction::EndSelected
        | UiAction::SelectProcess(..)
        | UiAction::ToggleExpandPid(..)
        | UiAction::SetDrawerTab(..)
        | UiAction::SuspendThread(..)
        | UiAction::ResumeThread(..)
        | UiAction::ToggleSuspendSelected
        | UiAction::OpenSelectedLocation
        | UiAction::EndTreeSelected
        | UiAction::JumpToPpid(..)
        | UiAction::SetPrioritySelected(..)
        | UiAction::SetIoPrioritySelected(..)
        | UiAction::SetMemoryPrioritySelected(..)
        | UiAction::ToggleCoreAffinity(..)
        | UiAction::SetAffinityPreset(..)
        | UiAction::CopyInspectorPath(..)
        | UiAction::CopyWorkingDirectory(..)
        | UiAction::CopyCommandLine
        | UiAction::EndProcessPid(..)
        | UiAction::KillProcessTreePid(..)
        | UiAction::ToggleSuspendPid(..)
        | UiAction::SetProcessPriorityPid(..)
        | UiAction::SetProcessIoPriorityPid(..)
        | UiAction::SetProcessMemoryPriorityPid(..)
        | UiAction::SetProcessAffinityPresetPid(..)
        | UiAction::OpenProcessLocationPid(..)
        | UiAction::CopyProcessPathPid(..)
        | UiAction::CopyProcessCommandLinePid(..)
        | UiAction::CopyProcessSha256Pid(..)
        | UiAction::LookupProcessFileHashPid(..)
        | UiAction::CopyProcessPid(..)
        | UiAction::CopyProcessNamePid(..)
        | UiAction::CopyProcessRowPid(..)
        | UiAction::SetEfficiencyModePid(..)
        | UiAction::NeutralToggleChecked(..)
        | UiAction::NeutralSetAllChecked(..)
        | UiAction::NeutralClearChecked
        | UiAction::NeutralBatchEfficiency
        | UiAction::NeutralBatchEnd
        | UiAction::NeutralToggleColumn(..)
        | UiAction::NeutralClearFilters
        | UiAction::NeutralOpenColumnsMenu
        | UiAction::NeutralBackToLive
        | UiAction::EmptyWorkingSetPid(..)
        | UiAction::WriteMinidumpPid(..)
        | UiAction::AttachDebuggerPid(..)
        | UiAction::AnalyzeWaitChain(..)
        | UiAction::AddProcessRulePid(..)
        | UiAction::ConfirmEndProcess(..)
        | UiAction::ToggleWindowTopmostPid(..)
        | UiAction::CenterWindowPid(..)
        | UiAction::ToggleWatchProcessPid(..) => process::handle(app, hwnd, action),
        #[cfg(feature = "theme-neutral")]
        UiAction::ConfirmNeutralBatchEnd(..) => process::handle(app, hwnd, action),
        UiAction::ToggleLeakDetection
        | UiAction::RestoreLeakIgnored(..)
        | UiAction::RestoreAllLeakIgnored
        | UiAction::FocusCustomAccentInput
        | UiAction::ApplyCustomAccent
        | UiAction::SetThemeDark(..)
        | UiAction::SetThemeFollowSystem
        | UiAction::SetAccentColor(..)
        | UiAction::SetThemeId(..)
        | UiAction::FluentToggleNav
        | UiAction::FluentCloseOverlayNav
        | UiAction::FluentServiceView(..)
        | UiAction::FluentSelectService(..)
        | UiAction::FluentPortsScope(..)
        | UiAction::FluentPortsProto(..)
        | UiAction::FluentSettingsCat(..)
        | UiAction::FluentSettingsHome
        | UiAction::NeutralSettingsCat(..)
        | UiAction::SetRowDensity(..)
        | UiAction::SetFontScalePct(..)
        | UiAction::SetLanguage(..)
        | UiAction::SetSampleInterval(..)
        | UiAction::SetCloseBehavior(..)
        | UiAction::ToggleEscClosesWindow
        | UiAction::RecordMemoryHotkey
        | UiAction::ClearMemoryHotkey
        | UiAction::RecordGlobalHotkey(..)
        | UiAction::ClearGlobalHotkey(..)
        | UiAction::FocusSettingsSearch
        | UiAction::ClearSettingsSearch
        | UiAction::SetFloatingPillSurface(..)
        | UiAction::SetFloatingPillDblClick(..)
        | UiAction::SetPillPreviewDark(..)
        | UiAction::SetTaskbarLayoutMode(..)
        | UiAction::SetTaskbarFontScale(..)
        | UiAction::ToggleTaskbarShowTrayPreview
        | UiAction::ApplyMonitorPreset(..)
        | UiAction::SetCpuAlertThreshold(..)
        | UiAction::SetMemAlertThreshold(..)
        | UiAction::ToggleFullscreenThrottleSampling
        | UiAction::ToggleFullscreenSilenceAlerts
        | UiAction::SetAutostartStrategy(..)
        | UiAction::RetrySettingsSave
        | UiAction::ExportSettingsJson
        | UiAction::ImportSettingsJson
        | UiAction::ResetSettingsDefault
        | UiAction::SetUpdateStrategy(..)
        | UiAction::CloseModalCancel
        | UiAction::CloseModalToggleRemember
        | UiAction::CloseModalMinimizeToTray
        | UiAction::CloseModalExit
        | UiAction::OpenOnboarding
        | UiAction::OnboardingNextStep
        | UiAction::OnboardingPrevStep
        | UiAction::SkipOnboarding
        | UiAction::CompleteOnboarding
        | UiAction::ToggleFloatingPill
        | UiAction::SetFloatingPillStyle(..)
        | UiAction::SetFloatingPillOpacity(..)
        | UiAction::ToggleFloatingPillMetric(..)
        | UiAction::ToggleFloatingPillShowBars
        | UiAction::ToggleFloatingPillLocked
        | UiAction::ToggleFloatingPillSnapEdge
        | UiAction::ToggleFloatingPillAutoHide
        | UiAction::ToggleTaskbarDisplay
        | UiAction::ToggleTaskbarDisplayMetric(..)
        | UiAction::SetTaskbarDisplaySide(..)
        | UiAction::SetTaskbarDisplayMonitor(..)
        | UiAction::ToggleTaskbarDisplayAutoHide
        | UiAction::SetWidgetNetSpeedOrder(..)
        | UiAction::SetWidgetDensity(..)
        | UiAction::ToggleWidgetShowLabels
        | UiAction::ReorderWidgetMetric { .. }
        | UiAction::SetIfeo(_)
        | UiAction::RefreshIfeo
        | UiAction::ToggleCpuUseUtility
        | UiAction::ToggleLaunchAtStartup
        | UiAction::ToggleElevatedAutostart
        | UiAction::RepairElevatedAutostartAccess
        | UiAction::ToggleAlwaysOnTop
        | UiAction::ToggleTrimOnTrayHide
        | UiAction::ToggleHardwareAcceleration
        | UiAction::CycleDefaultTab
        | UiAction::SetTrayIconStyle(..)
        | UiAction::TogglePillClickThrough
        | UiAction::OpenColPicker
        | UiAction::CloseColPicker
        | UiAction::ToggleExtraProcCol(..)
        | UiAction::ResetProcCols
        | UiAction::RequestElevation
        | UiAction::SetDefaultRunAsAdmin(..)
        | UiAction::ToggleRule(..)
        | UiAction::DeleteRule(..)
        | UiAction::AddRule
        | UiAction::CycleRuleAction
        | UiAction::ToggleHoverPauseSort
        | UiAction::SetByteUnit(..)
        | UiAction::ToggleAutoCheckUpdate
        | UiAction::ToggleAutoUpdate
        | UiAction::CheckForUpdates
        | UiAction::InstallUpdate
        | UiAction::OpenReleasePage
        | UiAction::SkipUpdateVersion
        | UiAction::DismissUpdatePopup
        | UiAction::WinMinimize
        | UiAction::WinMaximize
        | UiAction::WinClose => settings::handle(app, hwnd, action),
        UiAction::SetHunterMode(..)
        | UiAction::FocusHunterInput
        | UiAction::RunHunterFileCheck
        | UiAction::ClearHunterFile
        | UiAction::PickHunterFiles
        | UiAction::PickHunterFolder
        | UiAction::RunHunterPortQuery
        | UiAction::SelectQuickPort(..)
        | UiAction::ClearHunterPort
        | UiAction::CopyHunterPortAddress(..)
        | UiAction::LocatePortPid(..)
        | UiAction::KillPortPid(..)
        | UiAction::CopyHunterPortName(..)
        | UiAction::CopyHunterPortRow(..)
        | UiAction::DisconnectHunterTcp(..)
        | UiAction::FlushDnsCache
        | UiAction::SetPortProtoFilter(..)
        | UiAction::SetPortStateFilter(..)
        | UiAction::TogglePortGroupByApp
        | UiAction::TogglePortGroup(..) => hunter::handle(app, hwnd, action),
        UiAction::AddStartupItem
        | UiAction::DeleteStartupItem(..)
        | UiAction::ToggleStartup(..)
        | UiAction::OpenStartupLocation(..)
        | UiAction::CopyStartupCommand(..)
        | UiAction::CopyStartupName(..)
        | UiAction::CopyStartupRow(..)
        | UiAction::DisconnectSession(..)
        | UiAction::RequestLogoffSession(..)
        | UiAction::ConfirmLogoffSession(..)
        | UiAction::ToggleService(..)
        | UiAction::StartService(..)
        | UiAction::RestartService(..)
        | UiAction::SetServiceFilter(..)
        | UiAction::CopyServiceName(..)
        | UiAction::CopyServiceRow(..)
        | UiAction::RequestDeleteService(..)
        | UiAction::ConfirmDeleteService(..)
        | UiAction::RequestDeleteStartup(..)
        | UiAction::ConfirmDeleteStartup(..)
        | UiAction::CancelDeleteConfirm => services::handle(app, hwnd, action),
        UiAction::SetHistoryWindow7d(..)
        | UiAction::TogglePinHistoryPoint
        | UiAction::SetHistoryMetric(..)
        | UiAction::SetHistoryViewMode(..)
        | UiAction::ResetHistoryZoom
        | UiAction::JumpToHistoryRange(..)
        | UiAction::StopWatchProgram(..)
        | UiAction::RemoveWatchProgram(..)
        | UiAction::SelectWatchProgram(..)
        | UiAction::SelectWatchRun(..)
        | UiAction::SelectWatchCompareRun(..)
        | UiAction::SetWatchMetric(..)
        | UiAction::ToggleMemTarget(..)
        | UiAction::ApplyMemPreset(..)
        | UiAction::CleanMemoryCustom
        | UiAction::OpenMemoryCleanerTab
        | UiAction::SetMemoryCleanMode(..)
        | UiAction::CleanSystemMemory
        | UiAction::SetAutoCleanThreshold(..)
        | UiAction::SetAutoCleanInterval(..) => memory::handle(app, hwnd, action),
        #[cfg(feature = "plus")]
        UiAction::PlusSelectSection(..)
        | UiAction::PlusToggleEtw
        | UiAction::PlusRefreshEtw
        | UiAction::PlusToggleEtwFlag(..)
        | UiAction::PlusSelectEtwView(..)
        | UiAction::PlusSelectKernelTab(..)
        | UiAction::PlusResetKernelStats
        | UiAction::PlusPinKernelSample(..)
        | UiAction::PlusToggleKernelEvents
        | UiAction::PlusFocusKernelDriver(..)
        | UiAction::PlusSetKernelLatencyGroup(..)
        | UiAction::PlusSelectKernelDriver(..)
        | UiAction::PlusCloseKernelDriver
        | UiAction::PlusSortKernelDrivers
        | UiAction::PlusClearDriverSearch
        | UiAction::PlusTogglePoolTag(..)
        | UiAction::PlusFocusDriverSearch
        | UiAction::PlusTogglePoolGrowingOnly
        | UiAction::PlusCopyKernelText(..)
        | UiAction::PlusJumpToProcess(..)
        | UiAction::PlusSelectAuditView(..)
        | UiAction::PlusSelectDriverFilter(..)
        | UiAction::PlusRefreshAudit
        | UiAction::PlusRefreshSensors
        | UiAction::PlusToggleAwayEngine
        | UiAction::PlusSetAwayThreshold(..)
        | UiAction::PlusSelectWebhookPreset(..)
        | UiAction::PlusFocusWebhookUrl
        | UiAction::PlusTestWebhook
        | UiAction::PlusSelectRuleKind(..)
        | UiAction::PlusFocusRuleTarget
        | UiAction::PlusSelectPostAction(..)
        | UiAction::PlusAddAlertRule
        | UiAction::PlusToggleAlertRule(..)
        | UiAction::PlusRemoveAlertRule(..)
        | UiAction::PlusForceCloseHandle(..)
        | UiAction::PlusToggleProcessPrivilege(..)
        | UiAction::PlusInstallService
        | UiAction::PlusUninstallService
        | UiAction::PlusInstallPawnIo
        | UiAction::PlusUninstallPawnIo
        | UiAction::PlusArmForceClose(..)
        | UiAction::PlusCancelForceClose
        | UiAction::PlusNotifyWhenDone
        | UiAction::PlusMemoryListCommand(..)
        | UiAction::TogglePlusMemoryAdvanced => plus::handle(app, hwnd, action),
    };
    handled.unwrap_or_else(|| {
        if let Some(ui) = &mut app.ui {
            ui.show_toast(velt_core::i18n::strings().app.action_unhandled_for_page);
        }
        DispatchFlow::ReturnEarly
    })
}
