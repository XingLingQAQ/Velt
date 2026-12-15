//! Pure user-mode WebView2 (`msedgewebview2.exe`) host application attribution.
//!
//! Resolves the owning desktop application for WebView2 runtime processes without
//! modifying their underlying `name`, `exe_path`, or `pid`:
//! - Strategy A walks the snapshot `ppid` chain with cycle and PID-reuse guards,
//!   skipping nested `msedgewebview2.exe` nodes and generic Windows shells/launchers.
//! - Strategy B falls back to parsing `--webview-exe-name=` and `--user-data-dir=`
//!   on the process or its ancestor `msedgewebview2.exe` command lines.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ProcessSample;

const WEBVIEW2_EXE: &str = "msedgewebview2.exe";
const MAX_PPID_WALK_DEPTH: usize = 16;

/// Returns `true` when `name` is `msedgewebview2.exe` (ASCII case-insensitive).
pub fn is_webview2_process_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(WEBVIEW2_EXE)
}

/// Returns `true` when `exe_path` ends with `msedgewebview2.exe`.
pub(crate) fn is_webview2_exe_path(exe_path: &str) -> bool {
    let base = exe_path.rsplit(['\\', '/']).next().unwrap_or(exe_path);
    is_webview2_process_name(base)
}

/// Returns `true` for generic Windows shells, brokers, and service hosts that
/// should be skipped when walking upward to find the real WebView2 host app.
pub fn is_generic_shell_or_launcher(name: &str) -> bool {
    let base = strip_exe_suffix(name.rsplit(['\\', '/']).next().unwrap_or(name));
    [
        "explorer",
        "svchost",
        "services",
        "wininit",
        "sihost",
        "runtimebroker",
        "cmd",
        "conhost",
        "powershell",
        "pwsh",
        "taskhostw",
        "dllhost",
        "wmiprvse",
        "applicationframehost",
        "startmenuexperiencehost",
        "shellexperiencehost",
        "searchhost",
        "backgroundtaskhost",
    ]
    .iter()
    .any(|known| base.eq_ignore_ascii_case(known))
}

/// Computes the canonical lowercase grouping key for a process.
///
/// Attributed WebView2 processes are partitioned by their host application name
/// (`msedgewebview2.exe::<host>`); unattributed WebView2 processes keep the
/// default `"msedgewebview2.exe"` key.
pub fn process_group_key(name: &str, webview_host_name: &str) -> String {
    if is_webview2_process_name(name) && !webview_host_name.is_empty() {
        let mut key = String::with_capacity(WEBVIEW2_EXE.len() + 2 + webview_host_name.len());
        key.push_str(WEBVIEW2_EXE);
        key.push_str("::");
        for c in webview_host_name.chars() {
            for lc in c.to_lowercase() {
                key.push(lc);
            }
        }
        key
    } else {
        crate::to_lowercase_unicode(name)
    }
}

/// Zero-allocation equivalence check matching [`process_group_key`].
pub fn same_process_group(a_name: &str, a_host: &str, b_name: &str, b_host: &str) -> bool {
    let a_wv = is_webview2_process_name(a_name) && !a_host.is_empty();
    let b_wv = is_webview2_process_name(b_name) && !b_host.is_empty();
    match (a_wv, b_wv) {
        (true, true) => a_host
            .chars()
            .flat_map(char::to_lowercase)
            .eq(b_host.chars().flat_map(char::to_lowercase)),
        (false, false) => a_name
            .chars()
            .flat_map(char::to_lowercase)
            .eq(b_name.chars().flat_map(char::to_lowercase)),
        _ => false,
    }
}

fn strip_exe_suffix(name: &str) -> &str {
    if name.len() >= 4
        && name
            .get(name.len() - 4..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(".exe"))
    {
        &name[..name.len() - 4]
    } else {
        name
    }
}

fn friendly_host_name(name: &str, file_description: &str) -> String {
    let desc = file_description.trim();
    if !desc.is_empty() && !is_webview2_process_name(desc) {
        return desc.to_owned();
    }
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name).trim();
    strip_exe_suffix(base).to_owned()
}

/// Extracts the argument value for a `--flag=<value>` switch (ASCII case-insensitive),
/// handling both `--flag="quoted value"` and `"--flag=quoted value"` forms.
fn extract_flag_value(cmdline: &str, flag: &str) -> Option<String> {
    let lower = cmdline.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(flag) {
        let start = search_from + rel;
        let preceded_by_boundary =
            start == 0 || matches!(cmdline.as_bytes()[start - 1], b' ' | b'\t' | b'"' | b'\'');
        if !preceded_by_boundary {
            search_from = start + flag.len();
            continue;
        }
        let outer_quote = (start > 0 && cmdline.as_bytes()[start - 1] == b'"').then_some(b'"');
        let rest = &cmdline[start + flag.len()..];
        if rest.is_empty() {
            return None;
        }
        let val = if let Some(after_quote) = rest.strip_prefix('"') {
            after_quote.split('"').next().unwrap_or("")
        } else if let Some(after_quote) = rest.strip_prefix('\'') {
            after_quote.split('\'').next().unwrap_or("")
        } else if outer_quote.is_some() {
            rest.split('"').next().unwrap_or("")
        } else {
            rest.split(|c: char| c.is_whitespace() || c == '"')
                .next()
                .unwrap_or("")
        };
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
        search_from = start + flag.len();
    }
    None
}

/// Parses `--webview-exe-name=<Host.exe>` from a WebView2 command line.
pub fn parse_webview_exe_name(cmdline: &str) -> Option<String> {
    let raw = extract_flag_value(cmdline, "--webview-exe-name=")?;
    let base = raw.rsplit(['\\', '/']).next().unwrap_or(&raw).trim();
    if base.is_empty() || is_webview2_process_name(base) || is_generic_shell_or_launcher(base) {
        return None;
    }
    Some(base.to_owned())
}

fn is_generic_data_dir_segment(seg: &str) -> bool {
    [
        "ebwebview",
        "webview2",
        "webview",
        "user data",
        "userdata",
        "default",
        "cache",
        "data",
        "temp",
        "tmp",
        "local",
        "locallow",
        "roaming",
        "appdata",
        "packages",
        "microsoft",
        "edgewebview",
        "users",
        "programdata",
        "ac",
        "localstate",
        "localcache",
    ]
    .iter()
    .any(|g| seg.eq_ignore_ascii_case(g))
}

fn clean_package_family_name(segment: &str) -> Option<String> {
    let before_hash = segment.split('_').next().unwrap_or(segment).trim();
    if before_hash.is_empty() {
        return None;
    }
    // MSIX package names look like `Microsoft.WindowsWidgets` or `Publisher.AppName`.
    let candidate = before_hash
        .split('.')
        .next_back()
        .filter(|s| !s.is_empty())
        .unwrap_or(before_hash);
    if is_generic_data_dir_segment(candidate) {
        None
    } else {
        Some(candidate.to_owned())
    }
}

/// Parses `--user-data-dir=<path>` to recover `(optional_exe_name, clean_app_name)`.
pub fn parse_webview_user_data_dir(cmdline: &str) -> Option<(Option<String>, String)> {
    let raw = extract_flag_value(cmdline, "--user-data-dir=")?;
    let segments: Vec<&str> = raw
        .split(['\\', '/'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.ends_with(':'))
        .collect();
    if segments.is_empty() {
        return None;
    }

    // Pattern 1: `.../<AppName>.exe.WebView2` (optionally followed by `/EBWebView`).
    for &seg in segments.iter().rev() {
        if seg.len() > ".exe.webview2".len()
            && seg
                .get(seg.len() - ".exe.webview2".len()..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(".exe.webview2"))
        {
            let stem = seg[..seg.len() - ".exe.webview2".len()].trim();
            if !stem.is_empty()
                && !is_webview2_process_name(stem)
                && !is_generic_shell_or_launcher(stem)
            {
                let exe = format!("{stem}.exe");
                return Some((Some(exe), stem.to_owned()));
            }
        }
    }

    // Pattern 2: `.../<AppName>.WebView2`.
    for &seg in segments.iter().rev() {
        if seg.len() > ".webview2".len()
            && seg
                .get(seg.len() - ".webview2".len()..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(".webview2"))
        {
            let stem = strip_exe_suffix(seg[..seg.len() - ".webview2".len()].trim());
            if !stem.is_empty()
                && !is_generic_data_dir_segment(stem)
                && !is_generic_shell_or_launcher(stem)
            {
                return Some((None, stem.to_owned()));
            }
        }
    }

    // Pattern 3: `.../AppData/Local/Packages/<PackageFamilyName>/...`.
    for i in 0..segments.len().saturating_sub(1) {
        if segments[i].eq_ignore_ascii_case("packages")
            && let Some(app) = clean_package_family_name(segments[i + 1])
            && !is_generic_shell_or_launcher(&app)
        {
            return Some((None, app));
        }
    }

    // Pattern 4: `.../<AppName>/EBWebView` or `.../AppData/Local/<AppName>/...`.
    for i in (0..segments.len()).rev() {
        if segments[i].eq_ignore_ascii_case("ebwebview")
            || segments[i].eq_ignore_ascii_case("webview2")
        {
            for &prev in segments[..i].iter().rev() {
                if !is_generic_data_dir_segment(prev) {
                    let clean = strip_exe_suffix(prev).trim();
                    if !clean.is_empty() && !is_generic_shell_or_launcher(clean) {
                        return Some((None, clean.to_owned()));
                    }
                }
            }
        }
    }

    // Pattern 5: `.../AppData/(Local|Roaming|LocalLow)/<AppName>/...`.
    for i in 0..segments.len().saturating_sub(2) {
        if segments[i].eq_ignore_ascii_case("appdata")
            && (segments[i + 1].eq_ignore_ascii_case("local")
                || segments[i + 1].eq_ignore_ascii_case("roaming")
                || segments[i + 1].eq_ignore_ascii_case("locallow"))
        {
            let candidate = strip_exe_suffix(segments[i + 2]).trim();
            if !candidate.is_empty()
                && !is_generic_data_dir_segment(candidate)
                && !is_generic_shell_or_launcher(candidate)
            {
                return Some((None, candidate.to_owned()));
            }
        }
    }

    None
}

fn find_running_host_by_exe<'a>(
    processes: &'a [ProcessSample],
    exe_name: &str,
) -> Option<&'a ProcessSample> {
    let mut best: Option<&ProcessSample> = None;
    for p in processes {
        if is_webview2_process_name(&p.name) || is_generic_shell_or_launcher(&p.name) {
            continue;
        }
        if p.name.eq_ignore_ascii_case(exe_name) {
            let better = best.is_none_or(|b| {
                (!p.exe_path.is_empty() && b.exe_path.is_empty())
                    || (p.exe_path.is_empty() == b.exe_path.is_empty()
                        && !p.file_description.is_empty()
                        && b.file_description.is_empty())
            });
            if better {
                best = Some(p);
            }
        }
    }
    best
}

fn find_running_host_by_app_name<'a>(
    processes: &'a [ProcessSample],
    app_name: &str,
) -> Option<&'a ProcessSample> {
    let mut best: Option<&ProcessSample> = None;
    for p in processes {
        if is_webview2_process_name(&p.name) || is_generic_shell_or_launcher(&p.name) {
            continue;
        }
        let stem = strip_exe_suffix(&p.name);
        let matches = stem.eq_ignore_ascii_case(app_name)
            || (!p.file_description.is_empty()
                && p.file_description.trim().eq_ignore_ascii_case(app_name));
        if matches {
            let better = best.is_none_or(|b| {
                (!p.exe_path.is_empty() && b.exe_path.is_empty())
                    || (p.exe_path.is_empty() == b.exe_path.is_empty()
                        && !p.file_description.is_empty()
                        && b.file_description.is_empty())
            });
            if better {
                best = Some(p);
            }
        }
    }
    best
}

fn resolve_from_cmdline(cmdline: &str, processes: &[ProcessSample]) -> Option<(String, Arc<str>)> {
    if cmdline.is_empty() {
        return None;
    }
    if let Some(exe_name) = parse_webview_exe_name(cmdline) {
        if let Some(host) = find_running_host_by_exe(processes, &exe_name) {
            return Some((
                friendly_host_name(&host.name, &host.file_description),
                Arc::clone(&host.exe_path),
            ));
        }
        return Some((strip_exe_suffix(&exe_name).to_owned(), Arc::from("")));
    }
    if let Some((maybe_exe, app_name)) = parse_webview_user_data_dir(cmdline) {
        if let Some(exe) = maybe_exe.as_deref()
            && let Some(host) = find_running_host_by_exe(processes, exe)
        {
            return Some((
                friendly_host_name(&host.name, &host.file_description),
                Arc::clone(&host.exe_path),
            ));
        }
        if let Some(host) = find_running_host_by_app_name(processes, &app_name) {
            return Some((
                friendly_host_name(&host.name, &host.file_description),
                Arc::clone(&host.exe_path),
            ));
        }
        return Some((app_name, Arc::from("")));
    }
    None
}

/// Resolves WebView2 host application attribution for all `msedgewebview2.exe`
/// entries in `processes` using each sample's `command_line`.
pub fn resolve_webview_hosts(processes: &mut [ProcessSample]) {
    resolve_webview_hosts_with_cmdlines(processes, |_, _| None);
}

/// Resolves WebView2 host application attribution using a caller-supplied fallback
/// command-line lookup (allowing cached WebView2 command lines even when the extra
/// command-line column is disabled).
pub(crate) fn resolve_webview_hosts_with_cmdlines<'a, F>(
    processes: &mut [ProcessSample],
    extra_cmdline: F,
) where
    F: Fn(u32, i64) -> Option<&'a str>,
{
    if !processes.iter().any(|p| is_webview2_process_name(&p.name)) {
        return;
    }

    let pid_to_idx: HashMap<u32, usize> = processes
        .iter()
        .enumerate()
        .map(|(idx, p)| (p.pid, idx))
        .collect();

    let mut resolved: Vec<(usize, Arc<str>, Arc<str>)> = Vec::new();
    let mut name_intern: HashMap<String, Arc<str>> = HashMap::new();

    for idx in 0..processes.len() {
        if !is_webview2_process_name(&processes[idx].name) {
            continue;
        }

        // Strategy A: walk PPID chain upward with cycle and PID-reuse protection.
        let mut visited = [0u32; MAX_PPID_WALK_DEPTH + 1];
        let mut visited_len = 0usize;
        let mut webview_chain = [0usize; MAX_PPID_WALK_DEPTH + 1];
        let mut webview_chain_len = 0usize;

        let mut cur_idx = idx;
        visited[visited_len] = processes[cur_idx].pid;
        visited_len += 1;
        webview_chain[webview_chain_len] = cur_idx;
        webview_chain_len += 1;

        let mut found: Option<(String, Arc<str>)> = None;

        for _ in 0..MAX_PPID_WALK_DEPTH {
            let cur = &processes[cur_idx];
            let ppid = cur.ppid;
            if ppid == 0 || ppid == 4 || visited[..visited_len].contains(&ppid) {
                break;
            }
            let Some(&parent_idx) = pid_to_idx.get(&ppid) else {
                break;
            };
            let parent = &processes[parent_idx];
            // Guard against PID reuse: a valid parent cannot have been created after its child.
            if parent.create_time > 0 && cur.create_time > 0 && parent.create_time > cur.create_time
            {
                break;
            }
            visited[visited_len] = parent.pid;
            visited_len += 1;

            if is_webview2_process_name(&parent.name) {
                webview_chain[webview_chain_len] = parent_idx;
                webview_chain_len += 1;
                cur_idx = parent_idx;
                continue;
            }
            if is_generic_shell_or_launcher(&parent.name) {
                cur_idx = parent_idx;
                continue;
            }

            let host_name = friendly_host_name(&parent.name, &parent.file_description);
            if !host_name.is_empty() {
                found = Some((host_name, Arc::clone(&parent.exe_path)));
            }
            break;
        }

        // Strategy B: command-line fallback on this process and ancestor WebView2 nodes.
        if found.is_none() {
            for &wv_idx in &webview_chain[..webview_chain_len] {
                let wv = &processes[wv_idx];
                let cmd = if !wv.command_line.is_empty() {
                    wv.command_line.as_ref()
                } else {
                    extra_cmdline(wv.pid, wv.create_time).unwrap_or("")
                };
                if let Some(hit) = resolve_from_cmdline(cmd, processes) {
                    found = Some(hit);
                    break;
                }
            }
        }

        if let Some((host_name, host_exe_path)) = found {
            let interned_name = if let Some(existing) = name_intern.get(&host_name) {
                Arc::clone(existing)
            } else {
                let arc: Arc<str> = Arc::from(host_name.as_str());
                name_intern.insert(host_name, Arc::clone(&arc));
                arc
            };
            resolved.push((idx, interned_name, host_exe_path));
        }
    }

    for (idx, host_name, host_exe_path) in resolved {
        processes[idx].webview_host_name = host_name;
        processes[idx].webview_host_exe_path = host_exe_path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProcessCategory, ProcessGroup};

    fn sample(pid: u32, ppid: u32, name: &str, create_time: i64) -> ProcessSample {
        ProcessSample {
            pid,
            ppid,
            name: name.to_owned(),
            group: ProcessGroup::Background,
            cpu_percent: 0.0,
            private_working_set: 10 * 1024 * 1024,
            working_set_size: 10 * 1024 * 1024,
            disk_bytes_per_sec: 0,
            net_bps: 0,
            threads: 4,
            handles: 50,
            priority_base: 8,
            is_suspended: false,
            session_id: 1,
            commit_bytes: 10 * 1024 * 1024,
            kernel_percent: 0.0,
            user_percent: 0.0,
            read_total_bytes: 0,
            write_total_bytes: 0,
            create_time,
            exe_path: Arc::from(""),
            file_description: Arc::from(""),
            window_title: String::new(),
            subprocess_role: None,
            semantic_tag: crate::SemanticTag::None,
            user: Arc::from("User"),
            arch: "x64".to_owned(),
            integrity: "Medium".to_owned(),
            is_efficiency_mode: false,
            is_hung: false,
            has_visible_window: false,
            category: ProcessCategory::Background,
            gpu_percent: 0.0,
            context_switches: 0,
            hard_faults: 0,
            paged_pool_bytes: 0,
            non_paged_pool_bytes: 0,
            gpu_dedicated_bytes: 0,
            gpu_shared_bytes: 0,
            command_line: Arc::from(""),
            file_version: Arc::from(""),
            webview_host_name: Arc::from(""),
            webview_host_exe_path: Arc::from(""),
        }
    }

    #[test]
    fn ppid_chain_attributes_nested_webview2_to_host_and_preserves_raw_fields() {
        let mut host = sample(100, 1, "Notion.exe", 1000);
        host.file_description = Arc::from("Notion");
        host.exe_path = Arc::from(r"C:\Users\Dev\AppData\Local\Programs\Notion\Notion.exe");

        let mut browser = sample(200, 100, "msedgewebview2.exe", 2000);
        browser.exe_path =
            Arc::from(r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe");

        let mut renderer = sample(300, 200, "MSEdgeWebView2.EXE", 3000);
        renderer.exe_path =
            Arc::from(r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe");

        let mut procs = vec![host, browser, renderer];
        resolve_webview_hosts(&mut procs);

        // Host itself is untouched.
        assert!(procs[0].webview_host_name.is_empty());

        // Both nested WebView2 processes attribute to Notion and carry its exe_path.
        for p in &procs[1..] {
            assert_eq!(p.webview_host_name.as_ref(), "Notion");
            assert_eq!(
                p.webview_host_exe_path.as_ref(),
                r"C:\Users\Dev\AppData\Local\Programs\Notion\Notion.exe"
            );
            // Underlying fields remain intact.
            assert!(is_webview2_process_name(&p.name));
            assert_eq!(
                p.exe_path.as_ref(),
                r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe"
            );
        }
    }

    #[test]
    fn ppid_reuse_and_cycles_are_rejected() {
        // Parent PID 50 was created *after* child PID 60 -> recycled PID, must NOT attribute.
        let mut recycled_parent = sample(50, 1, "Spotify.exe", 5000);
        recycled_parent.file_description = Arc::from("Spotify");
        recycled_parent.exe_path = Arc::from(r"C:\Apps\Spotify.exe");
        let wv_recycled = sample(60, 50, "msedgewebview2.exe", 2000);

        // Cycle: 70 -> 71 -> 70 (both msedgewebview2.exe). Must terminate cleanly.
        let cyc_a = sample(70, 71, "msedgewebview2.exe", 1000);
        let cyc_b = sample(71, 70, "msedgewebview2.exe", 1000);

        let mut procs = vec![recycled_parent, wv_recycled, cyc_a, cyc_b];
        resolve_webview_hosts(&mut procs);

        assert!(procs[1].webview_host_name.is_empty());
        assert!(procs[2].webview_host_name.is_empty());
        assert!(procs[3].webview_host_name.is_empty());
    }

    #[test]
    fn ppid_walk_skips_generic_shell_and_launcher_processes() {
        let mut real_host = sample(10, 1, "MyTool.exe", 100);
        real_host.exe_path = Arc::from(r"D:\Tools\MyTool.exe");
        let explorer = sample(20, 10, "explorer.exe", 200);
        let svchost = sample(30, 20, "svchost.exe", 300);
        let wv = sample(40, 30, "msedgewebview2.exe", 400);

        // Also test a WebView2 whose only ancestor is explorer.exe -> remains unattributed.
        let orphan_explorer = sample(50, 0, "explorer.exe", 100);
        let orphan_wv = sample(51, 50, "msedgewebview2.exe", 200);

        let mut procs = vec![real_host, explorer, svchost, wv, orphan_explorer, orphan_wv];
        resolve_webview_hosts(&mut procs);

        assert_eq!(procs[3].webview_host_name.as_ref(), "MyTool");
        assert_eq!(
            procs[3].webview_host_exe_path.as_ref(),
            r"D:\Tools\MyTool.exe"
        );
        assert!(procs[5].webview_host_name.is_empty());
    }

    #[test]
    fn cmdline_fallback_parses_webview_exe_name_and_user_data_dir() {
        let mut teams = sample(100, 1, "ms-teams.exe", 1000);
        teams.file_description = Arc::from("Microsoft Teams");
        teams.exe_path = Arc::from(r"C:\Program Files\Teams\ms-teams.exe");

        // Orphaned WebView2 with --webview-exe-name matching running Teams.
        let mut wv_teams = sample(200, 9999, "msedgewebview2.exe", 2000);
        wv_teams.command_line =
            Arc::from(r#""msedgewebview2.exe" --webview-exe-name="ms-teams.exe" --type=renderer"#);

        // Child of a browser WebView2 whose parent carries --user-data-dir=<App>.exe.WebView2.
        let mut wv_browser = sample(300, 8888, "msedgewebview2.exe", 3000);
        wv_browser.command_line = Arc::from(
            r#"msedgewebview2.exe --user-data-dir="C:\Users\Dev\AppData\Local\Feishu.exe.WebView2\EBWebView""#,
        );
        let wv_renderer = sample(301, 300, "msedgewebview2.exe", 3100);

        // Orphaned WebView2 with AppData/Local/<App>/EBWebView pattern (host not running).
        let mut wv_local = sample(400, 7777, "msedgewebview2.exe", 4000);
        wv_local.command_line = Arc::from(
            r#"msedgewebview2.exe --user-data-dir=C:\Users\Dev\AppData\Local\Obsidian\EBWebView"#,
        );

        let mut procs = vec![teams, wv_teams, wv_browser, wv_renderer, wv_local];
        resolve_webview_hosts(&mut procs);

        assert_eq!(procs[1].webview_host_name.as_ref(), "Microsoft Teams");
        assert_eq!(
            procs[1].webview_host_exe_path.as_ref(),
            r"C:\Program Files\Teams\ms-teams.exe"
        );

        assert_eq!(procs[2].webview_host_name.as_ref(), "Feishu");
        assert_eq!(procs[3].webview_host_name.as_ref(), "Feishu");

        assert_eq!(procs[4].webview_host_name.as_ref(), "Obsidian");
        assert!(procs[4].webview_host_exe_path.is_empty());
    }

    #[test]
    fn utf8_non_char_boundary_slicing_does_not_panic() {
        assert_eq!(strip_exe_suffix(""), "");
        assert_eq!(strip_exe_suffix("中"), "中");
        assert_eq!(strip_exe_suffix("中文"), "中文");
        assert_eq!(strip_exe_suffix("é中"), "é中");
        assert_eq!(strip_exe_suffix("😀a"), "😀a");
        assert_eq!(strip_exe_suffix("中文.EXE"), "中文");

        assert_eq!(
            parse_webview_exe_name("--webview-exe-name=中文"),
            Some("中文".to_owned())
        );

        assert_eq!(
            parse_webview_user_data_dir(
                r"--user-data-dir=C:\Users\一二三四五六肯八九十甲\AppData\Local\Acme\EBWebView"
            ),
            Some((None, "Acme".to_owned()))
        );
        assert_eq!(
            parse_webview_user_data_dir(r"--user-data-dir=C:\中文中文a"),
            None
        );
        assert_eq!(
            parse_webview_user_data_dir(r"--user-data-dir=C:\中文\EBWebView"),
            Some((None, "中文".to_owned()))
        );
        assert_eq!(
            parse_webview_user_data_dir(r"--user-data-dir=C:\AppData\Local\中文"),
            Some((None, "中文".to_owned()))
        );
        assert_eq!(
            parse_webview_user_data_dir(r"--user-data-dir=C:\中文.exe.WebView2\EBWebView"),
            Some((Some("中文.exe".to_owned()), "中文".to_owned()))
        );
        assert_eq!(
            parse_webview_user_data_dir(r"--user-data-dir=C:\中文.WebView2"),
            Some((None, "中文".to_owned()))
        );
        assert_eq!(
            parse_webview_user_data_dir(r#"--user-data-dir="C:\中文 .WebView2""#),
            Some((None, "中文".to_owned()))
        );
        assert_eq!(
            parse_webview_user_data_dir(r#"İ --USER-DATA-DIR="C:\中文\EBWebView""#),
            Some((None, "中文".to_owned()))
        );
    }

    #[test]
    fn resolve_webview_hosts_handles_chinese_username_user_data_dir_and_cached_cmdline_fallback() {
        const ISSUE_26_CMDLINE: &str = r#"msedgewebview2.exe --user-data-dir=C:\Users\一二三四五六肯八九十甲\AppData\Local\Acme\EBWebView"#;

        let mut wv_direct = sample(500, 9999, "msedgewebview2.exe", 5000);
        wv_direct.command_line = Arc::from(ISSUE_26_CMDLINE);
        let wv_direct_child = sample(501, 500, "msedgewebview2.exe", 5100);

        let mut procs = vec![wv_direct, wv_direct_child];
        resolve_webview_hosts(&mut procs);

        assert_eq!(procs[0].webview_host_name.as_ref(), "Acme");
        assert!(procs[0].webview_host_exe_path.is_empty());
        assert_eq!(procs[1].webview_host_name.as_ref(), "Acme");
        assert!(procs[1].webview_host_exe_path.is_empty());

        let wv_cached = sample(600, 9999, "msedgewebview2.exe", 6000);
        let wv_cached_child = sample(601, 600, "msedgewebview2.exe", 6100);

        let mut cached_procs = vec![wv_cached, wv_cached_child];
        resolve_webview_hosts_with_cmdlines(&mut cached_procs, |pid, create_time| {
            (pid == 600 && create_time == 6000).then_some(ISSUE_26_CMDLINE)
        });

        assert_eq!(cached_procs[0].webview_host_name.as_ref(), "Acme");
        assert!(cached_procs[0].webview_host_exe_path.is_empty());
        assert_eq!(cached_procs[1].webview_host_name.as_ref(), "Acme");
        assert!(cached_procs[1].webview_host_exe_path.is_empty());
    }
}
