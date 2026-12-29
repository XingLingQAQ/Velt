//! Velt+ IPC protocol unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;

#[test]
fn ipc_request_and_response_codec_round_trips_all_variants() {
    let requests = [
        PlusRequest::Ping,
        PlusRequest::ExecuteMemoryList(MemoryListCommand::PurgeStandbyList),
        PlusRequest::EnumerateDrivers {
            verify_signatures: true,
        },
        PlusRequest::QueryPoolTags,
        PlusRequest::QueryBigPools,
        PlusRequest::QueryProcessProtection {
            pid: 4242,
            expected_create_time: Some(133_000_000_000_000_000),
        },
        PlusRequest::EnumerateHandles {
            filter_pid: Some(1234),
        },
        PlusRequest::EnumerateHandles { filter_pid: None },
        PlusRequest::QueryProcessCreateTime { pid: 5555 },
        PlusRequest::CloseRemoteHandle {
            pid: 99,
            handle_value: 0x1a4,
            expected_create_time: 133_000_000_000_000_000,
            expected_object_address: 0xffff_aa00_1234_5678,
            expected_object_type_index: 37,
        },
        PlusRequest::ListProcessPrivileges {
            pid: 500,
            expected_create_time: Some(133_000_000_000_000_000),
        },
        PlusRequest::SetProcessPrivilege {
            pid: 500,
            expected_create_time: 133_000_000_000_000_000,
            name: "SeDebugPrivilege".into(),
            enabled: true,
        },
        PlusRequest::LaunchElevated {
            identity: ElevatedIdentity::TrustedInstaller,
            exe_path: r"C:\Windows\System32\cmd.exe".into(),
            args: "/c whoami".into(),
        },
        PlusRequest::StartEtwDiag {
            flags: 0x07,
            watchdog_timeout_ms: 30_000,
        },
        PlusRequest::SnapshotEtwDiag,
        PlusRequest::StopEtwDiag,
        PlusRequest::QueryHardwareSensors,
        PlusRequest::QueryDiskSmart { drive_index: 0 },
        PlusRequest::QueryServiceBuild,
    ];
    for req in requests {
        let bytes = encode_request(&req).unwrap();
        assert_eq!(decode_request(&bytes).unwrap(), req);

        // Trailing garbage must be rejected.
        let mut with_trailing = bytes;
        with_trailing.push(0xAA);
        assert!(decode_request(&with_trailing).is_err());
    }

    let responses = [
        PlusResponse::Pong {
            protocol_version: PLUS_PROTOCOL_VERSION,
            service_pid: 777,
        },
        PlusResponse::Ok,
        PlusResponse::Protection(ProcessProtectionInfo::from_raw(0x61)),
        PlusResponse::CreateTime(133_123_456_789_000_000),
        PlusResponse::Launched { pid: 8888 },
        PlusResponse::EtwDiag(EtwDiagSnapshot {
            active: true,
            active_flags: 0x03,
            window_ms: 1000,
            total_events: 42,
            events_lost: 0,
            dpc_isr_top: vec![DriverLatencyEntry {
                driver_name: "nvlddmkm.sys".into(),
                routine_address: 0xffff_f800_1234_5678,
                dpc_count: 5,
                dpc_total_us: 1200,
                dpc_max_us: 400,
                isr_count: 1,
                isr_total_us: 50,
                isr_max_us: 50,
            }],
            process_activity_top: vec![ProcessEtwActivity {
                pid: 1234,
                context_switches: 99,
                hard_faults: 2,
                file_ops: 10,
                registry_ops: 5,
                net_bytes: 4096,
                profile_samples: 3,
            }],
            recent_process_events: vec![ProcessLifecycleEvent {
                timestamp_100ns: 133_000_000,
                pid: 4321,
                parent_pid: 1234,
                is_start: true,
                image_name: "cmd.exe".into(),
            }],
        }),
        PlusResponse::HardwareSensors(HardwareSensorSnapshot {
            pawnio: PawnIoStatus {
                installed: true,
                driver_running: true,
                version: Some(0x0002_0200),
                library_path: Some(r"C:\Program Files\PawnIO\PawnIOLib.dll".into()),
                detail: "PawnIO ready (v2.2.0)".into(),
            },
            vendor_gpus: vec![VendorGpuSensorReading {
                vendor: GpuSensorVendor::AmdAdl2,
                adapter_index: 0,
                name: "AMD Radeon RX 7900 XTX".into(),
                pci_bus: Some(3),
                pci_device: Some(0),
                pci_function: Some(0),
                temperature_celsius: Some(61),
                hotspot_celsius: Some(74),
                gfx_clock_mhz: Some(2450),
                mem_clock_mhz: Some(1250),
                power_mw: Some(295_000),
                fan_rpm: Some(1650),
                fan_percent: Some(48),
                gpu_activity_percent: Some(88),
            }],
        }),
        PlusResponse::DiskSmart(DiskSmartHealth {
            drive_index: 0,
            model: "Samsung SSD 990 PRO".into(),
            protocol: DiskBusProtocol::Nvme,
            status: SmartHealthStatus::Healthy,
            status_detail: "OK".into(),
            remaining_life_percent: Some(98),
            temperature_celsius: Some(41),
            power_on_hours: Some(1200),
            power_cycles: Some(85),
            data_read_bytes: Some(10_000_000_000),
            data_written_bytes: Some(8_000_000_000),
            media_errors: Some(0),
        }),
        PlusResponse::ServiceBuild {
            fingerprint: 0x1234_5678_9abc_def0,
        },
        PlusResponse::Error {
            code: 5,
            message: "access denied".into(),
        },
    ];
    for resp in responses {
        let bytes = encode_response(&resp).unwrap();
        assert_eq!(decode_response(&bytes).unwrap(), resp);
    }
}

#[test]
fn decoder_rejects_inflated_item_counts() {
    let mut enc = Encoder::new(64);
    enc.u8(PLUS_PROTOCOL_VERSION).unwrap();
    enc.u8(8).unwrap(); // Privileges
    enc.u32(100_000).unwrap();
    assert!(decode_response(&enc.finish()).is_err());
}

#[test]
fn read_only_policy_restricts_sensitive_and_mutating_requests() {
    assert!(PlusRequest::Ping.is_read_only());
    assert!(PlusRequest::QueryPoolTags.is_read_only());
    assert!(
        PlusRequest::QueryProcessProtection {
            pid: 100,
            expected_create_time: None,
        }
        .is_read_only()
    );
    assert!(PlusRequest::QueryHardwareSensors.is_read_only());
    assert!(PlusRequest::QueryDiskSmart { drive_index: 0 }.is_read_only());
    assert!(PlusRequest::QueryServiceBuild.is_read_only());
    assert!(PlusRequest::QueryServiceBuild.is_allowed_on_interactive_pipe());
    // Admin-scoped diagnostics & kernel-address queries must stay on the Admin pipe.
    assert!(
        !PlusRequest::EnumerateDrivers {
            verify_signatures: false
        }
        .is_read_only()
    );
    assert!(!PlusRequest::QueryBigPools.is_read_only());
    assert!(!PlusRequest::EnumerateHandles { filter_pid: None }.is_read_only());
    assert!(!PlusRequest::QueryProcessCreateTime { pid: 100 }.is_read_only());
    assert!(
        !PlusRequest::ListProcessPrivileges {
            pid: 100,
            expected_create_time: None,
        }
        .is_read_only()
    );
    assert!(
        !PlusRequest::StartEtwDiag {
            flags: 1,
            watchdog_timeout_ms: 30_000,
        }
        .is_read_only()
    );
    assert!(!PlusRequest::SnapshotEtwDiag.is_read_only());
    assert!(!PlusRequest::StopEtwDiag.is_read_only());
    // ETW diagnostics are explicitly allowed on the interactive pipe for non-elevated Velt+.
    assert!(
        PlusRequest::StartEtwDiag {
            flags: 1,
            watchdog_timeout_ms: 30_000,
        }
        .is_allowed_on_interactive_pipe()
    );
    assert!(PlusRequest::SnapshotEtwDiag.is_allowed_on_interactive_pipe());
    assert!(PlusRequest::StopEtwDiag.is_allowed_on_interactive_pipe());
    assert!(PlusRequest::Ping.is_allowed_on_interactive_pipe());
    assert!(PlusRequest::QueryHardwareSensors.is_allowed_on_interactive_pipe());
    assert!(
        !PlusRequest::EnumerateDrivers {
            verify_signatures: false
        }
        .is_allowed_on_interactive_pipe()
    );
    assert!(!PlusRequest::QueryBigPools.is_allowed_on_interactive_pipe());
    assert!(!PlusRequest::EnumerateHandles { filter_pid: None }.is_allowed_on_interactive_pipe());
    assert!(
        !PlusRequest::ListProcessPrivileges {
            pid: 100,
            expected_create_time: None,
        }
        .is_allowed_on_interactive_pipe()
    );
    assert!(!PlusRequest::QueryProcessCreateTime { pid: 100 }.is_allowed_on_interactive_pipe());
    // Mutating & elevated operations must stay on the Admin pipe.
    assert!(!PlusRequest::ExecuteMemoryList(MemoryListCommand::EmptyWorkingSets).is_read_only());
    assert!(
        !PlusRequest::CloseRemoteHandle {
            pid: 100,
            handle_value: 4,
            expected_create_time: 1,
            expected_object_address: 0xffff_1000,
            expected_object_type_index: 37,
        }
        .is_read_only()
    );
    assert!(
        !PlusRequest::SetProcessPrivilege {
            pid: 100,
            expected_create_time: 1,
            name: "SeDebugPrivilege".into(),
            enabled: true,
        }
        .is_read_only()
    );
    assert!(
        !PlusRequest::LaunchElevated {
            identity: ElevatedIdentity::System,
            exe_path: "cmd.exe".into(),
            args: String::new(),
        }
        .is_read_only()
    );
}

#[test]
fn live_named_pipe_server_and_client_round_trip() {
    let pipe_name = format!(r"\\.\pipe\VeltPlusTestPipe_{}", std::process::id());
    let stop = Arc::new(AtomicBool::new(false));
    let server = Arc::new(
        PlusPipeServer::with_mode(pipe_name.clone(), stop, PipeAccessMode::TestDefault).unwrap(),
    );
    let server_bg = Arc::clone(&server);

    let handle = thread::spawn(move || server_bg.run());

    let client = PlusClient::with_pipe_name(&pipe_name);
    let mut pong = None;
    for _ in 0..40 {
        if let Ok(resp) = client.request(&PlusRequest::Ping) {
            pong = Some(resp);
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    assert_eq!(
        pong,
        Some(PlusResponse::Pong {
            protocol_version: PLUS_PROTOCOL_VERSION,
            service_pid: std::process::id(),
        })
    );

    let prot = client
        .request(&PlusRequest::QueryProcessProtection {
            pid: std::process::id(),
            expected_create_time: None,
        })
        .unwrap();
    assert!(matches!(prot, PlusResponse::Protection(_)));

    let ct = client
        .request(&PlusRequest::QueryProcessCreateTime {
            pid: std::process::id(),
        })
        .unwrap();
    assert!(matches!(ct, PlusResponse::CreateTime(v) if v > 0));

    server.signal_stop();
    assert!(handle.join().unwrap().is_ok());
}

#[test]
fn interactive_pipe_serves_sanitized_etw_diag_and_blocks_admin_queries() {
    let pipe_name = format!(
        r"\\.\pipe\VeltPlusTestInteractivePipe_{}",
        std::process::id()
    );
    let stop = Arc::new(AtomicBool::new(false));
    let server = Arc::new(
        PlusPipeServer::with_mode(pipe_name.clone(), stop, PipeAccessMode::ReadOnlyInteractive)
            .unwrap(),
    );
    let server_bg = Arc::clone(&server);
    let handle = thread::spawn(move || server_bg.run());

    let client = PlusClient::with_pipe_name(&pipe_name);
    let mut ready = false;
    for _ in 0..40 {
        if client.request(&PlusRequest::Ping).is_ok() {
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert!(ready, "interactive pipe server did not become ready");

    // Non-elevated Velt+ clients can control the sanitized ETW diagnostics session.
    let start = client
        .request(&PlusRequest::StartEtwDiag {
            flags: crate::plus::etw_diag::flags::DPC,
            watchdog_timeout_ms: crate::plus::DEFAULT_WATCHDOG_TIMEOUT_MS,
        })
        .unwrap();
    match start {
        PlusResponse::Error { message, .. } => {
            // Running tests are usually non-elevated; the request must reach dispatch
            // (not be rejected by the interactive pipe policy), so any error is an ETW
            // privilege/start error rather than the read-only pipe rejection.
            assert!(
                !message.contains("Read-only pipe only allows"),
                "interactive pipe must not reject ETW control: {message}"
            );
        }
        PlusResponse::Ok => {}
        other => panic!("unexpected StartEtwDiag response: {other:?}"),
    }
    let snap = client.request(&PlusRequest::SnapshotEtwDiag).unwrap();
    assert!(matches!(snap, PlusResponse::EtwDiag(_)));
    let build = client.request(&PlusRequest::QueryServiceBuild).unwrap();
    assert!(matches!(build, PlusResponse::ServiceBuild { .. }));
    let stop_resp = client.request(&PlusRequest::StopEtwDiag).unwrap();
    assert_eq!(stop_resp, PlusResponse::Ok);

    // Admin-only queries remain blocked on the interactive pipe.
    let denied = client
        .request(&PlusRequest::QueryProcessCreateTime { pid: 4 })
        .unwrap();
    assert!(matches!(
        denied,
        PlusResponse::Error { code, .. } if code == ERROR_ACCESS_DENIED.0
    ));

    server.signal_stop();
    assert!(handle.join().unwrap().is_ok());
}

#[test]
fn executable_fingerprint_identifies_running_build() {
    let first = current_executable_fingerprint().expect("current_exe should be hashable");
    let second = current_executable_fingerprint().expect("current_exe should be hashable");
    assert_eq!(first, second);
    assert_ne!(first, 0);
    let captured = capture_service_build_fingerprint();
    assert_eq!(captured, first);
    assert!(matches!(
        dispatch_request(PlusRequest::QueryServiceBuild),
        PlusResponse::ServiceBuild { fingerprint } if fingerprint == first
    ));
}
