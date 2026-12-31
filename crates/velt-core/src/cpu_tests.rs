//! CPU usage and sampler unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;

fn test_cpu_collector() -> CpuCollector {
    CpuCollector {
        pdh_lib: HMODULE::default(),
        query: std::ptr::dangling_mut::<c_void>(),
        time_counter: std::ptr::null_mut(),
        utility_counter: std::ptr::null_mut(),
        perf_counter: std::ptr::null_mut(),
        perf_total_counter: std::ptr::null_mut(),
        freq_counter: std::ptr::null_mut(),
        ppm: PpmFrequencyTracker::disabled(),
        use_utility: false,
        add_fn: None,
        collect_fn: None,
        get_val_fn: None,
        get_array_fn: None,
        remove_fn: None,
        close_fn: None,
        perf_array_buf: Vec::new(),
        last_topology: None,
        last_references: None,
        power_snapshot_override: Some(CpuPowerSnapshot::default()),
        single_group_override: Some(true),
        primed: true,
        pdh_state: CpuPdhState::default(),
        last_init_attempt: Some(Instant::now()),
        consecutive_collect_failures: 0,
        time_fail_streak: 0,
        utility_fail_streak: 0,
        perf_array_fail_streak: 0,
        perf_total_fail_streak: 0,
        freq_fail_streak: 0,
        time_use_zero_total: false,
        utility_use_zero_total: false,
        perf_total_use_zero_total: false,
        freq_use_zero_total: false,
        last_per_proc_nodata: false,
        last_total_perf_nodata: false,
    }
}

fn snapshot_from_refs(
    refs: Option<CpuFrequencyReferences>,
    reported_current_mhz: Option<u32>,
) -> CpuPowerSnapshot {
    let topology = refs.as_ref().and_then(ActiveCpuTopology::from_references);
    CpuPowerSnapshot {
        topology,
        references: refs,
        reported_current_mhz,
    }
}

fn write_pdh_array(
    entries: &[(&str, u32, f64)],
    buffer_size: *mut u32,
    item_count: *mut u32,
    items: *mut PdhFmtCounterValueItemW,
) -> u32 {
    let item_size = size_of::<PdhFmtCounterValueItemW>();
    let items_bytes = entries.len() * item_size;
    let strings_u16: Vec<Vec<u16>> = entries
        .iter()
        .map(|(name, _, _)| name.encode_utf16().chain(std::iter::once(0)).collect())
        .collect();
    let strings_bytes: usize = strings_u16.iter().map(|s| s.len() * size_of::<u16>()).sum();
    let needed = (items_bytes + strings_bytes) as u32;

    // SAFETY: caller provides writable buffer_size and item_count pointers.
    unsafe {
        if items.is_null() || *buffer_size < needed {
            *buffer_size = needed;
            *item_count = 0;
            return PDH_MORE_DATA;
        }
        let base = items.cast::<u8>();
        let mut str_offset = items_bytes;
        for (idx, (_, status, val)) in entries.iter().enumerate() {
            let str_ptr = base.add(str_offset).cast::<u16>();
            let units = &strings_u16[idx];
            std::ptr::copy_nonoverlapping(units.as_ptr(), str_ptr, units.len());
            *items.add(idx) = PdhFmtCounterValueItemW {
                name: str_ptr,
                value: PdhFmtCounterValue {
                    status: *status,
                    double_value: *val,
                },
            };
            str_offset += units.len() * size_of::<u16>();
        }
        *buffer_size = needed;
        *item_count = entries.len() as u32;
        0
    }
}

#[test]
fn utility_setting_survives_deferred_initialization() -> Result<(), crate::CoreError> {
    let mut collector = crate::SystemCollector::new_fast()?;
    collector.set_cpu_use_utility(true);
    assert!(collector.cpu.is_none());
    collector.init_telemetry();
    assert!(collector.cpu.as_ref().is_some_and(|c| c.use_utility));
    collector.set_cpu_use_utility(false);
    assert!(collector.cpu.as_ref().is_some_and(|c| !c.use_utility));
    Ok(())
}

#[test]
fn issue37_per_processor_perf_overrides_frozen_ppm_current_and_frequency() {
    assert_eq!(size_of::<PdhFmtCounterValue>(), 16);
    assert_eq!(size_of::<PdhFmtCounterValueItemW>(), 24);

    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        flags: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            match *(counter.cast::<u8>()) {
                1 => (*value).double_value = 35.0,
                2 => {
                    assert_eq!(flags, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100);
                    (*value).double_value = 110.8;
                }
                3 => (*value).double_value = 4700.0,
                _ => unreachable!(),
            }
        }
        0
    }
    unsafe extern "system" fn read_arr(
        _counter: *mut c_void,
        flags: u32,
        buffer_size: *mut u32,
        item_count: *mut u32,
        items: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        assert_eq!(flags, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100);
        let entries = [
            ("_Total", 0, 110.8),
            ("0,_Total", 0, 110.8),
            ("0,0", 0, 110.8),
            ("0,1", 0, 110.8),
        ];
        write_pdh_array(&entries, buffer_size, item_count, items)
    }

    let refs = CpuFrequencyReferences::from_entries([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            4700,
        ),
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            4700,
        ),
    ])
    .unwrap();
    let mut tags = [1u8, 2, 3, 4];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.perf_total_counter = (&raw mut tags[1]).cast();
    cpu.freq_counter = (&raw mut tags[2]).cast();
    cpu.perf_counter = (&raw mut tags[3]).cast();
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    cpu.get_array_fn = Some(read_arr);
    // Frozen OS-reported CurrentMhz = 4700
    cpu.power_snapshot_override = Some(snapshot_from_refs(Some(refs), Some(4700)));

    let sample = cpu.sample(4700, Some(30.0));
    assert_eq!(sample.live_mhz, 5208);
    assert!(sample.cpu_mhz_is_live);

    // Priority resolution unit check: per-core beats PPM=4700, CurrentMhz=4700, Freq=4700.
    let resolved = resolve_cpu_frequency(
        Some(5208),
        Some(5208),
        Some(4700),
        Some(4700),
        Some(4700),
        4700,
    );
    assert_eq!(resolved.mhz, 5208);
    assert_eq!(
        resolved.source,
        CpuFrequencySource::PdhPerProcessorPerformance
    );
}

#[test]
fn issue37_homogeneous_total_fallback_and_hybrid_rejection() {
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        flags: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            match *(counter.cast::<u8>()) {
                1 => (*value).double_value = 25.0,
                2 => {
                    assert_eq!(flags, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100);
                    (*value).double_value = 110.8;
                }
                3 => (*value).double_value = 4700.0,
                _ => unreachable!(),
            }
        }
        0
    }
    unsafe extern "system" fn failing_arr(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        _: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        1
    }

    // Homogeneous 16-thread 9800X3D: per-core array fails -> _Total * 4700 = 5208 MHz.
    let homo_refs = CpuFrequencyReferences::from_entries((0..16u8).map(|p| {
        (
            CpuId {
                group: 0,
                processor: p,
            },
            4700,
        )
    }))
    .unwrap();
    assert_eq!(homo_refs.common_mhz, Some(4700));

    let mut tags = [1u8, 2, 3, 4];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.perf_total_counter = (&raw mut tags[1]).cast();
    cpu.freq_counter = (&raw mut tags[2]).cast();
    cpu.perf_counter = (&raw mut tags[3]).cast();
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    cpu.get_array_fn = Some(failing_arr);
    cpu.power_snapshot_override = Some(snapshot_from_refs(Some(homo_refs), Some(4700)));
    assert_eq!(cpu.sample(4700, Some(25.0)).live_mhz, 5208);

    // Hybrid P/E CPU: common_mhz is None -> MUST NOT approximate via _Total * avg_ref.
    let hybrid_refs = CpuFrequencyReferences::from_entries([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            3000,
        ),
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            2000,
        ),
    ])
    .unwrap();
    assert_eq!(hybrid_refs.common_mhz, None);
    cpu.power_snapshot_override = Some(snapshot_from_refs(Some(hybrid_refs), None));
    // Topology change from 16 LPs -> 2 LPs triggers PDH re-prime on first tick,
    // then falls back to PDH Frequency (4700) rather than bogus _Total * 2500 (2770).
    let reprime = cpu.sample(2500, Some(25.0));
    assert_eq!(reprime.live_mhz, 2500);
    assert!(!reprime.cpu_mhz_is_live);
    assert_eq!(cpu.sample(2500, Some(25.0)).live_mhz, 4700);
}

#[test]
fn issue34_hybrid_per_processor_math_and_multi_group_matching() {
    // 12 P-threads (2600 * 200% = 5200) + 8 E-threads (2100 * 200% = 4200) => 4800 MHz.
    let mut ref_entries = Vec::new();
    let mut samples = Vec::new();
    for p in 0..12u8 {
        let id = CpuId {
            group: 0,
            processor: p,
        };
        ref_entries.push((id, 2600));
        samples.push((id, 200.0));
    }
    for e in 12..20u8 {
        let id = CpuId {
            group: 0,
            processor: e,
        };
        ref_entries.push((id, 2100));
        samples.push((id, 200.0));
    }
    let refs = CpuFrequencyReferences::from_entries(ref_entries).unwrap();
    assert_eq!(compute_per_processor_perf_mhz(&samples, &refs), Some(4800));

    // Different performance percentages: mean(3000*150%, 2000*200%) = 4250, NOT 2500*175%=4375.
    let diff_refs = CpuFrequencyReferences::from_entries([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            3000,
        ),
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            2000,
        ),
    ])
    .unwrap();
    let diff_samples = [
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            200.0,
        ), // scrambled order
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            150.0,
        ),
    ];
    assert_eq!(
        compute_per_processor_perf_mhz(&diff_samples, &diff_refs),
        Some(4250)
    );

    // Multi-group (>64 LP): scrambled "1,0", "0,63", "0,0"
    let mg_refs = CpuFrequencyReferences::from_entries([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            3200,
        ),
        (
            CpuId {
                group: 0,
                processor: 63,
            },
            3200,
        ),
        (
            CpuId {
                group: 1,
                processor: 0,
            },
            3200,
        ),
    ])
    .unwrap();
    let mg_samples = [
        (
            CpuId {
                group: 1,
                processor: 0,
            },
            170.0,
        ),
        (
            CpuId {
                group: 0,
                processor: 63,
            },
            170.0,
        ),
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            170.0,
        ),
    ];
    assert_eq!(
        compute_per_processor_perf_mhz(&mg_samples, &mg_refs),
        Some(5440)
    );
}

#[test]
fn instance_parsing_zero_handling_and_edge_cases() {
    assert_eq!(
        parse_processor_instance_name("0,0"),
        Some(CpuId {
            group: 0,
            processor: 0
        })
    );
    assert_eq!(
        parse_processor_instance_name("1,63"),
        Some(CpuId {
            group: 1,
            processor: 63
        })
    );
    assert_eq!(parse_processor_instance_name("_Total"), None);
    assert_eq!(parse_processor_instance_name("0,_Total"), None);
    assert_eq!(parse_processor_instance_name("0,1,2"), None);
    assert_eq!(parse_processor_instance_name("0,-1"), None);
    assert_eq!(parse_processor_instance_name("0, 1"), None);
    assert!(is_processor_aggregate_instance("_Total"));
    assert!(is_processor_aggregate_instance("1,_Total"));
    assert!(!is_processor_aggregate_instance("0,1"));

    let refs = CpuFrequencyReferences::from_entries([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            4000,
        ),
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            4000,
        ),
    ])
    .unwrap();

    // Valid zero on one core stays in denominator: (4000 + 0) / 2 = 2000 (NOT 4000).
    assert_eq!(
        compute_per_processor_perf_mhz(
            &[
                (
                    CpuId {
                        group: 0,
                        processor: 0
                    },
                    100.0
                ),
                (
                    CpuId {
                        group: 0,
                        processor: 1
                    },
                    0.0
                ),
            ],
            &refs
        ),
        Some(2000)
    );
    // All-zero interval -> None (no execution data).
    assert_eq!(
        compute_per_processor_perf_mhz(
            &[
                (
                    CpuId {
                        group: 0,
                        processor: 0
                    },
                    0.0
                ),
                (
                    CpuId {
                        group: 0,
                        processor: 1
                    },
                    0.0
                ),
            ],
            &refs
        ),
        None
    );
    // Duplicate ID, partial coverage, NaN/Inf/negative -> None.
    assert_eq!(
        compute_per_processor_perf_mhz(
            &[
                (
                    CpuId {
                        group: 0,
                        processor: 0
                    },
                    100.0
                ),
                (
                    CpuId {
                        group: 0,
                        processor: 0
                    },
                    100.0
                ),
            ],
            &refs
        ),
        None
    );
    assert_eq!(
        compute_per_processor_perf_mhz(
            &[(
                CpuId {
                    group: 0,
                    processor: 0
                },
                100.0
            )],
            &refs
        ),
        None
    );
    assert_eq!(
        compute_per_processor_perf_mhz(
            &[
                (
                    CpuId {
                        group: 0,
                        processor: 0
                    },
                    f64::NAN
                ),
                (
                    CpuId {
                        group: 0,
                        processor: 1
                    },
                    100.0
                ),
            ],
            &refs
        ),
        None
    );
    assert_eq!(
        compute_per_processor_perf_mhz(
            &[
                (
                    CpuId {
                        group: 0,
                        processor: 0
                    },
                    -1.0
                ),
                (
                    CpuId {
                        group: 0,
                        processor: 1
                    },
                    100.0
                ),
            ],
            &refs
        ),
        None
    );
}

#[test]
fn partial_invalid_cstatus_and_bounded_utf16_decoding() {
    unsafe extern "system" fn bad_cstatus_arr(
        _: *mut c_void,
        _: u32,
        buffer_size: *mut u32,
        item_count: *mut u32,
        items: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        let entries = [("0,0", 0, 120.0), ("0,1", 0xC000_0BB9, 120.0)];
        write_pdh_array(&entries, buffer_size, item_count, items)
    }
    let refs = CpuFrequencyReferences::from_entries([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            4000,
        ),
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            4000,
        ),
    ])
    .unwrap();
    let mut tag = 1u8;
    let mut cpu = test_cpu_collector();
    cpu.perf_counter = (&raw mut tag).cast();
    cpu.get_array_fn = Some(bad_cstatus_arr);
    assert_eq!(
        cpu.read_per_processor_perf_mhz(&refs),
        PdhReadOutcome::ApiError
    );

    // Bounded UTF-16: rejects out-of-bounds pointer and unterminated string.
    let buf = [b'0' as u16, b',' as u16, b'0' as u16];
    let start = buf.as_ptr() as usize;
    let end = start + size_of_val(&buf);
    assert_eq!(decode_bounded_utf16_ptr(buf.as_ptr(), start, end), None);
    assert_eq!(decode_bounded_utf16_ptr(std::ptr::null(), start, end), None);
}

#[test]
fn live_frequency_reads_pdh_frequency_fallback_and_hysteresis() {
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read(
        counter: *mut c_void,
        _flags: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: sample passes a valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            (*value).double_value = match *(counter.cast::<u8>()) {
                1 => 100.0,
                2 => 4500.0,
                _ => unreachable!(),
            };
        }
        0
    }
    let mut tags = [1u8, 2u8];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast::<c_void>();
    cpu.utility_counter = (&raw mut tags[0]).cast::<c_void>();
    cpu.freq_counter = (&raw mut tags[1]).cast::<c_void>();
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read);

    assert_eq!(
        cpu.sample(3000, Some(12.0)),
        CpuSample {
            held: false,
            percent: Some(100.0),
            time_percent: Some(100.0),
            live_mhz: 4500,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhTime,
        }
    );
    // Transient re-prime holds last valid PDH value instead of dropping to None/NT.
    cpu.primed = false;
    assert_eq!(
        cpu.sample(3000, None),
        CpuSample {
            held: true,
            percent: Some(100.0),
            time_percent: Some(100.0),
            live_mhz: 3000,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhTime,
        }
    );
    assert_eq!(
        cpu.sample(3000, None),
        CpuSample {
            held: false,
            percent: Some(100.0),
            time_percent: Some(100.0),
            live_mhz: 4500,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhTime,
        }
    );
    unsafe extern "system" fn unavailable(_: *mut c_void) -> u32 {
        1
    }
    cpu.collect_fn = Some(unavailable);
    // 1st and 2nd consecutive PDH failures hold the last valid PDH reading (hysteresis).
    assert_eq!(
        cpu.sample(3000, Some(0.0)),
        CpuSample {
            held: true,
            percent: Some(100.0),
            time_percent: Some(100.0),
            live_mhz: 3000,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhTime,
        }
    );
    assert!(!cpu.primed);
    assert_eq!(
        cpu.sample(3000, Some(15.0)),
        CpuSample {
            held: true,
            percent: Some(100.0),
            time_percent: Some(100.0),
            live_mhz: 3000,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhTime,
        }
    );
    // 3rd consecutive PDH failure falls back to NT Time.
    assert_eq!(
        cpu.sample(3000, Some(15.0)),
        CpuSample {
            held: false,
            percent: Some(15.0),
            time_percent: Some(15.0),
            live_mhz: 3000,
            cpu_mhz_is_live: false,
            source: CpuSource::NtFallback,
        }
    );
    // Recovery: re-prime tick still stays on NT fallback until PDH returns a valid reading.
    cpu.collect_fn = Some(collect);
    assert_eq!(
        cpu.sample(3000, Some(18.0)),
        CpuSample {
            held: false,
            percent: Some(18.0),
            time_percent: Some(18.0),
            live_mhz: 3000,
            cpu_mhz_is_live: false,
            source: CpuSource::NtFallback,
        }
    );
    assert!(cpu.primed);
    assert_eq!(
        cpu.sample(3000, Some(18.0)),
        CpuSample {
            held: false,
            percent: Some(100.0),
            time_percent: Some(100.0),
            live_mhz: 4500,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhTime,
        }
    );
}

#[test]
fn utility_counter_uses_nocap100_and_preserves_time_basis() {
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read(
        counter: *mut c_void,
        flags: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: sample passes a valid tag pointer and writable PdhFmtCounterValue for this synchronous call.
        unsafe {
            (*value).status = 0;
            match *(counter.cast::<u8>()) {
                1 => {
                    assert_eq!(flags & PDH_FMT_NOCAP100, 0);
                    (*value).double_value = 42.0;
                }
                2 => {
                    assert_ne!(flags & PDH_FMT_NOCAP100, 0);
                    (*value).double_value = 135.0;
                }
                3 => {
                    assert_eq!(flags & PDH_FMT_NOCAP100, 0);
                    (*value).double_value = 3600.0;
                }
                _ => unreachable!(),
            }
        }
        0
    }
    let mut tags = [1u8, 2, 3];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast::<c_void>();
    cpu.utility_counter = (&raw mut tags[1]).cast::<c_void>();
    cpu.freq_counter = (&raw mut tags[2]).cast::<c_void>();
    cpu.use_utility = true;
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read);

    assert_eq!(
        cpu.sample(3000, Some(40.0)),
        CpuSample {
            held: false,
            percent: Some(100.0),
            time_percent: Some(42.0),
            live_mhz: 3600,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhUtility,
        }
    );
}

#[test]
fn pdh_state_hysteresis_and_validation() {
    let mut state = CpuPdhState::default();
    assert_eq!(
        state.resolve(None, None, None, 2400, false),
        CpuSample {
            held: false,
            percent: None,
            time_percent: None,
            live_mhz: 2400,
            cpu_mhz_is_live: false,
            source: CpuSource::Pending,
        }
    );
    assert_eq!(
        state.resolve(
            Some((42.5, CpuSource::PdhUtility)),
            Some(28.0),
            Some(30.0),
            3200,
            true,
        ),
        CpuSample {
            held: false,
            percent: Some(42.5),
            time_percent: Some(28.0),
            live_mhz: 3200,
            cpu_mhz_is_live: true,
            source: CpuSource::PdhUtility,
        }
    );
    assert_eq!(
        state.resolve(None, Some(29.5), Some(30.0), 3200, false),
        CpuSample {
            held: true,
            percent: Some(42.5),
            time_percent: Some(29.5),
            live_mhz: 3200,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhUtility,
        }
    );
    assert_eq!(
        state.resolve(None, None, Some(31.0), 3200, false),
        CpuSample {
            held: true,
            percent: Some(42.5),
            time_percent: Some(28.0),
            live_mhz: 3200,
            cpu_mhz_is_live: false,
            source: CpuSource::PdhUtility,
        }
    );
    assert_eq!(
        state.resolve(None, None, Some(32.0), 3200, false),
        CpuSample {
            held: false,
            percent: Some(32.0),
            time_percent: Some(32.0),
            live_mhz: 3200,
            cpu_mhz_is_live: false,
            source: CpuSource::NtFallback,
        }
    );
    assert_eq!(
        state.resolve(
            Some((55.0, CpuSource::PdhUtility)),
            Some(35.0),
            Some(33.0),
            3500,
            true,
        ),
        CpuSample {
            held: false,
            percent: Some(55.0),
            time_percent: Some(35.0),
            live_mhz: 3500,
            cpu_mhz_is_live: true,
            source: CpuSource::PdhUtility,
        }
    );

    assert_eq!(compute_live_mhz_checked(3200, 170.0), (5440, true));
    assert_eq!(compute_live_mhz_checked(3200, f64::NAN), (3200, false));
    assert_eq!(compute_live_mhz_checked(3200, f64::INFINITY), (3200, false));
    assert_eq!(compute_live_mhz_checked(3200, -10.0), (3200, false));
    assert_eq!(compute_live_mhz_checked(3200, 0.0), (3200, false));
    assert_eq!(compute_live_mhz_checked(0, 150.0), (0, false));
    assert_eq!(compute_live_mhz_checked(3200, 1e12), (3200, false));

    assert_eq!(validate_cpu_utility(-0.4), Some(0.0));
    assert_eq!(validate_cpu_utility(-0.6), None);
    assert_eq!(validate_cpu_utility(135.0), Some(100.0));
    assert_eq!(validate_cpu_utility(f64::NAN), None);
    assert_eq!(validate_cpu_time(-0.4), Some(0.0));
    assert_eq!(validate_cpu_time(-0.6), None);
    assert_eq!(validate_cpu_time(104.5), Some(100.0));
    assert_eq!(validate_cpu_time(105.1), None);
    assert_eq!(validate_cpu_time(f64::INFINITY), None);
}

#[test]
fn missing_optional_freq_counter_does_not_reinit_healthy_query() {
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        _: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            (*value).double_value = match *(counter.cast::<u8>()) {
                1 => 20.0,
                2 => 105.0,
                _ => unreachable!(),
            };
        }
        0
    }
    let mut tags = [1u8, 2];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.perf_total_counter = (&raw mut tags[1]).cast();
    cpu.freq_counter = std::ptr::null_mut(); // optional fallback missing
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
    cpu.power_snapshot_override = Some(snapshot_from_refs(
        CpuFrequencyReferences::from_entries([(
            CpuId {
                group: 0,
                processor: 0,
            },
            4000,
        )]),
        None,
    ));

    let before = cpu.last_init_attempt;
    let sample = cpu.sample(4000, Some(20.0));
    assert_eq!(cpu.last_init_attempt, before);
    assert_eq!(sample.live_mhz, 4200);
    assert!(sample.cpu_mhz_is_live);
}

#[test]
fn missing_util_counter_retries_without_repriming_healthy_perf_query() {
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        _: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            (*value).double_value = match *(counter.cast::<u8>()) {
                2 => 110.8,
                _ => unreachable!(),
            };
        }
        0
    }
    unsafe extern "system" fn add_fail(
        _: *mut c_void,
        _: PCWSTR,
        _: usize,
        _: *mut *mut c_void,
    ) -> u32 {
        1
    }
    let mut perf_tag = 2u8;
    let mut cpu = test_cpu_collector();
    cpu.time_counter = std::ptr::null_mut(); // utilization counter missing
    cpu.perf_total_counter = (&raw mut perf_tag).cast();
    cpu.add_fn = Some(add_fail);
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
    cpu.power_snapshot_override = Some(snapshot_from_refs(
        CpuFrequencyReferences::from_entries([(
            CpuId {
                group: 0,
                processor: 0,
            },
            4700,
        )]),
        Some(4700),
    ));

    let sample = cpu.sample(4700, Some(33.5));
    assert!(cpu.primed, "healthy perf query must remain primed");
    assert_eq!(sample.live_mhz, 5208);
    assert!(sample.cpu_mhz_is_live);
    assert_eq!(sample.source, CpuSource::NtFallback);
    assert_eq!(sample.percent, Some(33.5));
}

#[test]
fn ppm_effective_frequency_handles_hybrid_cores_turbo_and_resets() {
    assert_eq!(size_of::<ProcessorPowerInfo>(), 24);
    assert_eq!(size_of::<SystemProcessorPerformanceHitcount>(), 16);

    let mut prev_procs = Vec::new();
    let mut curr_procs = Vec::new();
    let mut refs = BTreeMap::new();
    for p in 0..12u8 {
        prev_procs.push((u32::from(p), vec![(100, 100), (50, 200)]));
        curr_procs.push((u32::from(p), vec![(100, 100), (150, 200)]));
        refs.insert(
            CpuId {
                group: 0,
                processor: p,
            },
            2600,
        );
    }
    for e in 12..20u8 {
        prev_procs.push((u32::from(e), vec![(100, 100), (50, 200)]));
        curr_procs.push((u32::from(e), vec![(100, 100), (150, 200)]));
        refs.insert(
            CpuId {
                group: 0,
                processor: e,
            },
            2100,
        );
    }
    let prev = vec![PpmGroupSnapshot {
        group: 0,
        processors: prev_procs,
    }];
    let curr = vec![PpmGroupSnapshot {
        group: 0,
        processors: curr_procs,
    }];
    assert_eq!(compute_ppm_effective_mhz(&prev, &curr, &refs), Some(4800));
    assert_eq!(compute_ppm_effective_mhz(&curr, &curr, &refs), None);
    assert_eq!(compute_ppm_effective_mhz(&curr, &prev, &refs), None);

    // Legal turbo > 100% (3200 MHz * 170% = 5440 MHz) across multi-group processors.
    let prev_mg = vec![
        PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(10, 170)])],
        },
        PpmGroupSnapshot {
            group: 1,
            processors: vec![(0, vec![(20, 170)])],
        },
    ];
    let curr_mg = vec![
        PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(110, 170)])],
        },
        PpmGroupSnapshot {
            group: 1,
            processors: vec![(0, vec![(120, 170)])],
        },
    ];
    let refs_mg = BTreeMap::from([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            3200,
        ),
        (
            CpuId {
                group: 1,
                processor: 0,
            },
            3200,
        ),
    ]);
    assert_eq!(
        compute_ppm_effective_mhz(&prev_mg, &curr_mg, &refs_mg),
        Some(5440)
    );

    // Windows 10 0%/255% two-state encoding: 0% hits MUST count in the denominator.
    let prev_zero = vec![PpmGroupSnapshot {
        group: 0,
        processors: vec![(0, vec![(10, 0), (5, 255)])],
    }];
    let curr_zero = vec![PpmGroupSnapshot {
        group: 0,
        processors: vec![(0, vec![(90, 0), (25, 255)])],
    }];
    let refs_zero = BTreeMap::from([(
        CpuId {
            group: 0,
            processor: 0,
        },
        3000,
    )]);
    assert_eq!(
        compute_ppm_effective_mhz(&prev_zero, &curr_zero, &refs_zero),
        Some(1530)
    );

    // Partial group mismatch -> None.
    let partial_curr = vec![curr_mg[0].clone()];
    assert_eq!(
        compute_ppm_effective_mhz(&prev_mg, &partial_curr, &refs_mg),
        None
    );

    // Missing logical processor within the same group -> None.
    let prev_partial_lp = vec![PpmGroupSnapshot {
        group: 0,
        processors: vec![(0, vec![(10, 120)])],
    }];
    let curr_partial_lp = vec![PpmGroupSnapshot {
        group: 0,
        processors: vec![(0, vec![(110, 120)])],
    }];
    let refs_two_lps = BTreeMap::from([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            3000,
        ),
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            3000,
        ),
    ]);
    assert_eq!(
        compute_ppm_effective_mhz(&prev_partial_lp, &curr_partial_lp, &refs_two_lps),
        None
    );

    // Duplicate processor ID in snapshot -> None.
    let prev_dup = vec![PpmGroupSnapshot {
        group: 0,
        processors: vec![(0, vec![(10, 120)]), (0, vec![(10, 120)])],
    }];
    let curr_dup = vec![PpmGroupSnapshot {
        group: 0,
        processors: vec![(0, vec![(110, 120)]), (0, vec![(110, 120)])],
    }];
    assert_eq!(
        compute_ppm_effective_mhz(&prev_dup, &curr_dup, &refs_two_lps),
        None
    );
}

#[test]
fn parse_ppm_distribution_decodes_valid_buffer_and_rejects_truncated() {
    let mut buf = Vec::new();
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&8u32.to_le_bytes());
    buf.extend_from_slice(&3u32.to_le_bytes());
    buf.extend_from_slice(&2u32.to_le_bytes());
    buf.extend_from_slice(&100i64.to_le_bytes());
    buf.push(100u8);
    buf.extend_from_slice(&[0u8; 7]);
    buf.extend_from_slice(&250i64.to_le_bytes());
    buf.push(200u8);
    buf.extend_from_slice(&[0u8; 7]);

    let parsed = parse_ppm_distribution(&buf).expect("valid PPM buffer");
    assert_eq!(parsed, vec![(3, vec![(100, 100), (250, 200)])]);
    assert!(parse_ppm_distribution(&buf[..buf.len() - 1]).is_none());
}

#[test]
fn missing_registry_key_uses_cpu_defaults() {
    assert_eq!(
        read_from_registry(w!(
            "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\VeltMissingCpu"
        )),
        ("CPU".to_owned(), 0)
    );
}

#[test]
fn issue38_abi_layout_and_raw_ppm_bytes_with_64bit_hits() {
    assert_eq!(size_of::<PdhFmtCounterValue>(), 16);
    assert_eq!(align_of::<PdhFmtCounterValue>(), 8);
    assert_eq!(std::mem::offset_of!(PdhFmtCounterValue, double_value), 8);

    assert_eq!(size_of::<PdhFmtCounterValueItemW>(), 24);
    assert_eq!(align_of::<PdhFmtCounterValueItemW>(), 8);
    assert_eq!(std::mem::offset_of!(PdhFmtCounterValueItemW, value), 8);

    assert_eq!(size_of::<SystemProcessorPerformanceHitcount>(), 16);
    assert_eq!(
        std::mem::offset_of!(SystemProcessorPerformanceHitcount, percent_frequency),
        8
    );

    // Raw byte fixture (2 CPUs, 64-bit hits > u32::MAX, 0%/255% encoding).
    let big_hits: u64 = (u32::MAX as u64) + 123_456;
    let mut buf = Vec::new();
    buf.extend_from_slice(&2u32.to_le_bytes()); // ProcessorCount = 2
    buf.extend_from_slice(&12u32.to_le_bytes()); // Offset[0] = 12
    buf.extend_from_slice(&(12u32 + 8 + 32).to_le_bytes()); // Offset[1] = 52
    // CPU 0 header (8 bytes) + 2 hitcounts (32 bytes)
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&2u32.to_le_bytes());
    buf.extend_from_slice(&big_hits.to_le_bytes());
    buf.push(0u8);
    buf.extend_from_slice(&[0u8; 7]);
    buf.extend_from_slice(&(big_hits + 50).to_le_bytes());
    buf.push(255u8);
    buf.extend_from_slice(&[0u8; 7]);
    // CPU 1 header (8 bytes) + 1 hitcount (16 bytes)
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&(big_hits * 2).to_le_bytes());
    buf.push(140u8);
    buf.extend_from_slice(&[0u8; 7]);

    let parsed = parse_ppm_distribution(&buf).expect("valid raw PPM buffer");
    assert_eq!(
        parsed,
        vec![
            (0, vec![(big_hits, 0), (big_hits + 50, 255)]),
            (1, vec![(big_hits * 2, 140)]),
        ]
    );
    assert!(parse_ppm_distribution(&buf[..buf.len() - 1]).is_none());
}

#[test]
fn issue38_frozen_power_current_does_not_mask_changing_pdh_frequency() {
    use std::sync::atomic::{AtomicU32, Ordering};
    static PDH_FREQ_VAL: AtomicU32 = AtomicU32::new(2400);

    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        _: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            (*value).double_value = match *(counter.cast::<u8>()) {
                1 => 22.0,
                2 => f64::from(PDH_FREQ_VAL.load(Ordering::Relaxed)),
                _ => unreachable!(),
            };
        }
        0
    }

    let mut tags = [1u8, 2u8];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.freq_counter = (&raw mut tags[1]).cast();
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    // Simulate frozen CurrentMhz = 1900 (Issue #38)
    cpu.power_snapshot_override = Some(CpuPowerSnapshot {
        topology: None,
        references: None,
        reported_current_mhz: Some(1900),
    });

    PDH_FREQ_VAL.store(2400, Ordering::Relaxed);
    let s1 = cpu.sample(1900, Some(22.0));
    assert_eq!(s1.live_mhz, 2400);
    assert!(!s1.cpu_mhz_is_live);

    PDH_FREQ_VAL.store(3600, Ordering::Relaxed);
    let s2 = cpu.sample(1900, Some(22.0));
    assert_eq!(s2.live_mhz, 3600);
    assert!(!s2.cpu_mhz_is_live);

    // When PDH Frequency is absent, falls back to PowerCurrentReported (1900, is_live = false).
    cpu.freq_counter = std::ptr::null_mut();
    let s3 = cpu.sample(1900, Some(22.0));
    assert_eq!(s3.live_mhz, 1900);
    assert!(!s3.cpu_mhz_is_live);
}

#[test]
fn issue38_resolution_priority_and_is_live_semantics() {
    let r1 = resolve_cpu_frequency(
        Some(4200),
        Some(4100),
        Some(4000),
        Some(1900),
        Some(3200),
        1900,
    );
    assert_eq!(r1.source, CpuFrequencySource::PdhPerProcessorPerformance);
    assert!(r1.is_live);

    let r2 = resolve_cpu_frequency(None, Some(4100), Some(4000), Some(1900), Some(3200), 1900);
    assert_eq!(r2.source, CpuFrequencySource::PdhTotalPerformance);
    assert!(r2.is_live);

    let r3 = resolve_cpu_frequency(None, None, Some(4000), Some(1900), Some(3200), 1900);
    assert_eq!(r3.source, CpuFrequencySource::PpmDistribution);
    assert!(r3.is_live);

    let r4 = resolve_cpu_frequency(None, None, None, Some(1900), Some(3200), 1900);
    assert_eq!(r4.source, CpuFrequencySource::PdhFrequencyReported);
    assert_eq!(r4.mhz, 3200);
    assert!(!r4.is_live);

    let r5 = resolve_cpu_frequency(None, None, None, Some(1900), None, 1800);
    assert_eq!(r5.source, CpuFrequencySource::PowerCurrentReported);
    assert_eq!(r5.mhz, 1900);
    assert!(!r5.is_live);

    let r6 = resolve_cpu_frequency(None, None, None, None, None, 1800);
    assert_eq!(r6.source, CpuFrequencySource::StaticReference);
    assert_eq!(r6.mhz, 1800);
    assert!(!r6.is_live);

    let r7 = resolve_cpu_frequency(None, None, None, None, None, 0);
    assert_eq!(r7.source, CpuFrequencySource::Unavailable);
    assert_eq!(r7.mhz, 0);
    assert!(!r7.is_live);
}

#[test]
fn issue38_missing_per_processor_counter_retries_on_hybrid_without_repriming() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ADD_CALLS: AtomicUsize = AtomicUsize::new(0);
    ADD_CALLS.store(0, Ordering::Relaxed);

    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        _: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            (*value).double_value = match *(counter.cast::<u8>()) {
                1 => 15.0,
                2 => 100.0,
                _ => unreachable!(),
            };
        }
        0
    }
    unsafe extern "system" fn dummy_arr(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        _: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        1
    }
    unsafe extern "system" fn add_record(
        _: *mut c_void,
        _: PCWSTR,
        _: usize,
        _: *mut *mut c_void,
    ) -> u32 {
        ADD_CALLS.fetch_add(1, Ordering::Relaxed);
        1
    }

    let hybrid_refs = CpuFrequencyReferences::from_entries([
        (
            CpuId {
                group: 0,
                processor: 0,
            },
            3200,
        ),
        (
            CpuId {
                group: 0,
                processor: 1,
            },
            2100,
        ),
    ])
    .unwrap();
    let mut tags = [1u8, 2u8];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.perf_total_counter = (&raw mut tags[1]).cast();
    cpu.perf_counter = std::ptr::null_mut(); // missing preferred counter
    cpu.add_fn = Some(add_record);
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    cpu.get_array_fn = Some(dummy_arr);
    cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
    cpu.power_snapshot_override = Some(snapshot_from_refs(Some(hybrid_refs), Some(1900)));

    let _ = cpu.sample(1900, Some(15.0));
    assert!(cpu.primed, "retrying missing counter must not reset primed");
    assert!(
        ADD_CALLS.load(Ordering::Relaxed) >= 1,
        "missing per-processor counter must be retried even when perf_total_counter exists"
    );
}

#[test]
fn issue38_persistent_single_counter_api_error_removes_and_reattaches() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static REMOVE_CALLS: AtomicUsize = AtomicUsize::new(0);
    static ADD_CALLS: AtomicUsize = AtomicUsize::new(0);
    REMOVE_CALLS.store(0, Ordering::Relaxed);
    ADD_CALLS.store(0, Ordering::Relaxed);

    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        _: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            (*value).double_value = match *(counter.cast::<u8>()) {
                1 => 18.0,
                _ => unreachable!(),
            };
        }
        0
    }
    unsafe extern "system" fn failing_arr(
        _: *mut c_void,
        _: u32,
        _: *mut u32,
        _: *mut u32,
        _: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        1
    }
    unsafe extern "system" fn remove_record(_: *mut c_void) -> u32 {
        REMOVE_CALLS.fetch_add(1, Ordering::Relaxed);
        0
    }
    unsafe extern "system" fn add_record(
        _: *mut c_void,
        _: PCWSTR,
        _: usize,
        _: *mut *mut c_void,
    ) -> u32 {
        ADD_CALLS.fetch_add(1, Ordering::Relaxed);
        1
    }

    let refs = CpuFrequencyReferences::from_entries([(
        CpuId {
            group: 0,
            processor: 0,
        },
        3000,
    )])
    .unwrap();
    let mut tags = [1u8, 2u8];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.perf_counter = (&raw mut tags[1]).cast();
    cpu.add_fn = Some(add_record);
    cpu.remove_fn = Some(remove_record);
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    cpu.get_array_fn = Some(failing_arr);
    cpu.power_snapshot_override = Some(snapshot_from_refs(Some(refs), Some(1900)));

    // 3 consecutive API errors reach PDH_RECOVERY_THRESHOLD.
    for _ in 0..PDH_RECOVERY_THRESHOLD {
        let _ = cpu.sample(1900, Some(18.0));
    }
    assert_eq!(cpu.perf_array_fail_streak, PDH_RECOVERY_THRESHOLD);
    assert_eq!(REMOVE_CALLS.load(Ordering::Relaxed), 0);

    // Once backoff elapses, only the broken counter is removed and retried.
    cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
    let _ = cpu.sample(1900, Some(18.0));
    assert_eq!(REMOVE_CALLS.load(Ordering::Relaxed), 1);
    assert!(ADD_CALLS.load(Ordering::Relaxed) >= 1);
    assert!(cpu.primed, "healthy query must remain primed");
    assert!(
        !cpu.time_counter.is_null(),
        "healthy time counter must stay attached"
    );
}

#[test]
fn issue38_same_topology_power_query_failure_reuses_cached_references_and_sparse_masks() {
    // Sparse active processor mask: processors 1 and 3 active (mask 0b1010).
    let sparse_topo = ActiveCpuTopology::from_masks(vec![0b1010]).unwrap();
    assert_eq!(sparse_topo.active_count(), 2);
    assert!(sparse_topo.contains(CpuId {
        group: 0,
        processor: 1
    }));
    assert!(sparse_topo.contains(CpuId {
        group: 0,
        processor: 3
    }));
    assert!(!sparse_topo.contains(CpuId {
        group: 0,
        processor: 0
    }));

    let power_entries = vec![(
        0u16,
        vec![
            ProcessorPowerInfo {
                number: 1,
                max_mhz: 3000,
                ..Default::default()
            },
            ProcessorPowerInfo {
                number: 3,
                max_mhz: 3000,
                ..Default::default()
            },
        ],
    )];
    let sparse_refs = build_references_for_topology(&sparse_topo, &power_entries)
        .expect("sparse active processor numbers must be accepted");
    assert_eq!(sparse_refs.common_mhz, Some(3000));

    // Same topology + transient references == None reuses cached references without re-priming.
    unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
        0
    }
    unsafe extern "system" fn read_val(
        counter: *mut c_void,
        _: u32,
        _: *mut u32,
        value: *mut PdhFmtCounterValue,
    ) -> u32 {
        // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
        unsafe {
            (*value).status = 0;
            (*value).double_value = match *(counter.cast::<u8>()) {
                1 => 20.0,
                2 => 120.0,
                _ => unreachable!(),
            };
        }
        0
    }

    let mut tags = [1u8, 2u8];
    let mut cpu = test_cpu_collector();
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.perf_total_counter = (&raw mut tags[1]).cast();
    cpu.collect_fn = Some(collect);
    cpu.get_val_fn = Some(read_val);
    cpu.power_snapshot_override = Some(CpuPowerSnapshot {
        topology: Some(sparse_topo.clone()),
        references: Some(sparse_refs),
        reported_current_mhz: Some(1900),
    });
    let s1 = cpu.sample(1900, Some(20.0));
    assert_eq!(s1.live_mhz, 3600);
    assert!(s1.cpu_mhz_is_live);

    // Transient Power API failure on same topology -> still 3600 MHz live, primed stays true.
    cpu.power_snapshot_override = Some(CpuPowerSnapshot {
        topology: Some(sparse_topo),
        references: None,
        reported_current_mhz: Some(1900),
    });
    let s2 = cpu.sample(1900, Some(20.0));
    assert!(cpu.primed);
    assert_eq!(s2.live_mhz, 3600);
    assert!(s2.cpu_mhz_is_live);

    // Unconfirmed topology (None) must NOT blindly reuse stale references.
    cpu.power_snapshot_override = Some(CpuPowerSnapshot {
        topology: None,
        references: None,
        reported_current_mhz: Some(1900),
    });
    let s3 = cpu.sample(1900, Some(20.0));
    assert_eq!(s3.live_mhz, 1900);
    assert!(!s3.cpu_mhz_is_live);
}

#[test]
fn issue38_single_group_zero_total_fallback_and_multigroup_guard() {
    unsafe extern "system" fn accept_zero_total_only(
        _: *mut c_void,
        path: PCWSTR,
        _: usize,
        counter: *mut *mut c_void,
    ) -> u32 {
        // SAFETY: path is a static NUL-terminated UTF-16 counter path.
        let s = unsafe { path.to_string().unwrap_or_default() };
        if s.contains("(0,_Total)") {
            // SAFETY: PDH invokes this fake add callback with a valid writable
            // `counter` out-pointer; storing a non-null sentinel is intentional.
            unsafe {
                *counter = std::ptr::dangling_mut::<c_void>();
            }
            0
        } else {
            1
        }
    }

    let q = std::ptr::dangling_mut::<c_void>();
    let (single, used_zero) = CpuCollector::add_total_counter_with_fallback(
        accept_zero_total_only,
        q,
        w!("\\Processor Information(_Total)\\% Processor Performance"),
        w!("\\Processor Information(0,_Total)\\% Processor Performance"),
        true,
        false,
    );
    assert!(!single.is_null(), "single-group must fall back to 0,_Total");
    assert!(used_zero);

    let (multi, multi_zero) = CpuCollector::add_total_counter_with_fallback(
        accept_zero_total_only,
        q,
        w!("\\Processor Information(_Total)\\% Processor Performance"),
        w!("\\Processor Information(0,_Total)\\% Processor Performance"),
        false,
        false,
    );
    assert!(
        multi.is_null(),
        "multi-group must NOT fall back to 0,_Total"
    );
    assert!(!multi_zero);

    // Runtime fallback: prefer_zero_total=true on single-group chooses 0,_Total even if _Total would add.
    unsafe extern "system" fn accept_all(
        _: *mut c_void,
        _: PCWSTR,
        _: usize,
        counter: *mut *mut c_void,
    ) -> u32 {
        // SAFETY: PDH invokes this fake add callback with a valid writable
        // `counter` out-pointer; storing a non-null sentinel is intentional.
        unsafe {
            *counter = std::ptr::dangling_mut::<c_void>();
        }
        0
    }
    let (preferred, pref_zero) = CpuCollector::add_total_counter_with_fallback(
        accept_all,
        q,
        w!("\\Processor Information(_Total)\\% Processor Performance"),
        w!("\\Processor Information(0,_Total)\\% Processor Performance"),
        true,
        true,
    );
    assert!(!preferred.is_null());
    assert!(pref_zero);
}

#[test]
fn issue38_remove_counter_failure_never_clears_handle_and_multigroup_invalidates_zero_total() {
    let mut tag = 1u8;
    let mut slot: *mut c_void = (&raw mut tag).cast();
    // Missing remove_fn -> must NOT clear slot.
    assert!(!CpuCollector::remove_counter_handle(None, &mut slot));
    assert!(!slot.is_null());

    unsafe extern "system" fn remove_fail(_: *mut c_void) -> u32 {
        1
    }
    assert!(!CpuCollector::remove_counter_handle(
        Some(remove_fail),
        &mut slot
    ));
    assert!(!slot.is_null());

    unsafe extern "system" fn remove_ok(_: *mut c_void) -> u32 {
        0
    }
    assert!(CpuCollector::remove_counter_handle(
        Some(remove_ok),
        &mut slot
    ));
    assert!(slot.is_null());

    // Transitioning to multi-group immediately invalidates 0,_Total-scoped counter handles.
    let mut tags = [1u8, 2u8];
    let mut cpu = test_cpu_collector();
    cpu.single_group_override = None;
    cpu.time_counter = (&raw mut tags[0]).cast();
    cpu.freq_counter = (&raw mut tags[1]).cast();
    cpu.freq_use_zero_total = true;
    cpu.remove_fn = Some(remove_ok);
    cpu.last_topology = ActiveCpuTopology::from_masks(vec![0b11]);
    cpu.power_snapshot_override = Some(CpuPowerSnapshot {
        topology: ActiveCpuTopology::from_masks(vec![0b11, 0b11]),
        references: None,
        reported_current_mhz: Some(2500),
    });
    let _ = cpu.sample(2500, Some(10.0));
    assert!(
        !cpu.freq_use_zero_total,
        "multi-group transition must clear single-group 0,_Total flag"
    );
    assert!(
        cpu.freq_counter.is_null(),
        "0,_Total counter handle must be removed on multi-group transition"
    );
}
