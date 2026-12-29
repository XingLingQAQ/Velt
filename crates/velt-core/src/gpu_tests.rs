//! GPU inventory and telemetry unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;

#[test]
fn process_gpu_sums_contexts_per_engine_and_rejects_npu_luids() {
    let gpu = GpuAdapterInfo {
        name: "GPU".into(),
        luid_high: 1,
        luid_low: 2,
        ..Default::default()
    };
    let mut totals = ProcessEngineTotals::new();
    let mut inst = GpuEngineInstance {
        pid: 42,
        luid_high: 1,
        luid_low: 2,
        phys: 0,
        eng: 0,
        engtype: "3D",
    };
    let gpus = [gpu];
    accumulate_process_engine(&mut totals, &gpus, &inst, 20.0);
    accumulate_process_engine(&mut totals, &gpus, &inst, 30.0);
    inst.eng = 1;
    accumulate_process_engine(&mut totals, &gpus, &inst, 40.0);
    inst.luid_low = 3;
    accumulate_process_engine(&mut totals, &gpus, &inst, 99.0);
    inst.pid = 43;
    accumulate_process_engine(&mut totals, &gpus, &inst, 100.0);
    let (per_pid, engines) = finish_process_engines(totals);
    assert_eq!(per_pid.get(&42), Some(&50.0));
    assert!(!per_pid.contains_key(&43));
    assert_eq!(engines.len(), 2);
    assert!(engines.iter().all(|e| e.luid == (1_u64 << 32) | 2));
}

#[test]
fn npu_registration_and_sampling_survive_missing_gpu_counter() {
    let mut calls = 0;
    let handle = std::ptr::dangling_mut::<c_void>();
    let (gpu, npu) = register_engine_counters(true, |_| {
        calls += 1;
        if calls == 1 {
            std::ptr::null_mut()
        } else {
            handle
        }
    });
    assert!(gpu.is_null());
    assert_eq!(npu, handle);
    assert_eq!(calls, 2);

    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn empty_arr(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        item_count: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        // SAFETY: caller passes a valid writable item_count pointer.
        unsafe {
            *item_count = 0;
        }
        0
    }
    let mut collector = GpuCollector::from_adapters(Vec::new(), Vec::new());
    collector.npu_adapters.push(GpuAdapterInfo {
        name: "NPU".into(),
        luid_low: 1,
        ..Default::default()
    });
    collector.query = handle;
    collector.npu_engine_counter = npu;
    collector.dedicated_mem_counter = handle;
    collector.shared_mem_counter = handle;
    collector.collect_fn = Some(collect);
    collector.get_arr_fn = Some(empty_arr);
    collector.sample();
    assert_eq!(collector.sample().npus.len(), 1);
}

#[test]
fn process_memory_registration_failures_retry_without_readding_successes() {
    thread_local! {
        static ATTEMPTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    unsafe extern "system" fn add(
        _: *mut c_void,
        path: PCWSTR,
        _: usize,
        counter: *mut *mut c_void,
    ) -> u32 {
        // SAFETY: The caller supplies a static terminated path and writable counter slot.
        let dedicated = unsafe { path.to_string() }.unwrap().contains("Dedicated");
        if dedicated {
            let attempt = ATTEMPTS.with(|a| {
                a.set(a.get() + 1);
                a.get()
            });
            if attempt == 1 {
                return 1;
            }
        }
        // SAFETY: The output is writable; these mock handles are never dereferenced.
        unsafe {
            *counter = if dedicated { 1usize } else { 2usize } as *mut c_void;
        }
        0
    }
    unsafe extern "system" fn remove(_: *mut c_void) -> u32 {
        0
    }
    let mut collector = GpuCollector::from_adapters(Vec::new(), Vec::new());
    collector.query = std::ptr::dangling_mut::<c_void>();
    collector.add_counter_fn = Some(add);
    collector.remove_counter_fn = Some(remove);
    collector.set_pid_vram_columns(true, true);
    assert_eq!(collector.proc_vram_mask, 2);
    collector.set_pid_vram_columns(true, true);
    assert_eq!(collector.proc_vram_mask, 3);
    collector.set_pid_vram_columns(true, true);
    ATTEMPTS.with(|a| assert_eq!(a.get(), 2));
    collector.set_pid_vram_columns(false, false);
    assert_eq!(collector.proc_vram_mask, 0);
}

#[test]
fn process_memory_counters_are_independent_and_removed_when_hidden() {
    thread_local! {
        static EVENTS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    unsafe extern "system" fn add(
        _: *mut c_void,
        path: PCWSTR,
        _: usize,
        counter: *mut *mut c_void,
    ) -> u32 {
        // SAFETY: The tested caller passes a static NUL-terminated path and writable counter slot.
        let dedicated = unsafe { path.to_string() }.unwrap().contains("Dedicated");
        EVENTS.with_borrow_mut(|events| {
            events.push(if dedicated {
                "add-dedicated"
            } else {
                "add-shared"
            })
        });
        // SAFETY: counter is the caller's writable output; test handles are never dereferenced.
        unsafe {
            *counter = if dedicated { 1usize } else { 2usize } as *mut c_void;
        }
        0
    }
    unsafe extern "system" fn remove(counter: *mut c_void) -> u32 {
        EVENTS.with_borrow_mut(|events| {
            events.push(if counter as usize == 1 {
                "remove-dedicated"
            } else {
                "remove-shared"
            })
        });
        0
    }
    let mut collector = GpuCollector::from_adapters(Vec::new(), Vec::new());
    collector.query = std::ptr::dangling_mut::<c_void>();
    collector.add_counter_fn = Some(add);
    collector.remove_counter_fn = Some(remove);
    collector.set_pid_vram_columns(true, false);
    assert!(!collector.proc_dedicated_mem_counter.is_null());
    assert!(collector.proc_shared_mem_counter.is_null());
    collector.set_pid_vram_columns(true, false);
    collector.set_pid_vram_columns(false, true);
    assert!(collector.proc_dedicated_mem_counter.is_null());
    assert!(!collector.proc_shared_mem_counter.is_null());
    collector.set_pid_vram_columns(false, false);
    collector.set_pid_vram_columns(true, false);
    collector.set_pid_vram_columns(false, false);
    EVENTS.with_borrow(|events| {
        assert_eq!(
            *events,
            [
                "add-dedicated",
                "remove-dedicated",
                "add-shared",
                "remove-shared",
                "add-dedicated",
                "remove-dedicated",
            ]
        )
    });
}

#[test]
fn gpu_collector_initializes_and_samples_without_panic() {
    let mut gpu = GpuCollector::new();
    let s1 = gpu.sample();
    let s2 = gpu.sample();
    assert!((0.0..=100.0).contains(&s1.utilization_percent));
    assert!((0.0..=100.0).contains(&s2.utilization_percent));
}

#[test]
fn parses_pdh_engine_instance_case_and_leading_zeros() {
    let a =
        parse_gpu_engine_instance("pid_1036_luid_0x00000000_0x00006C88_phys_0_eng_10_engtype_3D")
            .unwrap();
    assert_eq!(a.pid, 1036);
    assert_eq!(a.luid_high, 0);
    assert_eq!(a.luid_low, 0x6C88);
    assert_eq!(a.phys, 0);
    assert_eq!(a.eng, 10);
    assert_eq!(a.engtype, "3D");

    let b =
        parse_gpu_engine_instance("pid_42_luid_0X1_0x6f4bac8f_phys_1_eng_3_engtype_Video_Decode")
            .unwrap();
    assert_eq!(b.pid, 42);
    assert_eq!(b.luid_high, 1);
    assert_eq!(b.luid_low, 0x6f4b_ac8f);
    assert_eq!(b.phys, 1);
    assert_eq!(b.eng, 3);
    assert_eq!(b.engtype, "Video_Decode");

    assert!(parse_gpu_engine_instance("invalid_instance").is_none());
    assert!(parse_gpu_engine_instance("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_").is_none());
}

#[test]
fn parses_pdh_memory_instance() {
    let m = parse_gpu_memory_instance("luid_0x00000000_0x00006C88_phys_0").unwrap();
    assert_eq!(m.luid_high, 0);
    assert_eq!(m.luid_low, 0x6C88);
    assert_eq!(m.phys, 0);
}

#[test]
fn aggregates_dual_gpu_and_multi_engine_like_taskmgr() {
    let target_luid = (0x0, 0x1_A2B3);
    let igpu_luid = "0x00000000_0x00009999";
    let dgpu_luid = "0x00000000_0x0001a2b3";

    let samples = [
        // dGPU: two processes share 3D eng_0 (4.0 + 3.0 = 7.0%)
        (
            &*format!("pid_100_luid_{dgpu_luid}_phys_0_eng_0_engtype_3D"),
            PDH_CSTATUS_VALID_DATA,
            4.0,
        ),
        (
            &*format!("pid_200_luid_{dgpu_luid}_phys_0_eng_0_engtype_3D"),
            PDH_CSTATUS_NEW_DATA,
            3.0,
        ),
        // dGPU: pid 100 also uses Copy eng_1 (2.5%) — should NOT add to 3D's 7.0%
        (
            &*format!("pid_100_luid_{dgpu_luid}_phys_0_eng_1_engtype_Copy"),
            PDH_CSTATUS_VALID_DATA,
            2.5,
        ),
        // iGPU: heavy 85% load on another LUID — must be excluded from dGPU total
        (
            &*format!("pid_300_luid_{igpu_luid}_phys_0_eng_0_engtype_3D"),
            PDH_CSTATUS_VALID_DATA,
            85.0,
        ),
        // Invalid PDH status & negative value — must be ignored
        (
            &*format!("pid_400_luid_{dgpu_luid}_phys_0_eng_0_engtype_3D"),
            0xC000_0BC6,
            99.0,
        ),
        (
            &*format!("pid_401_luid_{dgpu_luid}_phys_0_eng_0_engtype_3D"),
            PDH_CSTATUS_VALID_DATA,
            -5.0,
        ),
    ];

    let refs: Vec<(&str, u32, f64)> = samples.iter().map(|(s, st, v)| (*s, *st, *v)).collect();
    let (total, per_pid) = aggregate_gpu_samples(&refs, target_luid);
    assert!((total - 7.0).abs() < 1e-4, "expected 7.0, got {total}");
    assert!((per_pid[&100] - 4.0).abs() < 1e-4);
    assert!((per_pid[&200] - 3.0).abs() < 1e-4);
    assert!((per_pid[&300] - 85.0).abs() < 1e-4);
    assert!(!per_pid.contains_key(&400));
    assert!(!per_pid.contains_key(&401));
}

#[test]
fn aggregates_vram_by_luid_across_processes() {
    let samples = [
        (
            "luid_0x00000000_0x0001A2B3_phys_0",
            PDH_CSTATUS_VALID_DATA,
            1_500_000_000.0,
        ),
        (
            "luid_0x00000000_0x0001a2b3_phys_1",
            PDH_CSTATUS_NEW_DATA,
            500_000_000.0,
        ),
        (
            "luid_0x00000000_0x00009999_phys_0",
            PDH_CSTATUS_VALID_DATA,
            9_000_000_000.0,
        ),
        ("luid_0x00000000_0x0001a2b3_phys_2", 0xC000_0BC6, 123_456.0),
    ];
    assert_eq!(
        aggregate_vram_samples(&samples, (0, 0x1_A2B3)),
        2_000_000_000
    );
}

#[test]
fn skips_software_and_basic_render_adapters() {
    assert!(is_software_adapter(
        DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32,
        0x10DE,
        0x2800,
        "WARP",
    ));
    assert!(is_software_adapter(0, 0x1414, 0x008c, "Remote Display"));
    assert!(is_software_adapter(
        0,
        0,
        0,
        "Microsoft Basic Render Driver"
    ));
    assert!(!is_software_adapter(
        0,
        0x10DE,
        0x2D18,
        "NVIDIA GeForce RTX 5070 Laptop GPU",
    ));

    let adapters = [
        GpuAdapterInfo {
            name: "AMD Radeon(TM) Graphics".to_owned(),
            vendor_id: 0x1002,
            dedicated_vram_bytes: 512 * 1024 * 1024,
            luid_low: 0x9999,
            ..Default::default()
        },
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 5070 Laptop GPU".to_owned(),
            vendor_id: 0x10DE,
            dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
            luid_low: 0x1_A2B3,
            ..Default::default()
        },
    ];
    let picked = select_primary_gpu(&adapters).unwrap();
    assert_eq!(picked.name, "NVIDIA GeForce RTX 5070 Laptop GPU");
    assert_eq!((picked.luid_high, picked.luid_low), (0, 0x1_A2B3));
}

#[test]
fn classifies_four_gpu_engines_and_assigns_nvml_one_to_one() {
    assert_eq!(classify_engine_bucket("3D"), EngineBucket::ThreeD);
    assert_eq!(classify_engine_bucket("Copy"), EngineBucket::Copy);
    assert_eq!(
        classify_engine_bucket("VideoEncode"),
        EngineBucket::VideoEncode
    );
    assert_eq!(
        classify_engine_bucket("Video_Decode"),
        EngineBucket::VideoDecode
    );

    let devices = [NvmlDevice {
        handle: std::ptr::null_mut(),
        name: "NVIDIA GeForce RTX 4090".to_owned(),
        pci_bus_device: Some((1, 0)),
    }];
    let single_adapter = [GpuAdapterInfo {
        name: "NVIDIA GeForce RTX 4090".to_owned(),
        vendor_id: 0x10DE,
        dedicated_vram_bytes: 24 * 1024 * 1024 * 1024,
        luid_low: 0x1001,
        pci_addr: Some(PciAddress {
            bus: 1,
            device: 0,
            function: 0,
        }),
        ..Default::default()
    }];
    assert_eq!(
        assign_nvml_devices(&single_adapter, &devices),
        vec![Some(0)]
    );

    // Two same-named NVIDIA adapters with different PCI addresses and only one NVML device
    // must never bind the same NVML device twice or guess when PCI is absent.
    let dual_same_name_no_pci = [
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 4090".to_owned(),
            vendor_id: 0x10DE,
            dedicated_vram_bytes: 24 * 1024 * 1024 * 1024,
            luid_low: 0x1001,
            ..Default::default()
        },
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 4090".to_owned(),
            vendor_id: 0x10DE,
            dedicated_vram_bytes: 24 * 1024 * 1024 * 1024,
            luid_low: 0x1002,
            ..Default::default()
        },
    ];
    assert_eq!(
        assign_nvml_devices(&dual_same_name_no_pci, &devices),
        vec![None, None]
    );
}

#[test]
fn deduplicates_gpus_by_luid_and_trusted_pci_without_merging_distinct_cards() {
    let laptop_dgpu_pci = Some(PciAddress {
        bus: 1,
        device: 0,
        function: 0,
    });
    let second_slot_pci = Some(PciAddress {
        bus: 2,
        device: 0,
        function: 0,
    });
    let raw = vec![
        // Real dGPU
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 4070 Laptop GPU".to_owned(),
            vendor_id: 0x10DE,
            device_id: 0x2860,
            subsys_id: 0x1234_5678,
            revision: 0xA1,
            dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
            luid_low: 0x1001,
            pci_addr: laptop_dgpu_pci,
            ..Default::default()
        },
        // Duplicate dGPU with different LUID but identical trusted PCI address
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 4070 Laptop GPU".to_owned(),
            vendor_id: 0x10DE,
            device_id: 0x2860,
            subsys_id: 0x1234_5678,
            revision: 0xA1,
            dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
            luid_low: 0x1002,
            pci_addr: laptop_dgpu_pci,
            ..Default::default()
        },
        // Duplicate exact LUID
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 4070 Laptop GPU".to_owned(),
            vendor_id: 0x10DE,
            device_id: 0x2860,
            subsys_id: 0x1234_5678,
            revision: 0xA1,
            dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
            luid_low: 0x1001,
            ..Default::default()
        },
        // Genuine second identical GPU in another PCI slot (must NOT merge)
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 4070 Laptop GPU".to_owned(),
            vendor_id: 0x10DE,
            device_id: 0x2860,
            subsys_id: 0x1234_5678,
            revision: 0xA1,
            dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
            luid_low: 0x1003,
            pci_addr: second_slot_pci,
            ..Default::default()
        },
        // Integrated GPU with no PCI info (must remain preserved)
        GpuAdapterInfo {
            name: "AMD Radeon(TM) Graphics".to_owned(),
            vendor_id: 0x1002,
            device_id: 0x15BF,
            dedicated_vram_bytes: 512 * 1024 * 1024,
            luid_low: 0x2001,
            ..Default::default()
        },
    ];

    let deduped = deduplicate_gpu_adapters(raw);
    assert_eq!(deduped.len(), 3);
    let first = deduped.iter().find(|g| g.luid_low == 0x1001).unwrap();
    assert_eq!(first.dedicated_vram_bytes, 8 * 1024 * 1024 * 1024);
    assert!(first.matches_luid(0, 0x1001));
    assert!(first.matches_luid(0, 0x1002));
    assert!(!first.matches_luid(0, 0x1003));

    // Alias LUID process engine samples map onto the canonical LUID.
    let mut totals = ProcessEngineTotals::new();
    let alias_inst = GpuEngineInstance {
        pid: 77,
        luid_high: 0,
        luid_low: 0x1002,
        phys: 0,
        eng: 0,
        engtype: "3D",
    };
    accumulate_process_engine(&mut totals, &deduped, &alias_inst, 35.0);
    let (per_pid, engines) = finish_process_engines(totals);
    assert_eq!(per_pid.get(&77), Some(&35.0));
    assert_eq!(engines.len(), 1);
    assert_eq!(engines[0].luid, 0x1001);
}

#[test]
fn identifies_and_separates_npu_from_gpu_list() {
    assert!(is_npu_adapter_name("Intel(R) AI Boost"));
    assert!(is_npu_adapter_name("AMD XDNA NPU"));
    assert!(is_npu_adapter_name("Qualcomm(R) Hexagon(TM) NPU"));
    assert!(!is_npu_adapter_name("NVIDIA GeForce RTX 4090"));
    assert!(!is_npu_adapter_name("AMD Radeon(TM) Graphics"));

    let dxgi = vec![
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 4090".to_owned(),
            vendor_id: 0x10DE,
            dedicated_vram_bytes: 24 * 1024 * 1024 * 1024,
            luid_low: 0x1001,
            ..Default::default()
        },
        GpuAdapterInfo {
            name: "Intel(R) AI Boost".to_owned(),
            vendor_id: 0x8086,
            luid_low: 0x2002,
            ..Default::default()
        },
    ];
    let dxcore_npus = vec![GpuAdapterInfo {
        name: "Intel(R) AI Boost".to_owned(),
        vendor_id: 0x8086,
        luid_low: 0x2002,
        ..Default::default()
    }];
    let (gpus, npus) = split_gpu_and_npu_adapters(dxgi, dxcore_npus);
    assert_eq!(gpus.len(), 1);
    assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 4090");
    assert_eq!(npus.len(), 1);
    assert_eq!(npus[0].name, "Intel(R) AI Boost");
    assert_eq!(npus[0].luid_u64(), 0x2002);
}

#[test]
fn d3dkmt_constants_and_adapter_type_filters_match_wdk() {
    assert_eq!(KMTQAITYPE_ADAPTERADDRESS, 6);
    assert_eq!(KMTQAITYPE_ADAPTERTYPE, 15);

    // Literal WDK _D3DKMT_ADAPTERTYPE bitmask assertions (d3dkmthk.h)
    assert_eq!(D3dkmtAdapterType::RENDER_SUPPORTED, 0x0001);
    assert_eq!(D3dkmtAdapterType::SOFTWARE_DEVICE, 0x0004);
    assert_eq!(D3dkmtAdapterType::INDIRECT_DISPLAY_DEVICE, 0x0040);

    // Real-world hardware masks from Issue #25:
    // NVIDIA GeForce RTX 3050 Ti Laptop GPU (has bit 8 ACGSupported, bit 6 = 0): MUST KEEP
    assert!(!D3dkmtAdapterType { value: 0x2313 }.should_exclude());
    // Intel UHD Graphics (has bit 8 ACGSupported, bit 6 = 0): MUST KEEP
    assert!(!D3dkmtAdapterType { value: 0x232B }.should_exclude());
    // Duplicate Intel UHD Graphics virtual/indirect entry (bit 6 = 1, bit 0 = 0): MUST EXCLUDE
    assert!(D3dkmtAdapterType { value: 0x0342 }.should_exclude());
    // Microsoft Basic Render Driver (bit 2 SoftwareDevice = 1): MUST EXCLUDE
    assert!(D3dkmtAdapterType { value: 0x0105 }.should_exclude());

    // Isolated bit 6 (IndirectDisplayDevice) vs bit 8 (ACGSupported) with RenderSupported = 1
    assert!(!D3dkmtAdapterType { value: 0x0101 }.should_exclude());
    assert!(D3dkmtAdapterType { value: 0x0041 }.should_exclude());
    // HybridDiscrete (bit 4) and HybridIntegrated (bit 5) with RenderSupported = 1: MUST KEEP
    assert!(!D3dkmtAdapterType { value: 0x0011 }.should_exclude());
    assert!(!D3dkmtAdapterType { value: 0x0021 }.should_exclude());
    // Non-render display-only adapter
    assert!(D3dkmtAdapterType { value: 0x0000 }.should_exclude());
    assert!(D3dkmtAdapterType { value: 0x0002 }.should_exclude());

    // Remote DXGI adapter flag (DXGI_ADAPTER_FLAG_REMOTE = 1)
    assert!(is_software_adapter(
        DXGI_ADAPTER_FLAG_REMOTE.0 as u32,
        0x10DE,
        0x2D18,
        "NVIDIA GeForce RTX 5060",
    ));
}

#[test]
fn deduplicate_preserves_igpu_and_distinct_missing_pci_gpus() {
    // iGPU-only with PCI 00:02.0 and 0 dedicated VRAM (UMA) must be preserved with trusted PCI
    let igpu_only = deduplicate_gpu_adapters(vec![GpuAdapterInfo {
        name: "Intel(R) UHD Graphics".to_owned(),
        vendor_id: 0x8086,
        device_id: 0x9A60,
        dedicated_vram_bytes: 0,
        shared_vram_total_bytes: 8 * 1024 * 1024 * 1024,
        luid_low: 0x4001,
        pci_addr: Some(PciAddress {
            bus: 0,
            device: 2,
            function: 0,
        }),
        ..Default::default()
    }]);
    assert_eq!(igpu_only.len(), 1);
    assert!(igpu_only[0].pci_addr.is_some_and(PciAddress::is_trusted));

    // Two identical physical GPUs where one lacks a trusted PCI address must NOT be merged
    let dual_missing_pci = vec![
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 5060".to_owned(),
            vendor_id: 0x10DE,
            device_id: 0x2D05,
            subsys_id: 0x89AB_1043,
            revision: 0xA1,
            dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
            shared_vram_total_bytes: 16 * 1024 * 1024 * 1024,
            luid_low: 0x3001,
            pci_addr: Some(PciAddress {
                bus: 1,
                device: 0,
                function: 0,
            }),
            ..Default::default()
        },
        GpuAdapterInfo {
            name: "NVIDIA GeForce RTX 5060".to_owned(),
            vendor_id: 0x10DE,
            device_id: 0x2D05,
            subsys_id: 0x89AB_1043,
            revision: 0xA1,
            dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
            shared_vram_total_bytes: 16 * 1024 * 1024 * 1024,
            luid_low: 0x3002,
            pci_addr: None,
            ..Default::default()
        },
    ];
    let deduped = deduplicate_gpu_adapters(dual_missing_pci);
    assert_eq!(deduped.len(), 2);
    assert!(deduped.iter().any(|g| g.matches_luid(0, 0x3001)));
    assert!(deduped.iter().any(|g| g.matches_luid(0, 0x3002)));
}

#[test]
fn nvml_assignment_never_overrides_conflicting_pci_addresses() {
    let adapters = vec![GpuAdapterInfo {
        name: "NVIDIA GeForce RTX 4090".to_owned(),
        vendor_id: 0x10DE,
        luid_low: 0x5001,
        pci_addr: Some(PciAddress {
            bus: 1,
            device: 0,
            function: 0,
        }),
        ..Default::default()
    }];
    let devices = vec![NvmlDevice {
        handle: std::ptr::null_mut(),
        name: "NVIDIA GeForce RTX 4090".to_owned(),
        pci_bus_device: Some((2, 0)),
    }];
    let assigned = assign_nvml_devices(&adapters, &devices);
    assert_eq!(assigned, vec![None]);
}

#[test]
fn normalizes_driver_dates_and_formats_d3d12_levels() {
    assert_eq!(
        normalize_driver_date("2-12-2026").as_deref(),
        Some("2026-02-12")
    );
    assert_eq!(
        normalize_driver_date("12/5/2025").as_deref(),
        Some("2025-12-05")
    );
    assert_eq!(
        normalize_driver_date("2026-03-19").as_deref(),
        Some("2026-03-19")
    );
    assert_eq!(normalize_driver_date("invalid"), None);
    assert_eq!(normalize_driver_date("13-01-2026"), None);

    assert_eq!(
        format_d3d12_feature_level(0xc200).as_deref(),
        Some("12 (FL 12.2)")
    );
    assert_eq!(
        format_d3d12_feature_level(0xc100).as_deref(),
        Some("12 (FL 12.1)")
    );
    assert_eq!(format_d3d12_feature_level(0x9100), None);

    let entries = vec![DisplayDriverEntry {
        matching_device_id: "PCI\\VEN_10DE&DEV_2D05&SUBSYS_89AB1043".to_owned(),
        driver_desc: "NVIDIA GeForce RTX 5060".to_owned(),
        driver_version: Some("32.0.15.7242".to_owned()),
        driver_date: Some("2026-02-12".to_owned()),
    }];
    let (ver, date) = match_driver_metadata(&entries, 0x10DE, 0x2D05, 0x89AB_1043, "RTX 5060");
    assert_eq!(ver.as_deref(), Some("32.0.15.7242"));
    assert_eq!(date.as_deref(), Some("2026-02-12"));
}

#[test]
fn gpu_collect_failure_resets_primed_and_marks_pending() {
    unsafe extern "system" fn fail(_: *mut c_void) -> u32 {
        1
    }
    unsafe extern "system" fn succeed(_: *mut c_void) -> u32 {
        0
    }
    let handle = std::ptr::dangling_mut::<c_void>();
    let mut gpu = GpuCollector {
        name: "Test GPU".to_owned(),
        dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
        adapters: vec![GpuAdapterInfo {
            name: "Test GPU".to_owned(),
            ..Default::default()
        }],
        npu_adapters: Vec::new(),
        nvml: None,
        nvml_indices: vec![None],
        adlx: None,
        adlx_indices: vec![None],
        pdh_lib: HMODULE::default(),
        query: handle,
        engine_counter: handle,
        npu_engine_counter: std::ptr::null_mut(),
        dedicated_mem_counter: handle,
        shared_mem_counter: handle,
        proc_dedicated_mem_counter: std::ptr::null_mut(),
        proc_shared_mem_counter: std::ptr::null_mut(),
        proc_vram_mask: 0,
        remove_counter_fn: None,
        add_counter_fn: None,
        collect_fn: Some(fail),
        get_arr_fn: None,
        close_fn: None,
        array_buf: Vec::new(),
        name_buf: String::new(),
        primed: true,
        enum_failed: false,
        last_enum_attempt: None,
        last_init_attempt: Some(Instant::now()),
    };
    let failed = gpu.sample_with_pid_vram(false, false);
    assert!(failed.pending);
    assert!(!gpu.primed);

    // Next collect re-primes and stays pending.
    unsafe extern "system" fn empty_arr(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        item_count: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        // SAFETY: caller passes a valid writable item_count pointer.
        unsafe {
            *item_count = 0;
        }
        0
    }
    gpu.collect_fn = Some(succeed);
    gpu.get_arr_fn = Some(empty_arr);
    let reprime = gpu.sample_with_pid_vram(false, false);
    assert!(reprime.pending);
    assert!(gpu.primed);

    // Following collect succeeds and is no longer pending.
    let ready = gpu.sample_with_pid_vram(false, false);
    assert!(!ready.pending);
}

#[test]
fn gpu_counter_array_format_error_marks_pending_while_empty_array_stays_ready() {
    unsafe extern "system" fn succeed_collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn fail_format(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        _: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        0xC000_0BC6 // PDH_INVALID_DATA
    }
    unsafe extern "system" fn empty_format(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        item_count: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        // SAFETY: caller passes a valid writable item_count pointer.
        unsafe {
            *item_count = 0;
        }
        0
    }
    let handle = std::ptr::dangling_mut::<c_void>();
    let mut gpu = GpuCollector {
        name: "Test GPU".to_owned(),
        dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
        adapters: vec![GpuAdapterInfo {
            name: "Test GPU".to_owned(),
            ..Default::default()
        }],
        npu_adapters: Vec::new(),
        nvml: None,
        nvml_indices: vec![None],
        adlx: None,
        adlx_indices: vec![None],
        pdh_lib: HMODULE::default(),
        query: handle,
        engine_counter: handle,
        npu_engine_counter: std::ptr::null_mut(),
        dedicated_mem_counter: handle,
        shared_mem_counter: handle,
        proc_dedicated_mem_counter: std::ptr::null_mut(),
        proc_shared_mem_counter: std::ptr::null_mut(),
        proc_vram_mask: 0,
        remove_counter_fn: None,
        add_counter_fn: None,
        collect_fn: Some(succeed_collect),
        get_arr_fn: Some(fail_format),
        close_fn: None,
        array_buf: Vec::new(),
        name_buf: String::new(),
        primed: true,
        enum_failed: false,
        last_enum_attempt: None,
        last_init_attempt: Some(Instant::now()),
    };

    let errored = gpu.sample_with_pid_vram(false, false);
    assert!(
        errored.pending,
        "PDH formatting error must mark sample pending instead of 0%"
    );

    gpu.get_arr_fn = Some(empty_format);
    let empty = gpu.sample_with_pid_vram(false, false);
    assert!(
        !empty.pending,
        "genuinely empty counter array should produce a valid 0% sample"
    );
    assert_eq!(empty.utilization_percent, 0.0);

    // Required adapter memory counter formatting error also marks pending.
    gpu.engine_counter = std::ptr::null_mut();
    gpu.dedicated_mem_counter = handle;
    gpu.get_arr_fn = Some(fail_format);
    let mem_errored = gpu.sample_with_pid_vram(false, false);
    assert!(mem_errored.pending);
}

#[test]
fn gpu_proc_vram_format_error_marks_pending_while_empty_array_stays_ready() {
    unsafe extern "system" fn succeed_collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn fail_format(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        _: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        0xC000_0BC6 // PDH_INVALID_DATA
    }
    unsafe extern "system" fn empty_format(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        item_count: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        // SAFETY: caller passes a valid writable item_count pointer.
        unsafe {
            *item_count = 0;
        }
        0
    }
    let handle = std::ptr::dangling_mut::<c_void>();
    let mut gpu = GpuCollector {
        name: "Test GPU".to_owned(),
        dedicated_vram_bytes: 8 * 1024 * 1024 * 1024,
        adapters: vec![GpuAdapterInfo {
            name: "Test GPU".to_owned(),
            ..Default::default()
        }],
        npu_adapters: Vec::new(),
        nvml: None,
        nvml_indices: vec![None],
        adlx: None,
        adlx_indices: vec![None],
        pdh_lib: HMODULE::default(),
        query: handle,
        engine_counter: handle,
        npu_engine_counter: std::ptr::null_mut(),
        dedicated_mem_counter: handle,
        shared_mem_counter: handle,
        proc_dedicated_mem_counter: handle,
        proc_shared_mem_counter: std::ptr::null_mut(),
        proc_vram_mask: 1,
        remove_counter_fn: None,
        add_counter_fn: None,
        collect_fn: Some(succeed_collect),
        get_arr_fn: Some(fail_format),
        close_fn: None,
        array_buf: Vec::new(),
        name_buf: String::new(),
        primed: true,
        enum_failed: false,
        last_enum_attempt: None,
        last_init_attempt: Some(Instant::now()),
    };

    let ded_errored = gpu.sample_with_pid_vram(true, false);
    assert!(
        ded_errored.pending,
        "per-process dedicated VRAM format error must mark sample pending"
    );
    assert!(ded_errored.per_pid_dedicated.is_empty());

    gpu.get_arr_fn = Some(empty_format);
    let ded_empty = gpu.sample_with_pid_vram(true, false);
    assert!(
        !ded_empty.pending,
        "genuinely empty per-process dedicated VRAM array should stay ready"
    );
    assert!(ded_empty.per_pid_dedicated.is_empty());

    gpu.proc_dedicated_mem_counter = std::ptr::null_mut();
    gpu.proc_shared_mem_counter = handle;
    gpu.proc_vram_mask = 2;
    gpu.get_arr_fn = Some(fail_format);
    let shared_errored = gpu.sample_with_pid_vram(false, true);
    assert!(
        shared_errored.pending,
        "per-process shared VRAM format error must mark sample pending"
    );
    assert!(shared_errored.per_pid_shared.is_empty());
}

#[test]
fn null_counter_handle_returns_none_and_pending() {
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    let mut gpu = GpuCollector {
        pdh_lib: HMODULE::default(),
        query: std::ptr::dangling_mut::<c_void>(),
        engine_counter: std::ptr::null_mut(),
        npu_engine_counter: std::ptr::null_mut(),
        dedicated_mem_counter: std::ptr::dangling_mut::<c_void>(),
        shared_mem_counter: std::ptr::dangling_mut::<c_void>(),
        proc_dedicated_mem_counter: std::ptr::null_mut(),
        proc_shared_mem_counter: std::ptr::null_mut(),
        proc_vram_mask: 0,
        add_counter_fn: None,
        remove_counter_fn: None,
        collect_fn: Some(collect),
        get_arr_fn: None,
        close_fn: None,
        primed: true,
        array_buf: Vec::new(),
        name_buf: String::new(),
        name: "Test GPU".to_owned(),
        dedicated_vram_bytes: 0,
        adapters: vec![GpuAdapterInfo {
            luid_high: 0,
            luid_low: 1,
            name: "Test GPU".to_owned(),
            ..Default::default()
        }],
        npu_adapters: Vec::new(),
        nvml: None,
        nvml_indices: Vec::new(),
        adlx: None,
        adlx_indices: Vec::new(),
        enum_failed: false,
        last_enum_attempt: None,
        last_init_attempt: Some(Instant::now()),
    };
    assert!(gpu.read_counter_array(std::ptr::null_mut()).is_none());
    assert!(gpu.sample().pending);
}

#[test]
fn all_invalid_engine_instances_mark_sample_pending() {
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn invalid_engine_item(
        _: *mut c_void,
        _: u32,
        buf_size: *mut u32,
        item_count: *mut u32,
        buf: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        let needed = size_of::<PdhFmtCounterValueItemW>() as u32;
        // SAFETY: caller passes valid out pointers and buffer when buf_size >= needed.
        unsafe {
            if *buf_size < needed || buf.is_null() {
                *buf_size = needed;
                return PDH_MORE_DATA;
            }
            (*buf).name = std::ptr::null();
            (*buf).fmt_value = PdhFmtCounterValue {
                status: 0,
                double_value: 42.0,
            };
            *item_count = 1;
            *buf_size = needed;
        }
        0
    }
    let handle = std::ptr::dangling_mut::<c_void>();
    let mut gpu = GpuCollector {
        pdh_lib: HMODULE::default(),
        query: handle,
        engine_counter: handle,
        npu_engine_counter: std::ptr::null_mut(),
        dedicated_mem_counter: handle,
        shared_mem_counter: handle,
        proc_dedicated_mem_counter: std::ptr::null_mut(),
        proc_shared_mem_counter: std::ptr::null_mut(),
        proc_vram_mask: 0,
        add_counter_fn: None,
        remove_counter_fn: None,
        collect_fn: Some(collect),
        get_arr_fn: Some(invalid_engine_item),
        close_fn: None,
        primed: true,
        array_buf: vec![0u8; 256],
        name_buf: String::new(),
        name: "Test GPU".to_owned(),
        dedicated_vram_bytes: 0,
        adapters: vec![GpuAdapterInfo {
            luid_high: 0,
            luid_low: 1,
            name: "Test GPU".to_owned(),
            ..Default::default()
        }],
        npu_adapters: Vec::new(),
        nvml: None,
        nvml_indices: Vec::new(),
        adlx: None,
        adlx_indices: Vec::new(),
        enum_failed: false,
        last_enum_attempt: None,
        last_init_attempt: Some(Instant::now()),
    };
    let sample = gpu.sample();
    assert!(
        sample.pending,
        "all-invalid engine items must not publish as valid 0%"
    );
}

#[test]
fn all_invalid_npu_instances_with_valid_gpu_mark_sample_pending() {
    const VALID_GPU_NAME: [u16; 46] = [
        b'p' as u16,
        b'i' as u16,
        b'd' as u16,
        b'_' as u16,
        b'1' as u16,
        b'_' as u16,
        b'l' as u16,
        b'u' as u16,
        b'i' as u16,
        b'd' as u16,
        b'_' as u16,
        b'0' as u16,
        b'x' as u16,
        b'0' as u16,
        b'_' as u16,
        b'0' as u16,
        b'x' as u16,
        b'1' as u16,
        b'_' as u16,
        b'p' as u16,
        b'h' as u16,
        b'y' as u16,
        b's' as u16,
        b'_' as u16,
        b'0' as u16,
        b'_' as u16,
        b'e' as u16,
        b'n' as u16,
        b'g' as u16,
        b'_' as u16,
        b'0' as u16,
        b'_' as u16,
        b'e' as u16,
        b'n' as u16,
        b'g' as u16,
        b't' as u16,
        b'y' as u16,
        b'p' as u16,
        b'e' as u16,
        b'_' as u16,
        b'3' as u16,
        b'D' as u16,
        0,
        0,
        0,
        0,
    ];
    static NPU_SENTINEL: u8 = 0;
    let npu_handle = std::ptr::addr_of!(NPU_SENTINEL).cast_mut().cast::<c_void>();
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn gpu_valid_npu_invalid(
        counter: *mut c_void,
        _: u32,
        buf_size: *mut u32,
        item_count: *mut u32,
        buf: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        let needed = size_of::<PdhFmtCounterValueItemW>() as u32;
        // SAFETY: caller passes valid out pointers and buffer when buf_size >= needed.
        unsafe {
            if *buf_size < needed || buf.is_null() {
                *buf_size = needed;
                return PDH_MORE_DATA;
            }
            if counter == std::ptr::addr_of!(NPU_SENTINEL).cast_mut().cast::<c_void>() {
                (*buf).name = std::ptr::null();
                (*buf).fmt_value = PdhFmtCounterValue {
                    status: 0,
                    double_value: 0.0,
                };
            } else {
                (*buf).name = VALID_GPU_NAME.as_ptr();
                (*buf).fmt_value = PdhFmtCounterValue {
                    status: 0,
                    double_value: 25.0,
                };
            }
            *item_count = 1;
            *buf_size = needed;
        }
        0
    }
    let handle = std::ptr::dangling_mut::<c_void>();
    let mut gpu = GpuCollector {
        pdh_lib: HMODULE::default(),
        query: handle,
        engine_counter: handle,
        npu_engine_counter: npu_handle,
        dedicated_mem_counter: handle,
        shared_mem_counter: handle,
        proc_dedicated_mem_counter: std::ptr::null_mut(),
        proc_shared_mem_counter: std::ptr::null_mut(),
        proc_vram_mask: 0,
        add_counter_fn: None,
        remove_counter_fn: None,
        collect_fn: Some(collect),
        get_arr_fn: Some(gpu_valid_npu_invalid),
        close_fn: None,
        primed: true,
        array_buf: vec![0u8; 256],
        name_buf: String::new(),
        name: "Test GPU".to_owned(),
        dedicated_vram_bytes: 0,
        adapters: vec![GpuAdapterInfo {
            luid_high: 0,
            luid_low: 1,
            name: "Test GPU".to_owned(),
            ..Default::default()
        }],
        npu_adapters: vec![GpuAdapterInfo {
            luid_high: 0,
            luid_low: 2,
            name: "Test NPU".to_owned(),
            ..Default::default()
        }],
        nvml: None,
        nvml_indices: Vec::new(),
        adlx: None,
        adlx_indices: Vec::new(),
        enum_failed: false,
        last_enum_attempt: None,
        last_init_attempt: Some(Instant::now()),
    };
    assert!(
        gpu.sample().pending,
        "all-invalid NPU items must mark sample pending even when GPU engine items are valid"
    );
}
