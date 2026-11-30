use super::*;
use crate::{AssistanceLevel, DifficultySettings, InformationLevel, WeatherClass};
use alloc::vec;
use birdman_game_core::PersonalBestKey;

fn tail_csv_rows(document: &TailFlightRecordDocument) -> Vec<Vec<String>> {
    let encoded = document.clone().encode_csv().unwrap();
    String::from_utf8(encoded)
        .unwrap()
        .lines()
        .map(|line| {
            let mut cells = Vec::new();
            let mut cell = String::new();
            let mut quoted = false;
            let mut characters = line.chars().peekable();
            while let Some(character) = characters.next() {
                match character {
                    '"' if quoted && characters.peek() == Some(&'"') => {
                        characters.next();
                        cell.push('"');
                    }
                    '"' => quoted = !quoted,
                    ',' if !quoted => cells.push(core::mem::take(&mut cell)),
                    _ => cell.push(character),
                }
            }
            assert!(!quoted);
            cells.push(cell);
            cells
        })
        .collect()
}

fn csv_value<'row>(rows: &'row [Vec<String>], index: usize, name: &str) -> &'row str {
    let column = rows[0].iter().position(|column| column == name).unwrap();
    &rows[index][column]
}

#[test]
fn tail_csv_preserves_saved_states_and_exclusive_two_tail_controls() {
    let mut document = document();
    document.samples[0].state.telemetry.angle_of_attack_rad = None;
    document.samples[0].state.telemetry.sideslip_angle_rad = None;
    document.samples[0].state.angular_velocity_body_rad_s[0] = -0.0;
    document.header.personal_best_key = Some([0xab; 32]);
    let original = document.encode_json().unwrap();
    let rows = tail_csv_rows(&document);
    assert_eq!(rows.len(), document.samples.len() + 1);
    assert_eq!(rows[0].len(), 109);
    assert!(rows.iter().all(|row| row.len() == rows[0].len()));
    assert!(
        !rows[0]
            .iter()
            .any(|column| column.contains("actuator_")
                || column == "target_angular_rate_body_p_rad_s")
    );
    assert_eq!(csv_value(&rows, 1, "log_export_version"), "3");
    assert_eq!(csv_value(&rows, 1, "record_schema_version"), "6");
    assert_eq!(csv_value(&rows, 1, "control_layout"), "tail_incidence");
    assert_eq!(
        csv_value(&rows, 1, "personal_best_key_hex"),
        "ab".repeat(32)
    );
    assert_eq!(csv_value(&rows, 1, "input_available"), "false");
    assert_eq!(csv_value(&rows, 1, "pilot_position_command_kind"), "");
    assert_eq!(csv_value(&rows, 1, "angle_of_attack_rad"), "");
    assert_eq!(csv_value(&rows, 1, "sideslip_angle_rad"), "");
    assert_eq!(
        csv_value(&rows, 1, "angular_velocity_body_p_rad_s")
            .parse::<f64>()
            .unwrap()
            .to_bits(),
        (-0.0_f64).to_bits()
    );
    for (index, sample) in document.samples.iter().enumerate() {
        let state = &sample.state;
        let groups: &[(&[&str], &[f64])] = &[
            (
                &[
                    "datum_position_ned_n_m",
                    "datum_position_ned_e_m",
                    "datum_position_ned_d_m",
                ],
                &state.datum_position_ned_m,
            ),
            (
                &[
                    "datum_velocity_ned_n_mps",
                    "datum_velocity_ned_e_mps",
                    "datum_velocity_ned_d_mps",
                ],
                &state.datum_velocity_ned_mps,
            ),
            (
                &[
                    "attitude_body_to_ned_w",
                    "attitude_body_to_ned_x",
                    "attitude_body_to_ned_y",
                    "attitude_body_to_ned_z",
                ],
                &state.attitude_body_to_ned,
            ),
            (
                &[
                    "angular_velocity_body_p_rad_s",
                    "angular_velocity_body_q_rad_s",
                    "angular_velocity_body_r_rad_s",
                ],
                &state.angular_velocity_body_rad_s,
            ),
            (
                &[
                    "wind_at_cg_ned_n_mps",
                    "wind_at_cg_ned_e_mps",
                    "wind_at_cg_ned_d_mps",
                ],
                &state.wind_at_cg_ned_mps,
            ),
            (
                &[
                    "composite_cg_position_ned_n_m",
                    "composite_cg_position_ned_e_m",
                    "composite_cg_position_ned_d_m",
                ],
                &state.telemetry.composite_cg_position_ned_m,
            ),
            (
                &[
                    "attitude_roll_rad",
                    "attitude_pitch_rad",
                    "attitude_heading_rad",
                ],
                &state.telemetry.attitude_euler_rad,
            ),
        ];
        for (columns, values) in groups {
            for (column, value) in columns.iter().zip(values.iter()) {
                assert_eq!(
                    csv_value(&rows, index + 1, column)
                        .parse::<f64>()
                        .unwrap()
                        .to_bits(),
                    value.to_bits()
                );
            }
        }
    }
    for (column, value) in [
        ("physical_horizontal_tail_incidence_rad", 0.008),
        ("physical_vertical_tail_incidence_rad", -0.018),
        ("pilot_intent_nose_up_normalized", 0.5),
        ("pilot_intent_turn_right_normalized", -0.25),
        ("target_angular_rate_body_q_rad_s", 0.15),
        ("target_angular_rate_body_r_rad_s", -0.1),
        ("pilot_position_command_normalized", 0.2),
        ("resolved_pilot_position_target_body_forward_m", 0.072),
        ("manual_horizontal_tail_incidence_target_rad", -0.1),
        ("manual_vertical_tail_incidence_target_rad", 0.05),
        ("fbw_horizontal_tail_incidence_target_rad", -0.01),
        ("fbw_vertical_tail_incidence_target_rad", 0.0),
        ("mixed_horizontal_tail_incidence_target_rad", -0.055),
        ("mixed_vertical_tail_incidence_target_rad", 0.025),
    ] {
        assert_eq!(csv_value(&rows, 2, column).parse::<f64>().unwrap(), value);
    }
    assert_eq!(csv_value(&rows, 2, "pilot_position_command_kind"), "set");
    assert_eq!(csv_value(&rows, 2, "terminal_fraction"), "0.5");
    assert_eq!(csv_value(&rows, 2, "terminal_time_s"), "0.005");
    assert_eq!(csv_value(&rows, 2, "terminal_failure_available"), "false");
    assert_eq!(document.encode_json().unwrap(), original);
    let TailFlightRecordControlsDocument::TailIncidence {
        input_from_previous,
        ..
    } = &mut document.samples[1].controls;
    input_from_previous.as_mut().unwrap().pilot_position_command =
        TailPilotPositionCommandDocument::Hold {};
    let held = tail_csv_rows(&document);
    assert_eq!(csv_value(&held, 2, "pilot_position_command_kind"), "hold");
    assert_eq!(csv_value(&held, 2, "pilot_position_command_normalized"), "");
    assert_eq!(
        csv_value(&held, 2, "resolved_pilot_position_target_body_forward_m"),
        "0.072"
    );
}

#[test]
fn tail_csv_preserves_original_identity_and_full_failure_as_safe_json_cells() {
    let mut document = document();
    document.control_identity.aircraft_configuration_id = "=SUM(1,2)\"mock\"".into();
    document.control_identity.controller_profile_id = "@control,+profile".into();
    let original_cause = serde_json::json!({"dynamics":{"load":{"aerodynamic":{"hybrid":{
        "site":{"proxy":{"surface":"horizontal_tail","index":1}},
        "cause":"outside_envelope","limit":"local_speed","stage":"second"
    }}}}});
    document.finalization.failure = Some(serde_json::from_value(original_cause.clone()).unwrap());
    document.finalization.reason = FlightRecordEndReasonDocument::OutOfValidEnvelope;
    document.finalization.disposition = FlightRecordDispositionDocument::Failed;
    document.finalization.score_m = None;
    let rows = tail_csv_rows(&document);
    for index in 1..rows.len() {
        for (column, original) in [
            (
                "aircraft_configuration_id_json",
                &document.control_identity.aircraft_configuration_id,
            ),
            (
                "controller_profile_id_json",
                &document.control_identity.controller_profile_id,
            ),
        ] {
            let cell = csv_value(&rows, index, column);
            assert!(cell.starts_with('"'));
            assert_eq!(serde_json::from_str::<String>(cell).unwrap(), *original);
        }
        assert_eq!(
            csv_value(&rows, index, "terminal_failure_available"),
            "true"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(csv_value(
                &rows,
                index,
                "terminal_failure_json"
            ))
            .unwrap(),
            original_cause
        );
        assert_eq!(csv_value(&rows, index, "terminal_score_available"), "false");
        assert_eq!(csv_value(&rows, index, "terminal_course_parallel_m"), "");
    }
    document
        .control_identity
        .aircraft_configuration_id
        .push('\n');
    assert!(document.encode_csv().is_err());
}

fn polynomial_tail_document() -> TailFlightRecordDocument {
    let mut document = document();
    let mut middle = document.samples[1].clone();
    middle.tick_index = 1;
    middle.fraction = 0.0;
    let mut terminal = middle.clone();
    terminal.fraction = 0.25;
    document.samples = vec![document.samples[0].clone(), middle, terminal];
    document.finalization.terminal_tick = 1;
    document.finalization.terminal_fraction = 0.25;
    for sample in &mut document.samples {
        let time =
            (sample.tick_index as f64 + sample.fraction) / f64::from(document.header.physics_hz);
        let velocity = 2.0 + 3.0 * time + time * time;
        sample.state.datum_velocity_ned_mps = [velocity, velocity * 2.0, velocity * 3.0];
        sample.state.angular_velocity_body_rad_s = [velocity * 4.0, velocity * 5.0, velocity * 6.0];
        sample.state.pilot_velocity_mps = velocity * 7.0;
    }
    document
}

#[test]
fn tail_csv_uses_the_shared_nonuniform_estimator_without_reinterpreting_saved_orientation() {
    let mut document = polynomial_tail_document();
    let rows = tail_csv_rows(&document);
    let columns = [
        "estimated_datum_acceleration_ned_n_mps2",
        "estimated_datum_acceleration_ned_e_mps2",
        "estimated_datum_acceleration_ned_d_mps2",
        "estimated_angular_acceleration_body_p_rad_s2",
        "estimated_angular_acceleration_body_q_rad_s2",
        "estimated_angular_acceleration_body_r_rad_s2",
        "estimated_pilot_acceleration_relative_body_forward_mps2",
    ];
    for (index, expected, method) in [
        (1, 3.01, "one_sided_two_point"),
        (2, 3.02, "nonuniform_three_point"),
        (3, 3.0225, "one_sided_two_point"),
    ] {
        assert_eq!(
            csv_value(&rows, index, "acceleration_estimate_status"),
            "available"
        );
        assert_eq!(
            csv_value(&rows, index, "acceleration_estimate_method"),
            method
        );
        for (axis, column) in columns.iter().enumerate() {
            let actual = csv_value(&rows, index, column).parse::<f64>().unwrap();
            assert!((actual - expected * (axis + 1) as f64).abs() < 1e-10);
        }
    }
    document.samples[1].state.attitude_body_to_ned = [-1.0, 0.0, 0.0, 0.0];
    let flipped = tail_csv_rows(&document);
    assert_eq!(csv_value(&flipped, 2, "attitude_body_to_ned_w"), "-1");
    for index in 1..rows.len() {
        for column in columns {
            assert_eq!(
                csv_value(&flipped, index, column),
                csv_value(&rows, index, column)
            );
        }
    }
}

#[test]
fn tail_csv_keeps_fractional_stamps_when_acceleration_is_unrepresentable() {
    let mut single = document();
    single.samples.truncate(1);
    single.finalization.terminal_fraction = 0.0;
    assert_eq!(
        csv_value(&tail_csv_rows(&single), 1, "acceleration_estimate_status"),
        "insufficient_samples"
    );
    let mut rounded = polynomial_tail_document();
    rounded.samples[2].fraction = f64::from_bits(1);
    rounded.finalization.terminal_fraction = f64::from_bits(1);
    let rows = tail_csv_rows(&rounded);
    assert_eq!(csv_value(&rows, 3, "tick_index"), "1");
    assert_eq!(
        csv_value(&rows, 3, "fraction")
            .parse::<f64>()
            .unwrap()
            .to_bits(),
        1
    );
    assert_eq!(
        csv_value(&rows, 2, "acceleration_estimate_status"),
        "invalid_interval"
    );
    assert_eq!(
        csv_value(&rows, 3, "acceleration_estimate_status"),
        "invalid_interval"
    );
    let mut overflow = document();
    overflow.samples[0].state.datum_velocity_ned_mps[0] = -f64::MAX;
    overflow.samples[1].state.datum_velocity_ned_mps[0] = f64::MAX;
    let rows = tail_csv_rows(&overflow);
    assert_eq!(
        csv_value(&rows, 1, "acceleration_estimate_status"),
        "non_finite_estimate"
    );
    assert_eq!(
        csv_value(&rows, 1, "estimated_datum_acceleration_ned_n_mps2"),
        ""
    );
    let mut invalid = document();
    invalid.samples[1].state.datum_velocity_ned_mps[0] = f64::NAN;
    assert!(invalid.encode_csv().is_err());
}

fn identity() -> FlightRecordTailIdentityDocument {
    FlightRecordTailIdentityDocument {
        execution: None,
        aircraft_sha256: None,
        controller_sha256: None,
        aircraft_configuration_id: "bpg041-playable-hybrid-mock".into(),
        controller_profile_id: "bpg040-tail-rate-feedback".into(),
    }
}

fn current_identity() -> FlightRecordTailIdentityDocument {
    FlightRecordTailIdentityDocument {
        execution: Some(
            crate::external_controller::ControllerExecutionDescriptor::builtin(
                identity().controller_profile_id,
                "22".repeat(32),
            ),
        ),
        aircraft_sha256: Some("11".repeat(32)),
        controller_sha256: Some("22".repeat(32)),
        ..identity()
    }
}

fn current_document() -> TailFlightRecordDocument {
    let mut record = document();
    record.schema_version = TAIL_FLIGHT_RECORD_SCHEMA_VERSION;
    record.control_identity = current_identity();
    record.header.controller_profile_version = None;
    record.header.maximum_flight_ticks = None;
    record.header.control_mode = Some(crate::FlightRecordControlMode::Manual);
    for sample in &mut record.samples {
        sample.wing_bending_factor = Some(1.0);
        sample.tail_wrenches = Some([None; 2]);
        sample.drag_breakdown = Some(TailDragBreakdownDocument {
            induced_drag_n: 1.25,
            profile_drag_n: 2.5,
        });
    }
    record
}

#[test]
fn terminal_converter_preserves_typed_rejection_without_a_record_copy() {
    use birdman_game_core::{FlightRecordDisposition, SessionEndReason, TailFlightTickError};
    let original = document()
        .to_finalized_core_record()
        .unwrap()
        .finalization()
        .unwrap();
    let mut invalid = original;
    invalid.terminal_fraction = f64::NAN;
    assert_eq!(
        TailFlightRecordFinalizationDocument::try_from_core(invalid),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    invalid = original;
    invalid.disposition = FlightRecordDisposition::Failed;
    assert_eq!(
        TailFlightRecordFinalizationDocument::try_from_core(invalid),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    invalid = original;
    invalid.reason = SessionEndReason::OutOfValidEnvelope;
    invalid.disposition = FlightRecordDisposition::Failed;
    assert_eq!(
        TailFlightRecordFinalizationDocument::try_from_core(invalid),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    invalid.reason = SessionEndReason::FatalSimulationError;
    invalid.failure = Some(TailFlightTickError::TickOverflow);
    let converted = TailFlightRecordFinalizationDocument::try_from_core(invalid).unwrap();
    assert_eq!(
        converted.failure,
        Some(TailTickFailureDocument::TickOverflow)
    );
    assert_eq!(converted.terminal_tick, invalid.terminal_tick);
    assert_eq!(converted.terminal_fraction, invalid.terminal_fraction);
    invalid.reason = SessionEndReason::OutOfValidEnvelope;
    assert_eq!(
        TailFlightRecordFinalizationDocument::try_from_core(invalid),
        Err(FlightRecordFormatError::InvalidRecord)
    );
}

fn document() -> TailFlightRecordDocument {
    let telemetry = FlightRecordTelemetryDocument {
        composite_cg_position_ned_m: [0.0, 0.0, -0.1],
        altitude_m: 0.1,
        airspeed_mps: 9.7,
        groundspeed_mps: 9.7,
        angle_of_attack_rad: Some(0.039),
        sideslip_angle_rad: Some(0.001),
        attitude_euler_rad: [0.01, -0.0113, 0.15],
    };
    let initial = TailFlightRecordSampleDocument {
        tick_index: 0,
        tail_wrenches: None,
        drag_breakdown: None,
        wing_bending_factor: None,
        fraction: 0.0,
        state: FlightRecordStateDocument {
            datum_position_ned_m: [0.0, 0.0, -0.1],
            datum_velocity_ned_mps: [9.7, 0.0, 0.5],
            attitude_body_to_ned: [1.0, 0.0, 0.0, 0.0],
            angular_velocity_body_rad_s: [0.12, 0.13, -0.14],
            pilot_position_m: -0.01,
            pilot_velocity_mps: 0.02,
            wind_at_cg_ned_mps: [0.0, 0.0, 0.0],
            telemetry,
        },
        controls: TailFlightRecordControlsDocument::TailIncidence {
            physical_incidence: TailIncidenceDocument {
                horizontal_tail_rad: 0.01,
                vertical_tail_rad: -0.02,
            },
            input_from_previous: None,
        },
    };
    let mut terminal = initial.clone();
    terminal.fraction = 0.5;
    terminal.state.datum_position_ned_m = [0.05, 0.0, -0.0975];
    terminal.controls = TailFlightRecordControlsDocument::TailIncidence {
        physical_incidence: TailIncidenceDocument {
            horizontal_tail_rad: 0.008,
            vertical_tail_rad: -0.018,
        },
        input_from_previous: Some(TailFlightRecordInputDocument {
            nose_up: 0.5,
            turn_right: -0.25,
            desired_pitch_rate_rad_s: 0.15,
            desired_yaw_rate_rad_s: -0.1,
            pilot_position_command: TailPilotPositionCommandDocument::Set { normalized: 0.2 },
            resolved_pilot_position_target_m: 0.072,
            external_report: None,
            manual_incidence_target: Some(TailIncidenceDocument {
                horizontal_tail_rad: -0.1,
                vertical_tail_rad: 0.05,
            }),
            fbw_incidence_target: Some(TailIncidenceDocument {
                horizontal_tail_rad: -0.01,
                vertical_tail_rad: 0.0,
            }),
            mixed_incidence_target: Some(TailIncidenceDocument {
                horizontal_tail_rad: -0.055,
                vertical_tail_rad: 0.025,
            }),
        }),
    };
    TailFlightRecordDocument {
        controller_fault: None,
        identity_metadata: crate::FlightRecordIdentityMetadata::Unspecified,
        schema_version: 6,
        header: FlightRecordHeaderDocument {
            requested_control_mode: None,
            catalog_version: 1,
            scenario_id: 1,
            scenario_version: 1,
            aircraft_model_version: 1,
            environment_version: 1,
            controller_profile_version: Some(1),
            control_mode: None,
            difficulty: DifficultySettings::custom(
                InformationLevel::Full,
                AssistanceLevel::Manual,
                WeatherClass::Calm,
            )
            .into(),
            seed: 17,
            maximum_flight_ticks: Some(100),
            physics_hz: birdman_game_core::PHYSICS_HZ,
            score_definition_version: birdman_game_core::COURSE_DISTANCE_SCORE_VERSION,
            physics_model_version: birdman_game_core::PHYSICS_MODEL_VERSION,
            personal_best_key: None,
        },
        control_identity: identity(),
        samples: vec![initial, terminal],
        finalization: TailFlightRecordFinalizationDocument {
            reason: FlightRecordEndReasonDocument::WaterContact,
            disposition: FlightRecordDispositionDocument::Complete,
            terminal_tick: 0,
            terminal_fraction: 0.5,
            score_m: Some([100.0, 0.0, 100.0]),
            failure: None,
            boundary_event: None,
        },
    }
}

#[test]
fn current_codec_preserves_terminal_causes() {
    use birdman_game_core::{SessionEndReason, TailFlightTickError};
    let source = current_document().to_finalized_core_record().unwrap();
    let mut finalization = source.finalization().unwrap();
    finalization.reason = SessionEndReason::FatalSimulationError;
    finalization.disposition = birdman_game_core::FlightRecordDisposition::Failed;
    finalization.failure = Some(TailFlightTickError::TickOverflow);
    let record = FlightRecord::try_from_finalized_samples(
        source.header(),
        source.samples().to_vec(),
        finalization,
    )
    .unwrap();
    let document = TailFlightRecordDocument::from_record(
        &record,
        DifficultySettings::custom(
            InformationLevel::Full,
            AssistanceLevel::Manual,
            WeatherClass::Calm,
        ),
        current_identity(),
    )
    .unwrap();
    let restored = TailFlightRecordDocument::decode_json(&document.encode_json().unwrap())
        .unwrap()
        .to_finalized_core_record()
        .unwrap();
    assert_eq!(restored.finalization(), record.finalization());
    assert_eq!(restored.samples(), record.samples());
}

#[test]
fn envelope_wind_and_numerical_causes_keep_last_valid_snapshot_and_query() {
    use birdman_game_core::{
        AeroError, AerodynamicEvaluationError, AerodynamicStage, DynamicsError,
        FlightRecordDisposition, HybridError, HybridLimit, HybridSite, HybridSurfaceRole,
        LoadError, TailFlightTickError, WindError,
    };
    for (cause, limit) in [
        (AeroError::OutsideEnvelope, Some(HybridLimit::LocalSpeed)),
        (AeroError::Wind(WindError::OutsideGrid), None),
        (AeroError::Wind(WindError::NonFinite), None),
        (AeroError::NonFinite, None),
    ] {
        let source = current_document().to_finalized_core_record().unwrap();
        let hybrid = HybridError::try_from_recorded(
            HybridSite::Proxy {
                surface: HybridSurfaceRole::HorizontalTail,
                index: 1,
            },
            cause,
            limit,
            Some(AerodynamicStage::Second),
        )
        .unwrap();
        let failure = TailFlightTickError::Dynamics(DynamicsError::Load(LoadError::Aerodynamic(
            AerodynamicEvaluationError::Hybrid(hybrid),
        )));
        let mut finalization = source.finalization().unwrap();
        finalization.reason = failure.end_reason();
        finalization.disposition = FlightRecordDisposition::Failed;
        finalization.failure = Some(failure);
        let record = FlightRecord::try_from_finalized_samples(
            source.header(),
            source.samples().to_vec(),
            finalization,
        )
        .unwrap();
        let document = TailFlightRecordDocument::from_record(
            &record,
            DifficultySettings::custom(
                InformationLevel::Full,
                AssistanceLevel::Manual,
                WeatherClass::Calm,
            ),
            current_identity(),
        )
        .unwrap();
        let restored = TailFlightRecordDocument::decode_json(&document.encode_json().unwrap())
            .unwrap()
            .to_finalized_core_record()
            .unwrap();
        assert_eq!(
            TailFlightRecordFinalizationDocument::try_from_core(finalization).unwrap(),
            document.finalization
        );
        assert_eq!(restored.finalization(), record.finalization());
        assert_eq!(restored.samples(), record.samples());
        assert_eq!(
            restored.sample_at_seconds(0.005),
            record.sample_at_seconds(0.005)
        );
        assert_eq!(restored.summary(), record.summary());
        assert!(restored.personal_best_candidate_score().is_none());
        assert!(document.personal_best_candidate_score().unwrap().is_none());
    }
}

#[test]
fn v6_requires_explicit_failure_field_and_consistent_reason() {
    let mut json = serde_json::to_value(document()).unwrap();
    json["finalization"]
        .as_object_mut()
        .unwrap()
        .remove("failure");
    assert_eq!(
        TailFlightRecordDocument::decode_json(&serde_json::to_vec(&json).unwrap()),
        Err(FlightRecordFormatError::InvalidJson)
    );
    let mut invalid = document();
    invalid.finalization.failure = Some(TailTickFailureDocument::TickOverflow);
    assert_eq!(
        invalid.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    invalid.finalization.reason = FlightRecordEndReasonDocument::OutOfValidEnvelope;
    invalid.finalization.disposition = FlightRecordDispositionDocument::Failed;
    assert_eq!(
        invalid.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    invalid.finalization.failure = None;
    assert_eq!(
        invalid.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    invalid.finalization.failure = Some(TailTickFailureDocument::TickOverflow);
    invalid.finalization.reason = FlightRecordEndReasonDocument::FatalSimulationError;
    assert!(invalid.validate().is_ok());
}

#[test]
fn archive_rejects_impossible_control_incidence_diagnostics() {
    for diagnostic in [
        serde_json::json!({"site":"static_polar","cause":"outside_envelope",
            "limit":"global_beta","stage":"fourth"}),
        serde_json::json!({"site":"tail_incidence","cause":"outside_envelope",
            "limit":"elevator_incidence","stage":"fourth"}),
        serde_json::json!({"site":"datum","cause":"non_finite","limit":null,"stage":null}),
        serde_json::json!({"site":"tail_incidence","cause":{"wind":"outside_grid"},
            "limit":null,"stage":null}),
    ] {
        let mut value = serde_json::to_value(document()).unwrap();
        value["finalization"]["reason"] = "fatal_simulation_error".into();
        value["finalization"]["disposition"] = "failed".into();
        value["finalization"]["failure"] = serde_json::json!({"control":{"incidence":diagnostic}});
        assert_eq!(
            TailFlightRecordDocument::decode_json(&serde_json::to_vec(&value).unwrap()),
            Err(FlightRecordFormatError::InvalidRecord)
        );
    }
}

#[test]
fn v6_archive_round_trip_keeps_named_physical_controls_and_saved_outputs() {
    let document = document();
    let archive = TailFlightRecordDocument::decode_json(&document.encode_json().unwrap()).unwrap();
    assert_eq!(archive, document.clone());
    let restored = archive.to_finalized_core_record().unwrap();
    assert_eq!(
        TailFlightRecordFinalizationDocument::try_from_core(restored.finalization().unwrap())
            .unwrap(),
        document.finalization
    );
    assert_eq!(restored.header().scenario.controller_identity, None);
    assert_eq!(
        restored
            .header()
            .execution
            .and_then(birdman_game_core::ControllerExecution::builtin_mode),
        None
    );
    assert_eq!(
        archive.encode_json().unwrap(),
        document.encode_json().unwrap()
    );
    let saved = restored.samples()[1].controls;
    let FlightRecordControls {
        incidence,
        input_from_previous: Some(input),
    } = saved
    else {
        panic!("expected paired tail data");
    };
    assert_eq!(incidence, TailIncidence::try_new(0.008, -0.018).unwrap());
    assert_eq!(
        input.fbw_incidence_target(),
        Some(TailIncidence::try_new(-0.01, 0.0).unwrap())
    );
    assert_eq!(
        input.mixed_incidence_target(),
        Some(TailIncidence::try_new(-0.055, 0.025).unwrap())
    );
    assert_eq!(
        input.pilot_position_command(),
        TailPilotPositionCommand::Set(TailPilotPositionIntent::try_new(0.2).unwrap())
    );
    assert_eq!(
        restored.sample_at_time(0, 0.25).unwrap().actuators,
        saved.actuators()
    );
    assert_eq!(
        restored.sample_at_seconds(0.005).unwrap().actuators,
        saved.actuators()
    );
    assert_eq!(
        restored.samples()[1]
            .flight_state
            .angular_velocity_body()
            .components(),
        [0.12, 0.13, -0.14]
    );
}

#[test]
fn archive_round_trip_preserves_a_produced_attitude_bit_for_bit() {
    // A produced attitude whose components are not a fixed point of the
    // try_new normalization: reconstructing the archive through try_new
    // would change every component, so the reconstruction must preserve
    // the stored components exactly.
    let witness = [
        -0.9238682578789561,
        -0.0018905878155130766,
        -0.004564282745068991,
        0.3826787622594677,
    ];
    let mut document = document();
    document.samples[0].state.attitude_body_to_ned = witness;
    let archive = TailFlightRecordDocument::decode_json(&document.encode_json().unwrap()).unwrap();
    let restored = archive.to_finalized_core_record().unwrap();
    assert_eq!(
        restored.samples()[0]
            .flight_state
            .attitude_body_to_ned()
            .components(),
        witness
    );
}

#[test]
fn obsolete_versions_are_rejected_before_deserializing_their_payload() {
    for version in 1..=5 {
        let json = serde_json::json!({"schema_version": version});
        assert_eq!(
            TailFlightRecordDocument::decode_json(&serde_json::to_vec(&json).unwrap()),
            Err(FlightRecordFormatError::UnsupportedSchemaVersion)
        );
    }
}

#[test]
fn schema_seven_retains_held_coefficients_and_preserves_unrecorded_schema_six() {
    let legacy = document();
    assert_eq!(legacy.schema_version, 6);
    let legacy_json = legacy.encode_json().unwrap();
    assert!(
        !String::from_utf8(legacy_json.clone())
            .unwrap()
            .contains("wing_bending_factor")
    );
    let legacy_core = TailFlightRecordDocument::decode_json(&legacy_json)
        .unwrap()
        .to_finalized_core_record()
        .unwrap();
    assert!(
        legacy_core
            .samples()
            .iter()
            .all(|sample| sample.wing_bending_factor.is_none())
    );
    let mut current = legacy.clone();
    current.schema_version = 7;
    current.samples[0].wing_bending_factor = Some(0.5);
    current.samples[1].wing_bending_factor = Some(1.5);
    let encoded = current.encode_json().unwrap();
    let decoded = TailFlightRecordDocument::decode_json(&encoded).unwrap();
    assert_eq!(decoded, current);
    let core = decoded.to_finalized_core_record().unwrap();
    assert_eq!(
        core.sample_at_time(0, 0.0)
            .unwrap()
            .wing_bending_factor
            .unwrap()
            .value(),
        0.5
    );
    assert_eq!(
        core.sample_at_time(0, 0.25)
            .unwrap()
            .wing_bending_factor
            .unwrap()
            .value(),
        1.5
    );
    let csv = tail_csv_rows(&decoded);
    assert_eq!(csv_value(&csv, 1, "log_export_version"), "4");
    assert_eq!(csv_value(&csv, 1, "row_kind"), "sample");
    assert_eq!(csv_value(&csv, 2, "wing_bending_factor"), "1.5");
    for invalid in [
        TailFlightRecordDocument {
            controller_fault: None,
            schema_version: 6,
            ..current.clone()
        },
        TailFlightRecordDocument {
            controller_fault: None,
            schema_version: 7,
            ..legacy
        },
    ] {
        assert_eq!(
            invalid.validate(),
            Err(FlightRecordFormatError::InvalidRecord)
        );
    }
    current.samples[1].wing_bending_factor = Some(f64::INFINITY);
    assert_eq!(
        current.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
}

#[test]
fn schema_eight_tail_wrenches_roundtrip_and_keep_recorded_times() {
    let mut archive = document();
    archive.schema_version = 8;
    let initial = TailWrenchDocument {
        force_frd_n: [1.0, -2.0, 3.0],
        moment_about_datum_frd_nm: [4.0, 5.0, 6.0],
    };
    let terminal = TailWrenchDocument {
        force_frd_n: [7.0, 8.0, 9.0],
        moment_about_datum_frd_nm: [-1.0, -2.0, -3.0],
    };
    for sample in &mut archive.samples {
        sample.wing_bending_factor = Some(1.0);
    }
    archive.samples[0].tail_wrenches = Some([Some(initial), None]);
    archive.samples[1].tail_wrenches = Some([Some(terminal), None]);
    let bytes = archive.encode_json().unwrap();
    let decoded = TailFlightRecordDocument::decode_json(&bytes).unwrap();
    assert_eq!(decoded, archive);
    let record = decoded.to_finalized_core_record().unwrap();
    let force = |sample: birdman_game_core::FlightRecordPlaybackSample| {
        sample.tail_wrenches.unwrap()[0]
            .unwrap()
            .force_body_newtons()
            .components()
    };
    assert_eq!(
        force(record.sample_at_time(0, 0.25).unwrap()),
        initial.force_frd_n
    );
    assert_eq!(
        force(record.sample_at_time(0, 0.5).unwrap()),
        terminal.force_frd_n
    );
    let csv = tail_csv_rows(&decoded);
    assert_eq!(csv_value(&csv, 1, "log_export_version"), "5");
    assert_eq!(csv_value(&csv, 2, "horizontal_tail_force_frd_x_n"), "7");
    assert_eq!(csv_value(&csv, 2, "vertical_tail_force_frd_x_n"), "");
    let mut exact = archive.clone();
    exact.schema_version = 9;
    exact.control_identity.aircraft_sha256 = Some("0123456789abcdef".repeat(4));
    let previous_profile = serde_json::json!({
        "comparison_version": 4,
        "conditions": {"control_mode": {"kind": "shared", "authority": 0.3},
            "controller_profile": {"pitch_gain": 0.2, "slew": 1.0,
                "angle_of_attack_guard": null}},
        "build": {"original": "旧方式"},
    });
    exact.identity_metadata =
        crate::FlightRecordIdentityMetadata::Unrecognized(previous_profile.clone());
    let exact = TailFlightRecordDocument::decode_json(&exact.encode_json().unwrap()).unwrap();
    let exact_record = exact.to_finalized_core_record().unwrap();
    assert_eq!(exact_record.header().scenario.controller_identity, None);
    assert_eq!(
        exact_record
            .header()
            .execution
            .and_then(birdman_game_core::ControllerExecution::builtin_mode),
        Some(birdman_game_core::ControlMode::Shared(
            birdman_game_core::FbwAuthority::try_new(0.3).unwrap(),
        ))
    );
    assert_eq!(
        serde_json::to_value(&exact.identity_metadata).unwrap(),
        previous_profile
    );
    assert_eq!(
        exact.recorded_control_mode(),
        Some(crate::FlightRecordControlMode::Shared { authority: 0.3 })
    );
    assert!(
        crate::TailPersonalBestSelection::try_new(&exact)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        exact.encode_json().unwrap(),
        serde_json::to_vec(&exact).unwrap()
    );
    let csv = tail_csv_rows(&exact);
    assert_eq!(csv_value(&csv, 1, "log_export_version"), "6");
    assert_eq!(
        csv_value(&csv, 1, "aircraft_source_sha256"),
        "0123456789abcdef".repeat(4)
    );
    let mut downgraded = archive.clone();
    downgraded.schema_version = 7;
    assert_eq!(
        downgraded.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    let mut incomplete = archive.clone();
    incomplete.samples[1].tail_wrenches = None;
    assert_eq!(
        incomplete.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    let mut invalid = archive.clone();
    invalid.samples[0].tail_wrenches.as_mut().unwrap()[0]
        .as_mut()
        .unwrap()
        .force_frd_n[0] = f64::NAN;
    assert_eq!(
        invalid.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    let mut legacy = document();
    legacy.schema_version = 7;
    legacy.header.physics_model_version = 5;
    for sample in &mut legacy.samples {
        sample.wing_bending_factor = Some(1.0);
    }
    let restored = TailFlightRecordDocument::decode_json(&legacy.encode_json().unwrap()).unwrap();
    assert!(
        restored
            .to_finalized_core_record()
            .unwrap()
            .samples()
            .iter()
            .all(|sample| sample.tail_wrenches.is_none())
    );
    assert!(restored.personal_best_candidate_score().unwrap().is_none());
    assert_eq!(
        csv_value(&tail_csv_rows(&restored), 1, "log_export_version"),
        "4"
    );
}

#[test]
fn schema_eight_boundary_retains_the_right_side_tail_wrench() {
    let mut archive = document();
    let TailFlightRecordControlsDocument::TailIncidence {
        physical_incidence,
        input_from_previous: Some(input),
    } = archive.samples[1].controls.clone()
    else {
        panic!("expected input");
    };
    let before = TailWrenchDocument {
        force_frd_n: [1.0, 0.0, 0.0],
        moment_about_datum_frd_nm: [0.0; 3],
    };
    let after = TailWrenchDocument {
        force_frd_n: [2.0, 0.0, 0.0],
        moment_about_datum_frd_nm: [0.0; 3],
    };
    archive.schema_version = 8;
    archive.samples.truncate(1);
    archive.samples[0].wing_bending_factor = Some(1.0);
    archive.samples[0].tail_wrenches = Some([Some(before), None]);
    archive.finalization.terminal_fraction = 0.0;
    archive.finalization.boundary_event = Some(TailFlightRecordBoundaryEventDocument {
        physical_incidence,
        input,
        wing_bending_factor: 1.0,
        tail_wrenches: Some([Some(after), None]),
        drag_breakdown: None,
    });
    let decoded = TailFlightRecordDocument::decode_json(&archive.encode_json().unwrap()).unwrap();
    let record = decoded.to_finalized_core_record().unwrap();
    assert_eq!(
        record.samples()[0].tail_wrenches.unwrap()[0]
            .unwrap()
            .force_body_newtons()
            .components(),
        before.force_frd_n
    );
    assert_eq!(
        record.terminal_sample().unwrap().tail_wrenches.unwrap()[0]
            .unwrap()
            .force_body_newtons()
            .components(),
        after.force_frd_n
    );
    let csv = tail_csv_rows(&decoded);
    assert_eq!(csv_value(&csv, 2, "row_kind"), "boundary_event");
    assert_eq!(csv_value(&csv, 2, "horizontal_tail_force_frd_x_n"), "2");
}

#[test]
fn previous_physics_records_remain_readable_and_current_pb_is_separate() {
    for version in [6, 7, 8] {
        let mut previous = document();
        previous.header.physics_model_version = version;
        let restored =
            TailFlightRecordDocument::decode_json(&previous.encode_json().unwrap()).unwrap();
        assert_eq!(restored.header.physics_model_version, version);
        assert!(restored.to_finalized_core_record().is_ok());
        assert!(restored.personal_best_candidate_score().unwrap().is_none());
    }
}

#[test]
fn schema_seven_boundary_event_roundtrips_and_exports_a_distinct_same_time_csv_row() {
    let mut document = document();
    let TailFlightRecordControlsDocument::TailIncidence {
        physical_incidence,
        input_from_previous: Some(input),
    } = document.samples[1].controls.clone()
    else {
        panic!("expected recorded interval input");
    };
    document.schema_version = 7;
    document.samples.truncate(1);
    document.samples[0].wing_bending_factor = Some(0.5);
    document.finalization.terminal_fraction = 0.0;
    document.finalization.boundary_event = Some(TailFlightRecordBoundaryEventDocument {
        physical_incidence,
        input,
        wing_bending_factor: 2.0,
        tail_wrenches: None,
        drag_breakdown: None,
    });
    let json = document.encode_json().unwrap();
    let decoded = TailFlightRecordDocument::decode_json(&json).unwrap();
    assert_eq!(decoded, document);
    let record = decoded.to_finalized_core_record().unwrap();
    assert_eq!(record.samples().len(), 1);
    assert_eq!(
        record.samples()[0].wing_bending_factor.unwrap().value(),
        0.5
    );
    let terminal = record.sample_at_seconds(0.0).unwrap();
    assert_eq!(terminal.wing_bending_factor.unwrap().value(), 2.0);
    assert_eq!(terminal.actuators, physical_incidence.to_core().unwrap());
    assert_eq!(
        terminal.input,
        Some(input.to_core(physical_incidence).unwrap())
    );
    let rows = tail_csv_rows(&decoded);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.len() == rows[0].len()));
    assert_eq!(csv_value(&rows, 1, "time_s"), csv_value(&rows, 2, "time_s"));
    assert_eq!(csv_value(&rows, 1, "row_kind"), "sample");
    assert_eq!(csv_value(&rows, 2, "row_kind"), "boundary_event");
    assert_eq!(csv_value(&rows, 2, "input_available"), "true");
    assert_eq!(csv_value(&rows, 2, "wing_bending_factor"), "2");
    assert_eq!(
        csv_value(&rows, 2, "acceleration_estimate_status"),
        "same_time_boundary"
    );
    assert_eq!(
        csv_value(&rows, 2, "estimated_datum_acceleration_ned_n_mps2"),
        ""
    );
    assert_eq!(decoded.encode_json().unwrap(), json);
    assert_eq!(
        record
            .header()
            .execution
            .and_then(birdman_game_core::ControllerExecution::builtin_mode),
        None
    );
}

#[test]
fn unknown_corrupt_or_surplus_control_schemas_are_rejected() {
    for version in [0, TAIL_FLIGHT_RECORD_SCHEMA_VERSION + 1, u32::MAX] {
        let mut value = serde_json::to_value(document()).unwrap();
        value["schema_version"] = version.into();
        assert_eq!(
            TailFlightRecordDocument::decode_json(&serde_json::to_vec(&value).unwrap()),
            Err(FlightRecordFormatError::UnsupportedSchemaVersion)
        );
    }
    for mutation in 0..5 {
        let mut value = serde_json::to_value(document()).unwrap();
        match mutation {
            0 => value["samples"][0]["controls"]["layout"] = "legacy_three_axis".into(),
            1 => value["samples"][0]["controls"]["physical_incidence"]["roll_rad"] = 0.0.into(),
            2 => value["control_identity"]
                .as_object_mut()
                .unwrap()
                .remove("controller_profile_id")
                .map(|_| ())
                .unwrap(),
            3 => {
                value["samples"][1]["controls"]["input_from_previous"]["pilot_position_command"] =
                    serde_json::json!({"kind":"hold","normalized":0.2})
            }
            4 => value["unexpected"] = true.into(),
            _ => unreachable!(),
        }
        assert_eq!(
            TailFlightRecordDocument::decode_json(&serde_json::to_vec(&value).unwrap()),
            Err(FlightRecordFormatError::InvalidJson)
        );
    }
    let mut invalid = document();
    let TailFlightRecordControlsDocument::TailIncidence {
        physical_incidence, ..
    } = &mut invalid.samples[1].controls;
    physical_incidence.horizontal_tail_rad = core::f64::consts::PI.next_up();
    assert_eq!(
        invalid.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    let mut invalid = document();
    invalid.samples[1].state.datum_velocity_ned_mps[0] = f64::INFINITY;
    assert_eq!(
        invalid.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
}

#[test]
fn personal_best_does_not_mix_distinct_model_controller_identity() {
    let candidate = keyed(current_document());
    let candidate_archive = candidate.clone();
    assert_eq!(
        compare_tail_personal_best_records(&candidate_archive, &candidate_archive).unwrap(),
        Some(PersonalBestComparison::EqualScore)
    );
    for change in 0..4 {
        let mut existing = candidate.clone();
        match change {
            0 => {
                existing.control_identity.aircraft_configuration_id =
                    "different-aircraft-configuration".into()
            }
            1 => existing.control_identity.controller_profile_id = "other-tail-feedback".into(),
            2 => existing.header.aircraft_model_version += 1,
            3 => existing.control_identity.controller_sha256 = Some("33".repeat(32)),
            _ => unreachable!(),
        }
        let existing = keyed(existing);
        assert_eq!(
            compare_tail_personal_best_records(&candidate_archive, &existing).unwrap(),
            Some(PersonalBestComparison::DifferentConfiguration)
        );
    }
}

#[test]
fn previous_physics_archives_retain_original_bytes_and_exclude_personal_bests() {
    for version in [4, 6] {
        let mut previous = document();
        previous.schema_version = 7;
        previous.header.physics_model_version = version;
        for sample in &mut previous.samples {
            sample.wing_bending_factor = Some(1.0);
        }
        previous.identity_metadata = crate::FlightRecordIdentityMetadata::Unrecognized(
            serde_json::json!({"comparison_version": 2, "conditions": {"saved": true}}),
        );
        previous.header.personal_best_key = Some([
            99, 248, 110, 33, 196, 207, 121, 204, 161, 168, 60, 249, 24, 208, 74, 193, 71, 91, 225,
            154, 43, 48, 99, 125, 5, 95, 126, 211, 240, 181, 147, 73,
        ]);
        let original = previous.encode_json().unwrap();
        let restored = TailFlightRecordDocument::decode_json(&original).unwrap();
        assert_eq!(restored.encode_json().unwrap(), original);
        assert_eq!(restored, previous);
        assert!(restored.personal_best_candidate_score().unwrap().is_none());
        assert!(
            crate::TailPersonalBestSelection::try_new(&restored)
                .unwrap()
                .is_none()
        );
    }
    let mut fixed_shape = document();
    fixed_shape.header.physics_model_version = 4;
    let fixed_bytes = fixed_shape.encode_json().unwrap();
    assert_eq!(
        TailFlightRecordDocument::decode_json(&fixed_bytes)
            .unwrap()
            .encode_json()
            .unwrap(),
        fixed_bytes
    );
    assert!(
        crate::TailPersonalBestSelection::try_new(&fixed_shape)
            .unwrap()
            .is_none()
    );
}

#[test]
fn personal_best_initial_shape_is_current_and_preserves_schema_six_key() {
    let mut legacy = document();
    legacy.header.physics_model_version = 3;
    assert_eq!(legacy.schema_version, 6);
    legacy.identity_metadata = crate::FlightRecordIdentityMetadata::Unrecognized(
        serde_json::json!({"comparison_version": 2, "conditions": {"saved": true}}),
    );
    legacy.header.personal_best_key = Some([
        174, 242, 124, 128, 134, 113, 202, 217, 195, 246, 85, 74, 192, 93, 89, 122, 93, 235, 77,
        100, 244, 101, 87, 227, 166, 248, 160, 89, 62, 108, 0, 0,
    ]);
    let current = current_document();
    let current = keyed(current);
    let mut other = current.clone();
    other.samples[0].wing_bending_factor = Some(1.5);
    let other = keyed(other);
    assert_eq!(
        compare_tail_personal_best_records(&current, &other).unwrap(),
        Some(PersonalBestComparison::DifferentConfiguration)
    );
    assert_eq!(
        compare_tail_personal_best_records(&legacy, &current).unwrap(),
        None
    );
    let original = legacy.encode_json().unwrap();
    let restored = TailFlightRecordDocument::decode_json(&original).unwrap();
    assert_eq!(restored.encode_json().unwrap(), original);
    assert_eq!(
        restored.header.personal_best_key,
        legacy.header.personal_best_key
    );
    assert!(
        restored
            .to_finalized_core_record()
            .unwrap()
            .samples()
            .iter()
            .all(|sample| sample.wing_bending_factor.is_none())
    );
    assert!(
        crate::TailPersonalBestSelection::try_new(&restored)
            .unwrap()
            .is_none()
    );
    assert!(restored.personal_best_candidate_score().unwrap().is_none());
}

fn tail_key(
    record: &TailFlightRecordDocument,
    mode: birdman_game_core::ControlMode,
    hashes: crate::FlightRecordSourceFingerprints,
) -> Result<Option<PersonalBestKey>, FlightRecordFormatError> {
    let difficulty = record.header.difficulty.resolved_settings();
    let sealed = record.clone().with_personal_best_configuration(
        crate::TailPersonalBestConfiguration {
            scenario: record.scenario_identity(),
            difficulty,
            identity: &record.control_identity,
            execution: birdman_game_core::ControllerExecution::BuiltIn { mode },
        },
        birdman_game_core::CourseAxis::try_new(1.0, 0.0).unwrap(),
        test_build(hashes),
    )?;
    crate::canonical_tail_personal_best_key(&sealed)
}

fn test_build(
    source_fingerprints: crate::FlightRecordSourceFingerprints,
) -> crate::FlightRecordBuildProvenance {
    crate::FlightRecordBuildProvenance {
        source_fingerprints,
        cargo_lock_sha256: [5; 32],
        rustc_version: None,
        target: None,
        profile: None,
        declared_source_commit: None,
    }
}

fn keyed(mut record: TailFlightRecordDocument) -> TailFlightRecordDocument {
    if let Some(descriptor) = record.control_identity.execution.as_mut() {
        descriptor.controller_id = record.control_identity.controller_profile_id.clone();
        descriptor.controller_sha256 = record.control_identity.controller_sha256.clone().unwrap();
    }
    let difficulty = record.header.difficulty.resolved_settings();
    let configuration = crate::TailPersonalBestConfiguration {
        scenario: record.scenario_identity(),
        difficulty,
        identity: &record.control_identity,
        execution: birdman_game_core::ControllerExecution::BuiltIn {
            mode: birdman_game_core::ControlMode::Manual,
        },
    };
    record
        .clone()
        .with_personal_best_configuration(
            configuration,
            birdman_game_core::CourseAxis::try_new(1.0, 0.0).unwrap(),
            test_build(crate::FlightRecordSourceFingerprints {
                scenario: [1; 32],
                aircraft: [2; 32],
                environment: [3; 32],
                physics_build: [4; 32],
            }),
        )
        .unwrap()
}

#[test]
fn current_producer_seals_controller_identity_and_known_authority() {
    let source = current_document();
    let core = source.to_finalized_core_record().unwrap();
    assert_eq!(
        core.header().scenario.controller_identity,
        Some(crate::controller_identity(
            &source.control_identity.controller_profile_id,
            source
                .control_identity
                .controller_sha256
                .as_deref()
                .unwrap(),
        ))
    );
    let rebuilt = TailFlightRecordDocument::from_record(
        &core,
        source.header.difficulty.resolved_settings(),
        source.control_identity.clone(),
    )
    .unwrap();
    assert_eq!(rebuilt, source);
    let mut mismatch = current_identity();
    mismatch.controller_sha256 = Some("33".repeat(32));
    assert_eq!(
        TailFlightRecordDocument::from_record(
            &core,
            source.header.difficulty.resolved_settings(),
            mismatch,
        ),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    for missing in 0..3 {
        let mut invalid = source.clone();
        match missing {
            0 => invalid.control_identity.controller_sha256 = None,
            1 => invalid.header.control_mode = None,
            2 => invalid.control_identity.aircraft_sha256 = None,
            _ => unreachable!(),
        }
        assert_eq!(
            invalid.validate(),
            Err(FlightRecordFormatError::InvalidRecord)
        );
    }
    for missing in 0..2 {
        let mut header = core.header();
        if missing == 0 {
            header.scenario.controller_identity = None;
        } else {
            header.execution = None;
        }
        let unknown = FlightRecord::try_from_finalized_samples(
            header,
            core.samples().to_vec(),
            core.finalization().unwrap(),
        )
        .unwrap();
        assert_eq!(
            TailFlightRecordDocument::from_record(
                &unknown,
                source.header.difficulty.resolved_settings(),
                source.control_identity.clone(),
            ),
            Err(FlightRecordFormatError::InvalidRecord)
        );
    }
    let legacy = document().to_finalized_core_record().unwrap();
    assert_eq!(
        TailFlightRecordDocument::from_record(
            &legacy,
            source.header.difficulty.resolved_settings(),
            source.control_identity,
        ),
        Err(FlightRecordFormatError::InvalidRecord)
    );
}

#[test]
fn tail_canonical_key_separates_controller_source_and_initial_state() {
    let source = keyed(current_document());
    let key = crate::canonical_tail_personal_best_key(&source)
        .unwrap()
        .unwrap();
    // Document content owns PID/guard parameters; PB hashes its exact source SHA.
    let mut controller = source.clone();
    controller.control_identity.controller_sha256 = Some("33".repeat(32));
    let mut initial = source.clone();
    initial.samples[0].state.pilot_position_m += 0.01;
    for changed in [controller, initial] {
        assert_ne!(
            crate::canonical_tail_personal_best_key(&keyed(changed)).unwrap(),
            Some(key)
        );
    }
}

#[test]
fn tail_key_groups_equivalent_settings_and_selection_uses_identity() {
    use birdman_game_core::ControlMode;
    let mut source = current_document();
    let hashes = crate::FlightRecordSourceFingerprints {
        scenario: [1; 32],
        aircraft: [2; 32],
        environment: [3; 32],
        physics_build: [4; 32],
    };
    source.header.difficulty = DifficultySettings::preset(crate::DifficultyPreset::Realistic)
        .unwrap()
        .into();
    let key = tail_key(&source, ControlMode::Manual, hashes)
        .unwrap()
        .unwrap();
    let mut equivalent = source.clone();
    equivalent.header.difficulty = DifficultySettings::custom(
        InformationLevel::Realistic,
        AssistanceLevel::Manual,
        WeatherClass::Typical,
    )
    .into();
    assert_eq!(
        tail_key(&equivalent, ControlMode::Manual, hashes).unwrap(),
        Some(key)
    );
    let hud_key = |settings: DifficultySettings| {
        let mut record = source.clone();
        record.header.difficulty = settings.into();
        tail_key(&record, ControlMode::Manual, hashes).unwrap()
    };
    let full = DifficultySettings::custom(
        InformationLevel::Full,
        AssistanceLevel::Manual,
        WeatherClass::Typical,
    );
    let custom = full.with_information(InformationLevel::Custom);
    assert_eq!(hud_key(full), hud_key(custom));
    assert_eq!(
        hud_key(full),
        hud_key(custom.with_hud_cue(crate::HudCue::Warnings, false))
    );
    for cue in [
        crate::HudCue::Telemetry,
        crate::HudCue::Attitude,
        crate::HudCue::Wind,
        crate::HudCue::FlightPath,
        crate::HudCue::AngleOfAttack,
    ] {
        assert_ne!(hud_key(full), hud_key(custom.with_hud_cue(cue, false)));
    }
    let standard = full.with_information(InformationLevel::Standard);
    assert_eq!(
        hud_key(standard),
        hud_key(full.with_information(InformationLevel::Realistic))
    );
    assert_ne!(
        hud_key(standard),
        hud_key(standard.with_information(InformationLevel::Custom))
    );
    let minimal = full.with_information(InformationLevel::Minimal);
    assert_ne!(
        hud_key(minimal),
        hud_key(minimal.with_hud_profile(crate::HudProfile::new(
            false, false, false, false, false, false
        )))
    );
    let candidate = keyed(source);
    assert_eq!(
        tail_key(&candidate, ControlMode::Manual, hashes).unwrap(),
        Some(key)
    );
    let mut selection = crate::TailPersonalBestSelection::try_new(&candidate)
        .unwrap()
        .unwrap();
    assert_eq!(
        crate::canonical_tail_personal_best_key(&candidate).unwrap(),
        Some(selection.key())
    );
    let mut other_identity = candidate.clone();
    other_identity
        .control_identity
        .aircraft_configuration_id
        .push_str("-oracle");
    assert_ne!(
        crate::canonical_tail_personal_best_key(&other_identity).unwrap(),
        Some(selection.key())
    );
    selection
        .consider_existing(2, &keyed(other_identity))
        .unwrap();
    assert_eq!(selection.selected_existing_id(), None);
    selection.consider_existing(3, &candidate.clone()).unwrap();
    selection.consider_existing(4, &candidate.clone()).unwrap();
    assert_eq!(selection.selected_existing_id(), Some(3));
    assert_eq!(selection.key(), key);
    assert_eq!(
        selection.consider_existing(0, &candidate),
        Err(FlightRecordFormatError::InvalidRecord)
    );
}

#[test]
fn comparison_metadata_preserves_unranked_archives_and_rejects_forged_current_keys() {
    let current = keyed(current_document());
    assert_eq!(
        TailFlightRecordDocument::decode_json(&current.encode_json().unwrap()).unwrap(),
        current
    );
    let mut previous_method = serde_json::to_value(&current.identity_metadata).unwrap();
    previous_method["comparison_version"] = serde_json::json!(2);
    for metadata in [
        serde_json::Value::Null,
        serde_json::json!({"future": [1, 2, 3]}),
        serde_json::json!({"comparison_version": 999, "future": {"name": "未対応方式"}}),
        serde_json::json!({"comparison_version": crate::PERSONAL_BEST_COMPARISON_VERSION}),
        previous_method,
        serde_json::json!({"comparison_version": "長".repeat(150_000)}),
    ] {
        let mut value = serde_json::to_value(&current).unwrap();
        value["identity_metadata"] = metadata.clone();
        let saved = serde_json::to_vec(&value).unwrap();
        let archive = TailFlightRecordDocument::decode_json(&saved).unwrap();
        assert_eq!(
            archive.header.personal_best_key,
            current.header.personal_best_key
        );
        assert!(
            crate::TailPersonalBestSelection::try_new(&archive)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            compare_tail_personal_best_records(&current, &archive).unwrap(),
            None
        );
        assert_eq!(
            serde_json::to_value(&archive).unwrap()["identity_metadata"],
            metadata
        );
        let csv = archive.encode_csv().unwrap();
        assert!(csv.len() < 16_384);
        let rows = tail_csv_rows(&archive);
        assert_eq!(
            csv_value(&rows, 1, "personal_best_comparison_status"),
            "unrecognized"
        );
        assert_eq!(csv_value(&rows, 1, "build_target_json"), "");
    }
    let mut old = current.clone();
    old.identity_metadata = crate::FlightRecordIdentityMetadata::Unspecified;
    let old_bytes = old.encode_json().unwrap();
    assert!(
        !serde_json::to_value(&old)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("identity_metadata")
    );
    assert_eq!(
        TailFlightRecordDocument::decode_json(&old_bytes)
            .unwrap()
            .encode_json()
            .unwrap(),
        old_bytes
    );
    assert!(
        crate::TailPersonalBestSelection::try_new(&old)
            .unwrap()
            .is_none()
    );
    let mut forged = current.clone();
    forged.header.personal_best_key = Some([0x55; 32]);
    assert_eq!(
        forged.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    assert_eq!(
        crate::TailPersonalBestSelection::try_new(&forged),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    assert_eq!(
        compare_tail_personal_best_records(&current, &forged),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    let mut selection = crate::TailPersonalBestSelection::try_new(&current)
        .unwrap()
        .unwrap();
    assert_eq!(
        selection.consider_existing(1, &forged),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    assert_eq!(selection.selected_existing_id(), None);
}

#[test]
fn build_provenance_changes_do_not_split_comparisons_and_resolved_authority_does() {
    let current = keyed(current_document());
    let mut other_build = current.clone();
    let crate::FlightRecordIdentityMetadata::Resolved(identity) =
        &mut other_build.identity_metadata
    else {
        panic!("resolved metadata");
    };
    identity.build.source_fingerprints.scenario = [10; 32];
    identity.build.source_fingerprints.aircraft = [11; 32];
    identity.build.source_fingerprints.environment = [12; 32];
    identity.build.source_fingerprints.physics_build = [13; 32];
    identity.build.cargo_lock_sha256 = [14; 32];
    identity.build.rustc_version = Some("rustc test-version".into());
    identity.build.target = Some("wasm32-unknown-unknown".into());
    identity.build.profile = Some("release".into());
    identity.build.declared_source_commit = Some("a".repeat(40));
    assert_ne!(
        other_build.encode_json().unwrap(),
        current.encode_json().unwrap()
    );
    assert_eq!(
        compare_tail_personal_best_records(&current, &other_build).unwrap(),
        Some(PersonalBestComparison::EqualScore)
    );
    let rows = tail_csv_rows(&other_build);
    assert_eq!(
        csv_value(&rows, 1, "personal_best_comparison_version"),
        alloc::format!("{}", crate::PERSONAL_BEST_COMPARISON_VERSION)
    );
    assert_eq!(
        csv_value(&rows, 1, "build_target_json"),
        "\"wasm32-unknown-unknown\""
    );
    assert_eq!(csv_value(&rows, 1, "build_physics_sha256"), "0d".repeat(32));
    let mut bounded = current.clone();
    let crate::FlightRecordIdentityMetadata::Resolved(identity) = &mut bounded.identity_metadata
    else {
        panic!("resolved metadata");
    };
    identity.build.rustc_version = Some("a".repeat(256));
    assert!(bounded.validate().is_ok());
    let crate::FlightRecordIdentityMetadata::Resolved(identity) = &mut bounded.identity_metadata
    else {
        panic!("resolved metadata");
    };
    identity.build.rustc_version.as_mut().unwrap().push('a');
    assert_eq!(
        bounded.validate(),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    let mut external = current.clone();
    let crate::FlightRecordIdentityMetadata::Resolved(identity) = &mut external.identity_metadata
    else {
        panic!("resolved metadata");
    };
    identity.build.rustc_version = Some("=1+1".into());
    identity.build.target = Some("+SUM(1,2)".into());
    identity.build.profile = Some("@formula\"value".into());
    let rows = tail_csv_rows(&external);
    for (column, expected) in [
        ("build_rustc_version_json", "=1+1"),
        ("build_target_json", "+SUM(1,2)"),
        ("build_profile_json", "@formula\"value"),
    ] {
        let cell = csv_value(&rows, 1, column);
        assert!(cell.starts_with('"'));
        assert_eq!(serde_json::from_str::<String>(cell).unwrap(), expected);
    }
    let mut assisted = current_document();
    assisted.header.difficulty.assistance = super::super::FlightRecordAssistanceDocument::Assisted;
    let hashes = current
        .identity_metadata
        .resolved()
        .unwrap()
        .build
        .source_fingerprints;
    assisted.header.control_mode = Some(crate::FlightRecordControlMode::Shared { authority: 0.1 });
    let first = tail_key(
        &assisted,
        birdman_game_core::ControlMode::Shared(
            birdman_game_core::FbwAuthority::try_new(0.1).unwrap(),
        ),
        hashes,
    )
    .unwrap();
    assisted.header.control_mode = Some(crate::FlightRecordControlMode::Shared { authority: 0.3 });
    let second = tail_key(
        &assisted,
        birdman_game_core::ControlMode::Shared(
            birdman_game_core::FbwAuthority::try_new(0.3).unwrap(),
        ),
        hashes,
    )
    .unwrap();
    assert_ne!(first, second);
    let mut changed_course = current.clone();
    let crate::FlightRecordIdentityMetadata::Resolved(identity) =
        &mut changed_course.identity_metadata
    else {
        panic!("resolved metadata");
    };
    identity.conditions.course_axis_ne = [0.0, 1.0];
    changed_course.header.personal_best_key =
        crate::canonical_tail_personal_best_key(&changed_course)
            .unwrap()
            .map(PersonalBestKey::digest);
    assert_eq!(
        compare_tail_personal_best_records(&current, &changed_course).unwrap(),
        Some(PersonalBestComparison::DifferentConfiguration)
    );
}

#[test]
fn external_record_retains_real_hardware_report_and_excludes_hitl_from_personal_best() {
    use crate::external_controller::ControllerArtifactIdentity;
    let mut source = current_document();
    source.header.requested_control_mode = source.header.control_mode.take();
    source.header.personal_best_key = None;
    for sample in &mut source.samples {
        let TailFlightRecordControlsDocument::TailIncidence {
            physical_incidence,
            input_from_previous,
        } = &mut sample.controls;
        if let Some(input) = input_from_previous {
            input.manual_incidence_target = None;
            input.fbw_incidence_target = None;
            input.mixed_incidence_target = None;
            input.external_report = Some(ExternalTailControlDocument {
                requested_rad: [
                    physical_incidence.horizontal_tail_rad,
                    physical_incidence.vertical_tail_rad,
                ],
                structural_target: *physical_incidence,
                obstruction_mask: 0,
            });
        }
    }
    source.control_identity.execution.as_mut().unwrap().artifact =
        ControllerArtifactIdentity::Wasm {
            sha256: "aa".repeat(32),
        };
    let external = source.to_finalized_core_record().unwrap();
    assert!(matches!(
        external.header().execution,
        Some(birdman_game_core::ControllerExecution::External { .. })
    ));
    let restored = TailFlightRecordDocument::from_record(
        &external,
        source.header.difficulty.resolved_settings(),
        source.control_identity.clone(),
    )
    .unwrap();
    assert_eq!(restored.samples, source.samples);
    let mut sitl = source.clone();
    let descriptor = sitl.control_identity.execution.as_mut().unwrap();
    descriptor.artifact = ControllerArtifactIdentity::Sitl {
        program_id: "sample".into(),
        version: "1".into(),
        binary_sha256: "bb".repeat(32),
        arguments: Vec::new(),
    };
    let legacy_identity = descriptor.digest();
    sitl.to_finalized_core_record().unwrap();
    sitl.control_identity
        .execution
        .as_mut()
        .unwrap()
        .resource_policy_version = crate::external_controller::SITL_RESOURCE_POLICY_VERSION;
    assert_ne!(
        sitl.control_identity.execution.as_ref().unwrap().digest(),
        legacy_identity
    );
    sitl.to_finalized_core_record().unwrap();
    for policy in [0, 3] {
        sitl.control_identity
            .execution
            .as_mut()
            .unwrap()
            .resource_policy_version = policy;
        assert!(sitl.validate().is_err());
    }
    let mut unsupported = source.control_identity.execution.clone().unwrap();
    unsupported.resource_policy_version = crate::external_controller::SITL_RESOURCE_POLICY_VERSION;
    assert!(unsupported.validate().is_err());
    let mut mismatched_header = external.header();
    let Some(birdman_game_core::ControllerExecution::External { identity, .. }) =
        &mut mismatched_header.execution
    else {
        unreachable!()
    };
    identity[0] ^= 1;
    let mismatched_record = FlightRecord::try_from_finalized_samples(
        mismatched_header,
        external.samples().to_vec(),
        external.finalization().unwrap(),
    )
    .unwrap();
    assert_eq!(
        TailFlightRecordDocument::from_record(
            &mismatched_record,
            source.header.difficulty.resolved_settings(),
            source.control_identity.clone()
        ),
        Err(FlightRecordFormatError::InvalidRecord)
    );
    let mut duplicate_actual = serde_json::to_value(&restored).unwrap();
    duplicate_actual["samples"][1]["controls"]["input_from_previous"]["external_report"]["actual"] =
        serde_json::json!({"horizontal_tail_rad":0.5,"vertical_tail_rad":0.5});
    assert_eq!(
        TailFlightRecordDocument::decode_json(&serde_json::to_vec(&duplicate_actual).unwrap()),
        Err(FlightRecordFormatError::InvalidJson)
    );
    let csv = String::from_utf8(restored.encode_csv().unwrap()).unwrap();
    assert!(csv.contains("external_requested_horizontal_tail_rad"));
    let execution = source.recorded_execution().unwrap().unwrap();
    let difficulty = source.header.difficulty.resolved_settings();
    let identity = source.control_identity.clone();
    let scenario = source.scenario_identity();
    let ranked = source
        .clone()
        .with_personal_best_configuration(
            crate::TailPersonalBestConfiguration {
                scenario,
                difficulty,
                identity: &identity,
                execution,
            },
            birdman_game_core::CourseAxis::try_new(1.0, 0.0).unwrap(),
            test_build(crate::FlightRecordSourceFingerprints {
                scenario: [1; 32],
                aircraft: [2; 32],
                environment: [3; 32],
                physics_build: [4; 32],
            }),
        )
        .unwrap();
    assert!(ranked.header.personal_best_key.is_some());
    let mut source = ranked;
    source.control_identity.execution.as_mut().unwrap().artifact =
        ControllerArtifactIdentity::Hitl {
            hardware_id: "test-device".into(),
            firmware_id: "v1".into(),
            baud_rate: 115200,
        };
    assert!(matches!(
        source.identity_metadata,
        crate::FlightRecordIdentityMetadata::Resolved(_)
    ));
    source.header.personal_best_key = crate::canonical_tail_personal_best_key(&source)
        .unwrap()
        .map(PersonalBestKey::digest);
    source.validate().unwrap();
    assert_eq!(source.header.personal_best_key, None);
}

#[test]
fn schema_thirteen_round_trips_the_drag_breakdown() {
    let document = current_document();
    assert_eq!(document.schema_version, 13);
    let decoded = TailFlightRecordDocument::decode_json(&document.encode_json().unwrap()).unwrap();
    assert_eq!(decoded, document);
    let record = decoded.to_finalized_core_record().unwrap();
    for sample in record.samples() {
        let drag = sample.drag_breakdown.unwrap();
        assert_eq!(drag.induced_newtons(), 1.25);
        assert_eq!(drag.profile_newtons(), 2.5);
    }
    let rows = tail_csv_rows(&document);
    assert_eq!(csv_value(&rows, 1, "log_export_version"), "10");
    assert_eq!(csv_value(&rows, 1, "maximum_flight_ticks"), "");
    assert_eq!(csv_value(&rows, 1, "induced_drag_n"), "1.25");
    assert_eq!(csv_value(&rows, 1, "profile_drag_n"), "2.5");
}

#[test]
fn schema_eleven_records_carry_no_drag_breakdown() {
    let mut legacy = current_document();
    legacy.schema_version = 11;
    legacy.header.maximum_flight_ticks = Some(4_000);
    for sample in &mut legacy.samples {
        sample.drag_breakdown = None;
    }
    let decoded = TailFlightRecordDocument::decode_json(&legacy.encode_json().unwrap()).unwrap();
    let record = decoded.to_finalized_core_record().unwrap();
    assert!(
        record
            .samples()
            .iter()
            .all(|sample| sample.drag_breakdown.is_none())
    );
    // A schema-eleven archive must not smuggle the new field in.
    let mut smuggled = legacy.clone();
    smuggled.samples[0].drag_breakdown = Some(TailDragBreakdownDocument {
        induced_drag_n: 1.0,
        profile_drag_n: 1.0,
    });
    assert_eq!(
        smuggled.to_finalized_core_record().err(),
        Some(FlightRecordFormatError::InvalidRecord)
    );
    // A schema-twelve archive must carry the decomposition on every sample.
    let mut incomplete = current_document();
    incomplete.samples[0].drag_breakdown = None;
    assert_eq!(
        incomplete.to_finalized_core_record().err(),
        Some(FlightRecordFormatError::InvalidRecord)
    );
}
