//! Lightweight bilingual (zh-CN / en-US) i18n module for `velt-setup`.
//!
//! Automatically follows the Windows user UI language via `GetUserDefaultUILanguage`.

use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows_core::{PCWSTR, w};

const PRIMARY_LANG_CHINESE: u16 = 0x04;
const UNINITIALIZED: u8 = 0xFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum SetupLang {
    ZhCn = 0,
    EnUs = 1,
}

impl SetupLang {
    pub(crate) const fn from_lang_id(lang_id: u16) -> Self {
        if (lang_id & 0x03FF) == PRIMARY_LANG_CHINESE {
            Self::ZhCn
        } else {
            Self::EnUs
        }
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::EnUs,
            _ => Self::ZhCn,
        }
    }
}

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(UNINITIALIZED);

fn detect_system_lang() -> SetupLang {
    // SAFETY: GetUserDefaultUILanguage takes no pointers and returns the user UI LANGID.
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    SetupLang::from_lang_id(lang_id)
}

#[inline]
pub(crate) fn current_lang() -> SetupLang {
    let raw = ACTIVE_LANG.load(Ordering::Relaxed);
    if raw != UNINITIALIZED {
        return SetupLang::from_u8(raw);
    }
    let detected = detect_system_lang();
    let _ = ACTIVE_LANG.compare_exchange(
        UNINITIALIZED,
        detected as u8,
        Ordering::Relaxed,
        Ordering::Relaxed,
    );
    SetupLang::from_u8(ACTIVE_LANG.load(Ordering::Relaxed))
}

#[cfg(test)]
pub(crate) fn set_lang_for_test(lang: SetupLang) -> u8 {
    ACTIVE_LANG.swap(lang as u8, Ordering::Relaxed)
}

#[cfg(test)]
pub(crate) fn restore_lang_for_test(prev: u8) {
    ACTIVE_LANG.store(prev, Ordering::Relaxed);
}

#[inline]
pub(crate) fn dwrite_locale_wide() -> PCWSTR {
    match current_lang() {
        SetupLang::ZhCn => w!("zh-CN"),
        SetupLang::EnUs => w!("en-US"),
    }
}

#[inline]
pub(crate) fn window_title_wide(is_uninstall: bool) -> PCWSTR {
    match (current_lang(), is_uninstall) {
        (SetupLang::ZhCn, true) => w!("Velt 卸载程序"),
        (SetupLang::ZhCn, false) => w!("Velt 安装程序"),
        (SetupLang::EnUs, true) => w!("Velt Uninstaller"),
        (SetupLang::EnUs, false) => w!("Velt Setup"),
    }
}

#[inline]
pub(crate) fn browse_dialog_title_wide() -> PCWSTR {
    match current_lang() {
        SetupLang::ZhCn => w!("选择 Velt 安装目录"),
        SetupLang::EnUs => w!("Select Velt Installation Folder"),
    }
}

#[inline]
pub(crate) fn strings() -> &'static Strings {
    match current_lang() {
        SetupLang::ZhCn => &ZH_CN,
        SetupLang::EnUs => &EN_US,
    }
}

pub(crate) struct CoreStrings {
    pub(crate) autostart_stage_validate_path: &'static str,
    pub(crate) autostart_stage_read_user: &'static str,
    pub(crate) autostart_stage_connect_service: &'static str,
    pub(crate) autostart_stage_read_task: &'static str,
    pub(crate) autostart_stage_resolve_account: &'static str,
    pub(crate) autostart_stage_read_config: &'static str,
    pub(crate) autostart_stage_save_config: &'static str,
    pub(crate) autostart_stage_repair_security: &'static str,
    pub(crate) autostart_stage_remove_task: &'static str,
    pub(crate) autostart_error_suffix: &'static str,
    pub(crate) file_ops_reparse_unsupported: &'static str,
    pub(crate) file_ops_missing_target_dir: &'static str,
}

pub(crate) struct Strings {
    pub(crate) core: CoreStrings,

    // config.rs
    pub(crate) cli_dup_uninstall: &'static str,
    pub(crate) cli_dup_dir: &'static str,
    pub(crate) cli_missing_dir: &'static str,
    pub(crate) cli_unknown_arg: &'static str,
    pub(crate) cli_invalid_dir: &'static str,

    // payload.rs & payload_codec.rs
    pub(crate) payload_missing_velt: &'static str,
    pub(crate) payload_empty: &'static str,
    pub(crate) payload_lzms_init_failed: &'static str,
    pub(crate) payload_decompress_failed_prefix: &'static str,
    pub(crate) payload_decompress_failed_mid: &'static str,
    pub(crate) payload_decompress_failed_suffix: &'static str,

    // retry.rs
    pub(crate) retry_incompatible: &'static str,
    pub(crate) retry_invalid: &'static str,
    pub(crate) retry_file_too_large: &'static str,
    pub(crate) retry_digest_failed_prefix: &'static str,
    pub(crate) retry_io_failed_prefix: &'static str,
    pub(crate) retry_prev_removal_verified: &'static str,
    pub(crate) retry_close_failed_prefix: &'static str,

    // maintenance.rs
    pub(crate) maint_other_install_prefix: &'static str,
    pub(crate) maint_other_install_suffix: &'static str,
    pub(crate) maint_unverified_dir: &'static str,
    pub(crate) maint_velt_running: &'static str,
    pub(crate) maint_old_binding_remains: &'static str,
    pub(crate) maint_config_not_dir: &'static str,
    pub(crate) maint_not_regular_file_suffix: &'static str,
    pub(crate) maint_clean_incomplete_prefix: &'static str,
    pub(crate) maint_clean_incomplete_mid: &'static str,
    pub(crate) maint_backup_failed_prefix: &'static str,
    pub(crate) maint_file_changed_prefix: &'static str,
    pub(crate) maint_save_failed_prefix: &'static str,
    pub(crate) maint_save_failed_sep: &'static str,
    pub(crate) maint_reg_uncertain_prefix: &'static str,
    pub(crate) maint_rollback_failed_mid: &'static str,
    pub(crate) maint_unfinished_record: &'static str,
    pub(crate) maint_error_joiner: &'static str,
    pub(crate) maint_target_changed_prefix: &'static str,
    pub(crate) maint_uninstaller_changed: &'static str,
    pub(crate) maint_app_still_present_prefix: &'static str,

    // ops.rs
    pub(crate) ops_reg_open_prefix: &'static str,
    pub(crate) ops_reg_read_startup_failed: &'static str,
    pub(crate) ops_reg_unrecognized_setting: &'static str,
    pub(crate) ops_reg_write_prefix: &'static str,
    pub(crate) ops_reg_write_mid: &'static str,
    pub(crate) ops_reg_delete_prefix: &'static str,
    pub(crate) ops_reg_delete_mid: &'static str,
    pub(crate) ops_reg_missing_field_prefix: &'static str,
    pub(crate) ops_reg_missing_field_suffix: &'static str,
    pub(crate) ops_reg_uninstall_mismatch: &'static str,
    pub(crate) ops_account_mismatch: &'static str,
    pub(crate) ops_shortcut_dir_failed: &'static str,
    pub(crate) ops_shortcut_com_failed: &'static str,
    pub(crate) ops_shortcut_path_failed: &'static str,
    pub(crate) ops_shortcut_workdir_failed: &'static str,
    pub(crate) ops_shortcut_desc_failed: &'static str,
    pub(crate) ops_shortcut_icon_failed: &'static str,
    pub(crate) ops_shortcut_persist_failed: &'static str,
    pub(crate) ops_shortcut_save_prefix: &'static str,
    pub(crate) ops_shortcut_save_mid: &'static str,
    pub(crate) ops_cannot_confirm_exit: &'static str,
    pub(crate) ops_exe_in_use_prefix: &'static str,
    pub(crate) ops_elevated_autostart_conflict: &'static str,
    pub(crate) ops_other_autostart_active: &'static str,
    pub(crate) ops_missing_install_dir: &'static str,
    pub(crate) ops_ifeo_other_owner: &'static str,
    pub(crate) ops_shortcut_verify_prefix: &'static str,
    pub(crate) ops_shortcut_verify_sep: &'static str,
    pub(crate) ops_shortcut_user_dir_missing: &'static str,
    pub(crate) ops_shortcut_other_kept_prefix: &'static str,
    pub(crate) ops_shortcut_desc_text: &'static str,
    pub(crate) ops_shortcut_verify_dir_missing: &'static str,
    pub(crate) ops_shortcut_clean_prefix: &'static str,
    pub(crate) ops_shortcut_clean_mid: &'static str,
    pub(crate) ops_dir_unavailable: &'static str,
    pub(crate) ops_dir_invalid: &'static str,
    pub(crate) ops_use_standalone_installer: &'static str,
    pub(crate) ops_read_installer_failed_prefix: &'static str,
    pub(crate) ops_prog_prepare_dir: &'static str,
    pub(crate) ops_prog_save_binaries: &'static str,
    pub(crate) ops_reg_changed_not_started: &'static str,
    pub(crate) ops_reg_location_mismatch: &'static str,
    pub(crate) ops_restore_settings_failed_mid: &'static str,
    pub(crate) ops_prog_apply_options: &'static str,
    pub(crate) ops_opt_desktop_shortcut: &'static str,
    pub(crate) ops_opt_start_menu: &'static str,
    pub(crate) ops_opt_autostart: &'static str,
    pub(crate) ops_opt_taskmgr: &'static str,
    pub(crate) ops_installed_partial_prefix: &'static str,
    pub(crate) ops_prog_install_done: &'static str,
    pub(crate) ops_uninstall_dir_invalid: &'static str,
    pub(crate) ops_uninstaller_dir_mismatch: &'static str,
    pub(crate) ops_verify_uninstaller_failed_prefix: &'static str,
    pub(crate) ops_appdata_unavailable: &'static str,
    pub(crate) ops_prog_verify_bindings: &'static str,
    pub(crate) ops_prog_remove_user_items: &'static str,
    pub(crate) ops_verify_autostart_failed_prefix: &'static str,
    pub(crate) ops_prog_remove_files: &'static str,
    pub(crate) ops_binding_changed_kept: &'static str,
    pub(crate) ops_helper_remains_prefix: &'static str,
    pub(crate) ops_helper_remains_sep: &'static str,
    pub(crate) ops_prog_uninstall_done: &'static str,
    pub(crate) ops_helper_path_mismatch: &'static str,
    pub(crate) ops_schedule_cleanup_failed_prefix: &'static str,
    pub(crate) ops_launch_missing_exe: &'static str,
    pub(crate) ops_launch_failed_prefix: &'static str,
    pub(crate) ops_launch_failed_suffix: &'static str,

    // ui.rs
    pub(crate) ui_current_user_fallback: &'static str,
    pub(crate) ui_checking_location_account: &'static str,
    pub(crate) ui_progress_monitor_failed: &'static str,
    pub(crate) ui_worker_aborted: &'static str,
    pub(crate) ui_worker_spawn_failed_prefix: &'static str,
    pub(crate) ui_installing_heading: &'static str,
    pub(crate) ui_uninstalling_heading: &'static str,
    pub(crate) ui_titlebar_uninstall_prefix: &'static str,
    pub(crate) ui_titlebar_install_prefix: &'static str,
    pub(crate) ui_machine_install_prefix: &'static str,
    pub(crate) ui_machine_install_suffix: &'static str,
    pub(crate) ui_install_location: &'static str,
    pub(crate) ui_browse: &'static str,
    pub(crate) ui_install_options: &'static str,
    pub(crate) ui_opt_desktop: &'static str,
    pub(crate) ui_opt_start_menu_full: &'static str,
    pub(crate) ui_opt_autostart_existing: &'static str,
    pub(crate) ui_opt_autostart_fresh: &'static str,
    pub(crate) ui_opt_replace_taskmgr: &'static str,
    pub(crate) ui_invalid_dir_hint: &'static str,
    pub(crate) ui_btn_uninstall: &'static str,
    pub(crate) ui_btn_overwrite_update: &'static str,
    pub(crate) ui_btn_install_now: &'static str,
    pub(crate) ui_tagline: &'static str,
    pub(crate) ui_install_needs_confirm: &'static str,
    pub(crate) ui_install_complete: &'static str,
    pub(crate) ui_installed_to_mid: &'static str,
    pub(crate) ui_launch_now: &'static str,
    pub(crate) ui_btn_done: &'static str,
    pub(crate) ui_uninstall_heading_prefix: &'static str,
    pub(crate) ui_install_dir_prefix: &'static str,
    pub(crate) ui_uninstall_scope_prefix: &'static str,
    pub(crate) ui_uninstall_scope_suffix: &'static str,
    pub(crate) ui_clean_user_data: &'static str,
    pub(crate) ui_btn_cancel: &'static str,
    pub(crate) ui_btn_start_uninstall: &'static str,
    pub(crate) ui_uninstall_needs_confirm: &'static str,
    pub(crate) ui_uninstall_complete: &'static str,
    pub(crate) ui_uninstall_done_desc: &'static str,
}

static ZH_CN: Strings = Strings {
    core: CoreStrings {
        autostart_stage_validate_path: "校验高权限自启程序路径",
        autostart_stage_read_user: "读取高权限自启当前用户",
        autostart_stage_connect_service: "连接任务计划服务",
        autostart_stage_read_task: "读取高权限自启计划任务",
        autostart_stage_resolve_account: "解析当前用户账户",
        autostart_stage_read_config: "读取高权限自启配置",
        autostart_stage_save_config: "保存高权限自启配置",
        autostart_stage_repair_security: "修复高权限自启访问权限",
        autostart_stage_remove_task: "删除高权限自启计划任务",
        autostart_error_suffix: "失败",
        file_ops_reparse_unsupported: "不支持操作符号链接或重解析点目录",
        file_ops_missing_target_dir: "缺少目标目录",
    },

    cli_dup_uninstall: "请勿重复指定卸载参数",
    cli_dup_dir: "请勿重复指定目录",
    cli_missing_dir: "请提供安装目录的完整路径",
    cli_unknown_arg: "未知参数。使用 --uninstall 或 --install-dir <绝对目录>。",
    cli_invalid_dir: "请选择有效的绝对目录，路径不能包含引号或换行",

    payload_missing_velt: "安装包未内嵌 velt.exe，请先构建 Release 版主程序",
    payload_empty: "内嵌程序负载为空",
    payload_lzms_init_failed: "初始化 Windows LZMS 解压器失败",
    payload_decompress_failed_prefix: "解压程序负载失败（期望 ",
    payload_decompress_failed_mid: " 字节，实际 ",
    payload_decompress_failed_suffix: " 字节）",

    retry_incompatible: "检测到未完成的维护。安装位置、版本或文件不一致，未继续；请使用同一安装包及原目录重试，或先人工核对。",
    retry_invalid: "维护记录不完整或无法核对；保留原记录和文件，请先人工核对。",
    retry_file_too_large: "维护文件超过可核验上限。",
    retry_digest_failed_prefix: "无法核对文件摘要：",
    retry_io_failed_prefix: "维护记录不可用或另一个维护任务正在运行：",
    retry_prev_removal_verified: "前次移除已核对完毕。请重新开始安装。",
    retry_close_failed_prefix: "维护已执行，无法关闭本次记录，请先核对：",

    maint_other_install_prefix: "此电脑已登记另一处 Velt：",
    maint_other_install_suffix: "。请先维护原位置。",
    maint_unverified_dir: "未能确认此目录属于已登记的 Velt，已保留文件。请核对安装位置后重试。",
    maint_velt_running: "Velt 仍在运行。请从主窗口或托盘选择“退出”，等设置保存后再重试；安装程序不会强制结束进程。",
    maint_old_binding_remains: "旧绑定仍在，已保留程序和卸载入口。",
    maint_config_not_dir: "Velt 配置位置不是目录，未清理。",
    maint_not_regular_file_suffix: " 不是普通文件，未清理。",
    maint_clean_incomplete_prefix: "清理未完成（",
    maint_clean_incomplete_mid: "）：",
    maint_backup_failed_prefix: "无法备份原程序：",
    maint_file_changed_prefix: "文件在维护期间发生变化，已保留：",
    maint_save_failed_prefix: "无法保存 ",
    maint_save_failed_sep: "：",
    maint_reg_uncertain_prefix: "登记未能完整核验，已保留两份程序及维护记录。请用原安装包和目录重试；若登记缺失关键字段请先人工核对：",
    maint_rollback_failed_mid: " 回退失败：",
    maint_unfinished_record: "保留了未完成的维护记录。请使用同一安装包和目录重试。",
    maint_error_joiner: "；",
    maint_target_changed_prefix: "维护目标已经改变，保留现有文件及登记：",
    maint_uninstaller_changed: "卸载器已经变化，保留现有程序和登记。",
    maint_app_still_present_prefix: "主程序仍在，保留卸载入口供重试：",

    ops_reg_open_prefix: "无法打开注册表项 ",
    ops_reg_read_startup_failed: "读取启动设置失败，请重试",
    ops_reg_unrecognized_setting: "已有设置无法识别，未作更改",
    ops_reg_write_prefix: "写入注册表值 ",
    ops_reg_write_mid: " 失败: ",
    ops_reg_delete_prefix: "删除注册表项 ",
    ops_reg_delete_mid: " 失败: ",
    ops_reg_missing_field_prefix: "安装登记缺少 ",
    ops_reg_missing_field_suffix: "，请先修复登记。",
    ops_reg_uninstall_mismatch: "共享卸载记录与 Velt 安装位置不一致，未作更改。",
    ops_account_mismatch: "无法确认安装账户与桌面用户一致；请使用同一账户维护。",
    ops_shortcut_dir_failed: "创建快捷方式目录失败: ",
    ops_shortcut_com_failed: "创建 ShellLink COM 对象失败: ",
    ops_shortcut_path_failed: "设置快捷方式路径失败: ",
    ops_shortcut_workdir_failed: "设置快捷方式工作目录失败: ",
    ops_shortcut_desc_failed: "设置快捷方式描述失败: ",
    ops_shortcut_icon_failed: "设置快捷方式图标失败: ",
    ops_shortcut_persist_failed: "获取 IPersistFile 接口失败: ",
    ops_shortcut_save_prefix: "保存快捷方式 ",
    ops_shortcut_save_mid: " 失败: ",
    ops_cannot_confirm_exit: "无法确认程序已退出，请稍后重试。",
    ops_exe_in_use_prefix: "主程序仍在使用或不可读；请退出 Velt 后重试：",
    ops_elevated_autostart_conflict: "高权限自启存在冲突，请在原安装位置修复或关闭后重试",
    ops_other_autostart_active: "另一位置的 Velt 正在使用自启动设置，请先在那里关闭",
    ops_missing_install_dir: "缺少安装目录",
    ops_ifeo_other_owner: "任务管理器已由其他程序接管，请先关闭原设置",
    ops_shortcut_verify_prefix: "无法核对快捷方式 ",
    ops_shortcut_verify_sep: "：",
    ops_shortcut_user_dir_missing: "无法获取当前用户快捷方式目录",
    ops_shortcut_other_kept_prefix: "已保留其他位置的快捷方式：",
    ops_shortcut_desc_text: "Velt 任务管理器",
    ops_shortcut_verify_dir_missing: "无法核对当前用户的快捷方式目录",
    ops_shortcut_clean_prefix: "清理快捷方式失败（",
    ops_shortcut_clean_mid: "）：",
    ops_dir_unavailable: "安装目录不可用",
    ops_dir_invalid: "安装目录无效",
    ops_use_standalone_installer: "请使用独立的 Velt 安装程序进行修复。",
    ops_read_installer_failed_prefix: "读取安装程序失败：",
    ops_prog_prepare_dir: "已确认程序退出，正在准备安装目录…",
    ops_prog_save_binaries: "正在保存程序和维护入口…",
    ops_reg_changed_not_started: "安装登记已变化，未覆盖，请重试。",
    ops_reg_location_mismatch: "登记写入后位置不匹配。",
    ops_restore_settings_failed_mid: "；恢复原设置失败：",
    ops_prog_apply_options: "程序已登记，正在应用用户选项…",
    ops_opt_desktop_shortcut: "桌面快捷方式",
    ops_opt_start_menu: "开始菜单",
    ops_opt_autostart: "自启动",
    ops_opt_taskmgr: "任务管理器",
    ops_installed_partial_prefix: "已安装，部分选项未完成；可重试。",
    ops_prog_install_done: "安装完成",
    ops_uninstall_dir_invalid: "卸载目录无效，请选择 Velt 的安装目录",
    ops_uninstaller_dir_mismatch: "卸载程序与所选目录不一致，请使用原安装位置的卸载入口。",
    ops_verify_uninstaller_failed_prefix: "无法验证卸载程序：",
    ops_appdata_unavailable: "无法确认当前账户的配置目录，未卸载。",
    ops_prog_verify_bindings: "已确认退出，正在核对任务管理器绑定…",
    ops_prog_remove_user_items: "正在移除本安装的用户设置和快捷方式…",
    ops_verify_autostart_failed_prefix: "无法核对自启动：",
    ops_prog_remove_files: "正在移除程序文件…",
    ops_binding_changed_kept: "绑定已变化，为避免系统入口失效，已保留程序和卸载入口。",
    ops_helper_remains_prefix: "主程序已移除，卸载器仍在 ",
    ops_helper_remains_sep: "：",
    ops_prog_uninstall_done: "卸载完成",
    ops_helper_path_mismatch: "已移除主程序，卸载器路径不匹配，未安排清理。",
    ops_schedule_cleanup_failed_prefix: "主程序已移除，但无法安排重启清理卸载器：",
    ops_launch_missing_exe: "安装目录不存在可启动的主程序。",
    ops_launch_failed_prefix: "安装已完成，但启动失败（",
    ops_launch_failed_suffix: "）。请手动启动。",

    ui_current_user_fallback: "当前用户",
    ui_checking_location_account: "正在检查安装位置与账户…",
    ui_progress_monitor_failed: "无法启动进度监控，尚未开始操作。",
    ui_worker_aborted: "维护线程异常退出，请检查安装状态。",
    ui_worker_spawn_failed_prefix: "无法启动维护线程：",
    ui_installing_heading: "正在安装 Velt...",
    ui_uninstalling_heading: "正在卸载 Velt...",
    ui_titlebar_uninstall_prefix: "Velt 卸载程序 v",
    ui_titlebar_install_prefix: "Velt 安装程序 v",
    ui_machine_install_prefix: "全机安装 · 账户 ",
    ui_machine_install_suffix: " · 请先退出 Velt",
    ui_install_location: "安装位置",
    ui_browse: "浏览...",
    ui_install_options: "安装选项",
    ui_opt_desktop: "创建桌面快捷方式",
    ui_opt_start_menu_full: "创建开始菜单快捷方式",
    ui_opt_autostart_existing: "启用自启（不选保留原设置）",
    ui_opt_autostart_fresh: "开机自动启动",
    ui_opt_replace_taskmgr: "全机默认任务管理器（不选保留）",
    ui_invalid_dir_hint: "请填写有效的绝对目录。不会自动改用默认位置。",
    ui_btn_uninstall: "卸载",
    ui_btn_overwrite_update: "覆盖更新",
    ui_btn_install_now: "立即安装",
    ui_tagline: "轻量级 Windows 任务管理器",
    ui_install_needs_confirm: "安装结果需要确认",
    ui_install_complete: "安装完成",
    ui_installed_to_mid: " 已成功安装到 ",
    ui_launch_now: "立即启动 Velt",
    ui_btn_done: "完成",
    ui_uninstall_heading_prefix: "卸载 Velt v",
    ui_install_dir_prefix: "安装位置：",
    ui_uninstall_scope_prefix: "全机程序及本安装绑定；仅处理 ",
    ui_uninstall_scope_suffix: " 的自启及快捷方式。请先退出 Velt。",
    ui_clean_user_data: "清理 %APPDATA%\\Velt 的设置、历史、规则和关注（保留 Pulse）",
    ui_btn_cancel: "取消",
    ui_btn_start_uninstall: "开始卸载",
    ui_uninstall_needs_confirm: "卸载结果需要确认",
    ui_uninstall_complete: "卸载完成",
    ui_uninstall_done_desc: "已移除主程序。运行中的卸载器重启后清理，其他文件保留。",
};

static EN_US: Strings = Strings {
    core: CoreStrings {
        autostart_stage_validate_path: "Validate elevated startup path",
        autostart_stage_read_user: "Read current account",
        autostart_stage_connect_service: "Connect to Task Scheduler",
        autostart_stage_read_task: "Read elevated startup task",
        autostart_stage_resolve_account: "Resolve current user account",
        autostart_stage_read_config: "Read elevated startup settings",
        autostart_stage_save_config: "Save elevated startup settings",
        autostart_stage_repair_security: "Repair startup task permissions",
        autostart_stage_remove_task: "Remove elevated startup task",
        autostart_error_suffix: " failed",
        file_ops_reparse_unsupported: "Symbolic links and reparse point directories are not supported",
        file_ops_missing_target_dir: "Missing target directory",
    },

    cli_dup_uninstall: "Duplicate uninstall argument specified",
    cli_dup_dir: "Duplicate installation directory specified",
    cli_missing_dir: "Please provide a full installation directory path",
    cli_unknown_arg: "Unknown argument. Use --uninstall or --install-dir <absolute path>.",
    cli_invalid_dir: "Choose a valid absolute directory without quotes or line breaks",

    payload_missing_velt: "Installer package does not contain velt.exe. Build the Release binary first.",
    payload_empty: "Embedded application payload is empty",
    payload_lzms_init_failed: "Failed to initialize Windows LZMS decompressor",
    payload_decompress_failed_prefix: "Failed to decompress payload (expected ",
    payload_decompress_failed_mid: " bytes, got ",
    payload_decompress_failed_suffix: " bytes)",

    retry_incompatible: "An unfinished maintenance operation was found, but the install path, version, or files do not match. Retry with the same installer and folder, or inspect manually.",
    retry_invalid: "Maintenance record is incomplete or unreadable. Existing records and files were kept; inspect manually.",
    retry_file_too_large: "Maintenance file exceeds the verifiable size limit.",
    retry_digest_failed_prefix: "Unable to verify file digest: ",
    retry_io_failed_prefix: "Maintenance record is unavailable or another maintenance task is running: ",
    retry_prev_removal_verified: "Previous removal verified. Start installation again.",
    retry_close_failed_prefix: "Maintenance completed, but the record could not be closed. Inspect manually: ",

    maint_other_install_prefix: "Another Velt installation is registered at: ",
    maint_other_install_suffix: ". Maintain that location first.",
    maint_unverified_dir: "Could not verify that this folder belongs to a registered Velt installation. Files were kept; check the path and retry.",
    maint_velt_running: "Velt is still running. Choose Exit from the main window or tray icon, wait for settings to save, then retry. Setup will not force-close it.",
    maint_old_binding_remains: "Previous Task Manager binding is still active; binaries and uninstaller were kept.",
    maint_config_not_dir: "Velt configuration path is not a directory; skipped cleanup.",
    maint_not_regular_file_suffix: " is not a regular file; skipped cleanup.",
    maint_clean_incomplete_prefix: "Cleanup incomplete (",
    maint_clean_incomplete_mid: "): ",
    maint_backup_failed_prefix: "Unable to back up existing binary: ",
    maint_file_changed_prefix: "File changed during maintenance and was kept: ",
    maint_save_failed_prefix: "Unable to save ",
    maint_save_failed_sep: ": ",
    maint_reg_uncertain_prefix: "Registration could not be fully verified; both binaries and the maintenance record were kept. Retry with the original installer and folder, or inspect the registry manually: ",
    maint_rollback_failed_mid: " rollback failed: ",
    maint_unfinished_record: "Kept unfinished maintenance record. Retry with the same installer and folder.",
    maint_error_joiner: "; ",
    maint_target_changed_prefix: "Maintenance target changed; kept existing files and registration: ",
    maint_uninstaller_changed: "Uninstaller changed; kept existing binaries and registration.",
    maint_app_still_present_prefix: "Main executable is still present; kept uninstaller for retry: ",

    ops_reg_open_prefix: "Unable to open registry key ",
    ops_reg_read_startup_failed: "Failed to read startup settings; please retry",
    ops_reg_unrecognized_setting: "Existing setting format is unrecognized; no changes made",
    ops_reg_write_prefix: "Failed to write registry value ",
    ops_reg_write_mid: ": ",
    ops_reg_delete_prefix: "Failed to delete registry key ",
    ops_reg_delete_mid: ": ",
    ops_reg_missing_field_prefix: "Installation registration is missing ",
    ops_reg_missing_field_suffix: ". Repair registration first.",
    ops_reg_uninstall_mismatch: "Shared uninstall entry does not match Velt's install location; no changes made.",
    ops_account_mismatch: "Cannot confirm that the installer account matches the desktop user; use the same account.",
    ops_shortcut_dir_failed: "Failed to create shortcut directory: ",
    ops_shortcut_com_failed: "Failed to create ShellLink COM object: ",
    ops_shortcut_path_failed: "Failed to set shortcut target path: ",
    ops_shortcut_workdir_failed: "Failed to set shortcut working directory: ",
    ops_shortcut_desc_failed: "Failed to set shortcut description: ",
    ops_shortcut_icon_failed: "Failed to set shortcut icon: ",
    ops_shortcut_persist_failed: "Failed to query IPersistFile interface: ",
    ops_shortcut_save_prefix: "Failed to save shortcut ",
    ops_shortcut_save_mid: ": ",
    ops_cannot_confirm_exit: "Unable to confirm Velt has exited; please retry shortly.",
    ops_exe_in_use_prefix: "Main executable is in use or unreadable; exit Velt and retry: ",
    ops_elevated_autostart_conflict: "Elevated startup task conflicts with another installation; repair or disable it there first",
    ops_other_autostart_active: "Velt at another location owns the startup entry; disable it there first",
    ops_missing_install_dir: "Missing installation directory",
    ops_ifeo_other_owner: "Task Manager is currently replaced by another program; disable that setting first",
    ops_shortcut_verify_prefix: "Unable to verify shortcut ",
    ops_shortcut_verify_sep: ": ",
    ops_shortcut_user_dir_missing: "Unable to resolve current user's shortcut directory",
    ops_shortcut_other_kept_prefix: "Kept shortcut pointing to another location: ",
    ops_shortcut_desc_text: "Velt Task Manager",
    ops_shortcut_verify_dir_missing: "Unable to verify current user's shortcut directory",
    ops_shortcut_clean_prefix: "Failed to remove shortcut (",
    ops_shortcut_clean_mid: "): ",
    ops_dir_unavailable: "Installation directory is unavailable",
    ops_dir_invalid: "Invalid installation directory",
    ops_use_standalone_installer: "Use the standalone Velt installer to repair.",
    ops_read_installer_failed_prefix: "Failed to read installer binary: ",
    ops_prog_prepare_dir: "Confirmed Velt exited. Preparing installation folder...",
    ops_prog_save_binaries: "Saving application and uninstaller...",
    ops_reg_changed_not_started: "Installation registration changed; skipped overwrite. Please retry.",
    ops_reg_location_mismatch: "Registered location does not match after writing.",
    ops_restore_settings_failed_mid: "; failed to restore previous settings: ",
    ops_prog_apply_options: "Application registered. Applying user options...",
    ops_opt_desktop_shortcut: "Desktop shortcut",
    ops_opt_start_menu: "Start Menu",
    ops_opt_autostart: "Startup",
    ops_opt_taskmgr: "Task Manager",
    ops_installed_partial_prefix: "Installed, but some options did not complete; you can retry. ",
    ops_prog_install_done: "Installation complete",
    ops_uninstall_dir_invalid: "Invalid uninstall directory; choose Velt's installation folder",
    ops_uninstaller_dir_mismatch: "Uninstaller does not match the selected folder; run the uninstaller from the original install location.",
    ops_verify_uninstaller_failed_prefix: "Unable to verify uninstaller: ",
    ops_appdata_unavailable: "Unable to determine current account's AppData folder; uninstall aborted.",
    ops_prog_verify_bindings: "Confirmed exit. Verifying Task Manager binding...",
    ops_prog_remove_user_items: "Removing user settings and shortcuts for this installation...",
    ops_verify_autostart_failed_prefix: "Unable to verify startup entry: ",
    ops_prog_remove_files: "Removing application files...",
    ops_binding_changed_kept: "Binding changed; kept binaries and uninstaller to avoid breaking system entry.",
    ops_helper_remains_prefix: "Main executable removed, but uninstaller remains at ",
    ops_helper_remains_sep: ": ",
    ops_prog_uninstall_done: "Uninstall complete",
    ops_helper_path_mismatch: "Main executable removed, but uninstaller path did not match; cleanup not scheduled.",
    ops_schedule_cleanup_failed_prefix: "Main executable removed, but failed to schedule uninstaller cleanup on reboot: ",
    ops_launch_missing_exe: "No launchable Velt executable found in the installation folder.",
    ops_launch_failed_prefix: "Installation complete, but launch failed (",
    ops_launch_failed_suffix: "). Please launch Velt manually.",

    ui_current_user_fallback: "Current User",
    ui_checking_location_account: "Checking installation location and account...",
    ui_progress_monitor_failed: "Unable to start progress monitor; no changes were made.",
    ui_worker_aborted: "Maintenance worker exited unexpectedly; check installation status.",
    ui_worker_spawn_failed_prefix: "Unable to start maintenance worker: ",
    ui_installing_heading: "Installing Velt...",
    ui_uninstalling_heading: "Uninstalling Velt...",
    ui_titlebar_uninstall_prefix: "Velt Uninstaller v",
    ui_titlebar_install_prefix: "Velt Setup v",
    ui_machine_install_prefix: "All-users install · Account ",
    ui_machine_install_suffix: " · Exit Velt first",
    ui_install_location: "Install Location",
    ui_browse: "Browse...",
    ui_install_options: "Install Options",
    ui_opt_desktop: "Create Desktop shortcut",
    ui_opt_start_menu_full: "Create Start Menu shortcut",
    ui_opt_autostart_existing: "Start with Windows (unchecked keeps current)",
    ui_opt_autostart_fresh: "Start automatically with Windows",
    ui_opt_replace_taskmgr: "Default Task Manager for all users (unchecked keeps current)",
    ui_invalid_dir_hint: "Enter a valid absolute directory. Setup will not silently fall back to the default path.",
    ui_btn_uninstall: "Uninstall",
    ui_btn_overwrite_update: "Update",
    ui_btn_install_now: "Install",
    ui_tagline: "Lightweight Windows Task Manager",
    ui_install_needs_confirm: "Installation Requires Attention",
    ui_install_complete: "Installation Complete",
    ui_installed_to_mid: " has been installed to ",
    ui_launch_now: "Launch Velt now",
    ui_btn_done: "Done",
    ui_uninstall_heading_prefix: "Uninstall Velt v",
    ui_install_dir_prefix: "Location: ",
    ui_uninstall_scope_prefix: "Removes machine binaries and bindings; only updates startup & shortcuts for ",
    ui_uninstall_scope_suffix: ". Exit Velt first.",
    ui_clean_user_data: "Remove %APPDATA%\\Velt settings, history, rules, and watches (keeps Pulse)",
    ui_btn_cancel: "Cancel",
    ui_btn_start_uninstall: "Uninstall",
    ui_uninstall_needs_confirm: "Uninstall Requires Attention",
    ui_uninstall_complete: "Uninstall Complete",
    ui_uninstall_done_desc: "Main executable removed. The running uninstaller will be cleaned up after reboot; other files remain.",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_lang_maps_chinese_and_non_chinese_lang_ids() {
        assert_eq!(SetupLang::from_lang_id(0x0804), SetupLang::ZhCn);
        assert_eq!(SetupLang::from_lang_id(0x0404), SetupLang::ZhCn);
        assert_eq!(SetupLang::from_lang_id(0x0409), SetupLang::EnUs);
        assert_eq!(SetupLang::from_lang_id(0x0411), SetupLang::EnUs);
    }

    #[test]
    fn setup_en_us_has_no_cjk_and_both_tables_non_empty() {
        let all_en = [
            EN_US.core.autostart_stage_validate_path,
            EN_US.core.file_ops_reparse_unsupported,
            EN_US.cli_dup_uninstall,
            EN_US.cli_unknown_arg,
            EN_US.payload_missing_velt,
            EN_US.retry_incompatible,
            EN_US.maint_velt_running,
            EN_US.ops_prog_install_done,
            EN_US.ops_prog_uninstall_done,
            EN_US.ui_btn_install_now,
            EN_US.ui_btn_done,
            EN_US.ui_uninstall_done_desc,
        ];
        for s in all_en {
            assert!(!s.trim().is_empty());
            assert!(
                !s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
                "unexpected CJK in EN_US setup string: {s:?}"
            );
        }
        let prev = set_lang_for_test(SetupLang::EnUs);
        assert_eq!(strings().ui_btn_done, "Done");
        set_lang_for_test(SetupLang::ZhCn);
        assert_eq!(strings().ui_btn_done, "完成");
        restore_lang_for_test(prev);
    }
}
