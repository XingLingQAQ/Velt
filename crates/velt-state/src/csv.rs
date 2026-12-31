//! RFC 4180 CSV formatting with UTF-8 BOM and row-detail helpers.

use std::fmt::Write;
use velt_core::Fixed;
use velt_core::{
    ListeningPort, PortProtocol, ServiceInfo, ServiceStartType, ServiceStatus, StartupItem,
    StartupSource,
};

use crate::{ProcessListItem, ProcessRow};

pub const UTF8_BOM: &str = "\u{FEFF}";

#[derive(Debug, Clone, Copy)]
pub struct ProcessCsvColumns {
    pub show_pid: bool,
    pub show_status: bool,
    pub show_gpu: bool,
    pub show_disk: bool,
    pub show_net: bool,
    pub show_threads: bool,
}

/// Escapes a CSV field and neutralizes spreadsheet formulas.
pub fn write_csv_field(out: &mut String, field: &str) {
    let formula = field
        .trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}')
        .starts_with(['=', '+', '-', '@'])
        || field.starts_with(['\t', '\r', '\n']);
    if formula || field.contains([',', '"', '\n', '\r']) {
        out.push('"');
        if formula {
            out.push('\'');
        }
        for ch in field.chars() {
            if ch == '"' {
                out.push_str("\"\"");
            } else {
                out.push(ch);
            }
        }
        out.push('"');
    } else {
        out.push_str(field);
    }
}

fn push_csv_row(out: &mut String, fields: &[&str]) {
    for (idx, field) in fields.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_csv_field(out, field);
    }
    out.push_str("\r\n");
}

fn format_bytes_mb(bytes: u64) -> String {
    let mut s = String::with_capacity(16);
    velt_core::write_bytes_mb(&mut s, bytes);
    s
}

fn format_rate_mb_s(bps: u64) -> String {
    let mut s = String::with_capacity(16);
    if (1..5243).contains(&bps) {
        velt_core::write_rate_unit(&mut s, bps, velt_core::ByteUnit::Legacy);
    } else {
        velt_core::write_rate_mb_s(&mut s, bps);
    }
    s
}

pub fn format_process_row_detail(row: &ProcessRow) -> String {
    format_process_row_detail_with_unit(row, velt_core::ByteUnit::Legacy)
}

pub fn format_process_row_detail_with_unit(row: &ProcessRow, unit: velt_core::ByteUnit) -> String {
    let i18n = velt_core::i18n::strings();
    let s = &i18n.state;
    let status = row.status_label().unwrap_or(i18n.common.running);
    let mut mem = String::with_capacity(16);
    velt_core::write_mem_unit(&mut mem, row.memory_bytes, unit);
    let mut disk = String::with_capacity(16);
    if row.io_pending {
        disk.push_str(i18n.ui_performance.pending_sample);
    } else {
        velt_core::write_rate_unit(&mut disk, row.disk_bytes_per_sec, unit);
    }
    let mut net = String::with_capacity(16);
    let net = row.net_status.format_rate(&mut net, row.net_bps, unit);
    let mut gpu = String::new();
    format!(
        "{}\tPID: {}\t{}: {}\tCPU: {:.1}%\tGPU: {}\t{}: {}\t{}: {}\t{}: {}\t{}: {}\t{}: {}",
        row.name,
        row.pid,
        s.csv_col_status,
        status,
        Fixed::new(row.cpu_percent),
        row.gpu_status.format_percent(&mut gpu, row.gpu_percent),
        s.csv_col_memory,
        mem,
        row.io_source.description(),
        disk,
        row.net_source.description(),
        net,
        s.csv_col_threads,
        row.threads,
        s.csv_col_handles,
        row.handles
    )
}

pub fn format_service_row_detail(svc: &ServiceInfo) -> String {
    let s = &velt_core::i18n::strings().state;
    let pid = svc.pid.map_or_else(|| "—".to_owned(), |p| p.to_string());
    format!(
        "{}\t{}\tPID: {}\t{}: {}\t{}: {}",
        svc.name,
        svc.display_name,
        pid,
        s.csv_col_status,
        service_status_label(svc.status),
        s.csv_col_start_type,
        service_start_type_label(svc.start_type)
    )
}

pub fn format_startup_row_detail(item: &StartupItem) -> String {
    let i18n = velt_core::i18n::strings();
    let s = &i18n.state;
    let state = if item.enabled {
        i18n.common.enabled
    } else {
        i18n.common.disabled
    };
    format!(
        "{}\t{}: {}\t{}: {}\t{}: {}",
        item.name,
        s.csv_col_source,
        startup_source_label(item.source),
        s.csv_col_status,
        state,
        s.csv_col_command,
        item.command
    )
}

pub fn format_port_row_detail(port: &ListeningPort) -> String {
    let s = &velt_core::i18n::strings().state;
    let proto = port_protocol_label(port);
    format!(
        "{}\t{}:{}\t{}: {}\tPID: {}\t{}: {}",
        proto,
        port.local_addr,
        port.local_port,
        s.csv_col_status,
        port.state,
        port.pid,
        s.csv_col_process,
        port.process_name
    )
}

fn service_status_label(status: ServiceStatus) -> &'static str {
    let i18n = velt_core::i18n::strings();
    match status {
        ServiceStatus::Running => i18n.common.running,
        ServiceStatus::Stopped => i18n.state.svc_status_stopped,
        ServiceStatus::Paused => i18n.state.svc_status_paused,
        ServiceStatus::StartPending => i18n.state.svc_status_start_pending,
        ServiceStatus::StopPending => i18n.state.svc_status_stop_pending,
        ServiceStatus::Other(_) => i18n.common.other,
    }
}

fn service_start_type_label(start_type: ServiceStartType) -> &'static str {
    let i18n = velt_core::i18n::strings();
    match start_type {
        ServiceStartType::Auto => i18n.state.svc_start_auto,
        ServiceStartType::AutoDelayed => i18n.state.svc_start_auto_delayed,
        ServiceStartType::Manual => i18n.state.svc_start_manual,
        ServiceStartType::Disabled => i18n.common.disabled,
        ServiceStartType::Boot => i18n.state.svc_start_boot,
        ServiceStartType::System => i18n.state.svc_start_system,
        ServiceStartType::Unknown => i18n.common.unknown,
    }
}

fn startup_source_label(source: StartupSource) -> &'static str {
    match source {
        StartupSource::RegistryCurrentUser => "HKCU Run",
        StartupSource::RegistryLocalMachine => "HKLM Run",
        StartupSource::StartupFolder => velt_core::i18n::strings().state.startup_folder,
    }
}

fn port_protocol_label(port: &ListeningPort) -> &'static str {
    let is_v6 = port.local_addr.contains(':');
    match (port.protocol, is_v6) {
        (PortProtocol::Tcp, false) => "TCP",
        (PortProtocol::Tcp, true) => "TCPv6",
        (PortProtocol::Udp, false) => "UDP",
        (PortProtocol::Udp, true) => "UDPv6",
    }
}

impl crate::AppState {
    /// Export one row per matching live instance, never presentation rows.
    pub fn process_csv(&self, cols: ProcessCsvColumns) -> String {
        export_rows(self.matching_process_instances().iter(), cols)
    }
}

pub fn export_processes_csv(items: &[ProcessListItem], cols: ProcessCsvColumns) -> String {
    let mut seen = std::collections::HashSet::new();
    let rows = items
        .iter()
        .filter(|item| {
            item.category_header.is_none()
                && item.lifecycle != crate::LifecycleState::Exited
                && !(item.is_expanded && item.row.child_count > 1)
                && seen.insert((item.row.pid, item.row.create_time))
        })
        .map(|item| &item.row);
    export_rows(rows, cols)
}

fn export_rows<'a>(rows: impl Iterator<Item = &'a ProcessRow>, cols: ProcessCsvColumns) -> String {
    let i18n = velt_core::i18n::strings();
    let s = &i18n.state;
    let mut out = String::from(UTF8_BOM);
    let mut headers = vec![s.csv_col_name];
    if cols.show_pid {
        headers.push("PID");
    }
    if cols.show_status {
        headers.push(s.csv_col_status);
    }
    headers.push("CPU");
    if cols.show_gpu {
        headers.push("GPU");
    }
    headers.push(s.csv_col_memory);
    if cols.show_disk {
        headers.push(velt_core::i18n::choose("读写速率", "I/O Rate"));
        headers.push(velt_core::i18n::choose("读写来源", "I/O Source"));
    }
    if cols.show_net {
        headers.push(s.csv_col_network);
        headers.push(velt_core::i18n::choose("网络来源", "Network source"));
        headers.push(velt_core::i18n::choose("网络数据状态", "Network status"));
    }
    if cols.show_threads {
        headers.push(s.csv_col_threads);
        headers.push(s.csv_col_handles);
    }
    push_csv_row(&mut out, &headers);

    let mut buf = String::with_capacity(64);
    for r in rows {
        let mut fields: Vec<String> = Vec::with_capacity(headers.len());
        fields.push(r.name.clone());
        if cols.show_pid {
            fields.push(r.pid.to_string());
        }
        if cols.show_status {
            fields.push(r.status_label().unwrap_or(i18n.common.running).to_owned());
        }
        buf.clear();
        let _ = write!(buf, "{:.1}%", Fixed::new(r.cpu_percent));
        fields.push(buf.clone());
        if cols.show_gpu {
            buf.clear();
            fields.push(
                r.gpu_status
                    .format_percent(&mut buf, r.gpu_percent)
                    .to_owned(),
            );
        }
        fields.push(format_bytes_mb(r.memory_bytes));
        if cols.show_disk {
            fields.push(if r.io_pending {
                String::new()
            } else {
                format_rate_mb_s(r.disk_bytes_per_sec)
            });
            fields.push(r.io_source.description().to_owned());
        }
        if cols.show_net {
            fields.push(if r.net_status.measured() {
                format_rate_mb_s(r.net_bps)
            } else {
                String::new()
            });
            fields.push(r.net_source.description().to_owned());
            fields.push(r.net_status.label().to_owned());
        }
        if cols.show_threads {
            fields.push(r.threads.to_string());
            fields.push(r.handles.to_string());
        }
        let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
        push_csv_row(&mut out, &refs);
    }
    out
}

pub fn export_services_csv(services: &[&ServiceInfo]) -> String {
    let s = &velt_core::i18n::strings().state;
    let mut out = String::from(UTF8_BOM);
    push_csv_row(
        &mut out,
        &[
            s.csv_col_service_name,
            s.csv_col_display_name,
            "PID",
            s.csv_col_status,
            s.csv_col_start_type,
            s.csv_col_description,
        ],
    );
    for svc in services {
        let pid = svc.pid.map_or_else(String::new, |p| p.to_string());
        push_csv_row(
            &mut out,
            &[
                &svc.name,
                &svc.display_name,
                &pid,
                service_status_label(svc.status),
                service_start_type_label(svc.start_type),
                &svc.description,
            ],
        );
    }
    out
}

pub fn export_startup_csv(items: &[StartupItem]) -> String {
    let i18n = velt_core::i18n::strings();
    let s = &i18n.state;
    let mut out = String::from(UTF8_BOM);
    push_csv_row(
        &mut out,
        &[
            s.csv_col_name,
            s.csv_col_source,
            s.csv_col_status,
            s.csv_col_command,
        ],
    );
    for item in items {
        let state = if item.enabled {
            i18n.common.enabled
        } else {
            i18n.common.disabled
        };
        push_csv_row(
            &mut out,
            &[
                &item.name,
                startup_source_label(item.source),
                state,
                &item.command,
            ],
        );
    }
    out
}

pub fn export_ports_csv(ports: &[&ListeningPort]) -> String {
    let s = &velt_core::i18n::strings().state;
    let mut out = String::from(UTF8_BOM);
    push_csv_row(
        &mut out,
        &[
            s.csv_col_protocol,
            s.csv_col_local_addr,
            s.csv_col_local_port,
            s.csv_col_status,
            "PID",
            s.csv_col_process,
        ],
    );
    for port in ports {
        let proto = port_protocol_label(port);
        let lport = port.local_port.to_string();
        let pid = port.pid.to_string();
        push_csv_row(
            &mut out,
            &[
                proto,
                &port.local_addr,
                &lport,
                port.state,
                &pid,
                &port.process_name,
            ],
        );
    }
    out
}

#[cfg(test)]
mod formula_tests {
    use super::*;

    #[test]
    fn formulas_and_leading_controls_are_neutralized_without_losing_csv_escaping() {
        for field in [
            "=1+1",
            "+cmd",
            "-1",
            "@SUM(A1)",
            "  =1",
            "\t=1",
            "\r=1",
            "\n=1",
            "\u{feff}=1",
        ] {
            let mut out = String::new();
            write_csv_field(&mut out, field);
            assert!(out.starts_with("\"'"));
            assert!(out.ends_with('"'));
        }
        let mut out = String::new();
        write_csv_field(&mut out, "=HYPERLINK(\"x\",\"y\")");
        assert_eq!(out, "\"'=HYPERLINK(\"\"x\"\",\"\"y\"\")\"");
    }

    #[test]
    fn format_process_row_detail_respects_byte_unit() {
        let mut row = ProcessRow::empty_header();
        row.name = "demo.exe".into();
        row.pid = 42;
        row.memory_bytes = 100 * 1024 * 1024;
        row.disk_bytes_per_sec = 10 * 1024 * 1024;
        row.net_bps = 2 * 1024 * 1024;
        let iec = format_process_row_detail_with_unit(&row, velt_core::ByteUnit::BinaryIec);
        let si = format_process_row_detail_with_unit(&row, velt_core::ByteUnit::DecimalSi);
        assert!(iec.contains("MiB"), "expected MiB in {iec}");
        assert!(si.contains("MB"), "expected MB in {si}");
        assert!(!si.contains("MiB"), "did not expect MiB in {si}");
    }
}
