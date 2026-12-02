use super::*;
use birdman_game_core::{
    FlightRecordQueryError, ReplayClockError, SessionEndReason, TailPilotIntent,
    TailPilotPositionCommand, TailRateTarget,
};
use birdman_game_format::{AssistanceLevel, InformationLevel};

fn execute(application: &mut ApplicationSession, command: SessionCommand) {
    application
        .execute(command, BackendReadiness::Ready)
        .unwrap();
}

fn prepared() -> ApplicationSession {
    let mut application = ApplicationSession::new(ControlMode::Manual, 42);
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(
        &mut application,
        SessionCommand::SelectWeather {
            weather: WeatherClass::Calm,
        },
    );
    execute(&mut application, SessionCommand::Prepare {});
    application
}

fn launch(application: &mut ApplicationSession) {
    execute(application, SessionCommand::StartCountdown {});
    let token = application.core_session().countdown_token().unwrap();
    assert_eq!(
        application.observe_countdown(token, 3.0, true),
        Ok(CountdownProgress::Launched)
    );
}

fn neutral() -> TailFlightTickInput {
    TailFlightTickInput::new(
        TailPilotIntent::try_new(0.0, 0.0).unwrap(),
        TailRateTarget::try_new(0.0, 0.0).unwrap(),
        TailPilotPositionCommand::Hold,
    )
}

#[test]
fn registered_live_records_interval_initial_coefficients_and_restores_them_on_retry_and_replay() {
    use birdman_game_format::TailFlightRecordDocument;
    let selected = crate::SelectedAircraft::bundled().unwrap();
    let definition = selected.definition();
    for mode in [
        ControlMode::Manual,
        ControlMode::Automatic,
        ControlMode::Shared(birdman_game_core::FbwAuthority::try_new(0.2).unwrap()),
    ] {
        let mut application = ApplicationSession::new(mode, 42);
        execute(&mut application, SessionCommand::OpenSetup {});
        execute(&mut application, SessionCommand::Prepare {});
        let initial = application.core_session().prepared_launch_state().unwrap();
        launch(&mut application);
        let mut airspeed = application.core_session().telemetry().unwrap().airspeed_mps;
        assert_eq!(
            initial.wing_bending_factor(),
            Some(definition.shape().wing_bending_factor(airspeed).unwrap())
        );
        for _ in 0..3 {
            let expected = definition.shape().wing_bending_factor(airspeed).unwrap();
            application.advance_tail_flight_tick(neutral()).unwrap();
            let sample = application
                .core_session()
                .flight_record()
                .unwrap()
                .samples()
                .last()
                .unwrap();
            assert_eq!(sample.wing_bending_factor, Some(expected));
            airspeed = sample.telemetry.airspeed_mps;
        }
        execute(&mut application, SessionCommand::Abort {});
        let record = application.core_session().flight_record().unwrap();
        let document = TailFlightRecordDocument::from_record(
            record,
            application.difficulty(),
            application.prepared().unwrap().record_identity.clone(),
        )
        .unwrap();
        assert_eq!(
            document.schema_version,
            birdman_game_format::TAIL_FLIGHT_RECORD_SCHEMA_VERSION
        );
        assert_eq!(
            document.control_identity.aircraft_sha256.as_deref(),
            Some(application.aircraft().unwrap().raw_sha256())
        );
        let restored = TailFlightRecordDocument::decode_json(&document.encode_json().unwrap())
            .unwrap()
            .to_finalized_core_record()
            .unwrap();
        for (saved, original) in restored.samples().iter().zip(record.samples()) {
            assert_eq!(saved.wing_bending_factor, original.wing_bending_factor);
            assert_eq!(saved.tail_wrenches, original.tail_wrenches);
            assert_eq!(saved.controls, original.controls);
            assert_eq!(
                saved.flight_state.datum_position_ned(),
                original.flight_state.datum_position_ned()
            );
            assert_eq!(saved.telemetry, original.telemetry);
        }
        let terminal = record.terminal_sample().unwrap();
        execute(&mut application, SessionCommand::EnterReplay {});
        application.seek_playback(3.0 / 100.0).unwrap();
        assert_eq!(
            application
                .core_session()
                .playback_record()
                .unwrap()
                .sample_at_seconds(0.03)
                .unwrap()
                .wing_bending_factor,
            terminal.wing_bending_factor
        );
        execute(&mut application, SessionCommand::LeaveReplay {});
        execute(&mut application, SessionCommand::Retry {});
        launch(&mut application);
        assert_eq!(
            application
                .core_session()
                .snapshot()
                .tail_flight_state()
                .unwrap(),
            initial
        );
    }
}

#[test]
fn deforming_sealed_configuration_rejects_a_fixed_shape_tick() {
    let mut application = prepared();
    launch(&mut application);
    let definition = application.aircraft.as_ref().unwrap().definition();
    let surfaces = definition.surfaces().unwrap();
    let height_levels = definition.height_levels().unwrap();
    let loads = application
        .prepared
        .as_ref()
        .unwrap()
        .loads(definition, &surfaces, &height_levels)
        .unwrap();
    assert!(matches!(
        application.session.advance_tail_flight_tick(
            neutral(),
            &loads,
            birdman_game_core::WaterContactGeometry::try_new(definition.contact_points()).unwrap()
        ),
        Err(GameSessionError::TailTick(
            birdman_game_core::TailFlightTickError::Contact(
                birdman_game_core::ContactError::ShapeProjection
            )
        ))
    ));
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .samples()
            .len(),
        1
    );
}

#[test]
fn public_defaults_and_live_selection_use_the_selected_controller_authority() {
    let mut application = ApplicationSession::default();
    assert_eq!(
        application.difficulty().assistance(),
        AssistanceLevel::Assisted
    );
    assert_eq!(application.seed(), crate::DEFAULT_SESSION_SEED);
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(&mut application, SessionCommand::Prepare {});
    let ControlMode::Shared(authority) = application.prepared().unwrap().execution.requested_mode()
    else {
        panic!("Mixed assistance must use shared authority");
    };
    assert_eq!(
        authority.value(),
        application
            .controller()
            .unwrap()
            .document()
            .shared_authority
    );
    for (mode, assistance) in [
        (ControlMode::Manual, AssistanceLevel::Manual),
        (
            ControlMode::Shared(birdman_game_core::FbwAuthority::try_new(0.5).unwrap()),
            AssistanceLevel::Assisted,
        ),
        (ControlMode::Automatic, AssistanceLevel::Strong),
    ] {
        let mut explicit = ApplicationSession::new(mode, 42);
        let mut document = crate::SelectedController::bundled()
            .unwrap()
            .document()
            .clone();
        document.shared_authority = 0.8;
        explicit
            .select_controller(
                crate::SelectedController::decode(serde_json::to_vec(&document).unwrap()).unwrap(),
            )
            .unwrap();
        assert_eq!(explicit.difficulty().assistance(), assistance);
        execute(&mut explicit, SessionCommand::OpenSetup {});
        execute(&mut explicit, SessionCommand::Prepare {});
        let expected = if matches!(mode, ControlMode::Shared(_)) {
            ControlMode::Shared(birdman_game_core::FbwAuthority::try_new(0.8).unwrap())
        } else {
            mode
        };
        assert_eq!(
            explicit.prepared().unwrap().execution.requested_mode(),
            expected
        );
        assert_eq!(explicit.display_control_mode(), Some(expected));
    }

    let mut controller = crate::SelectedController::bundled()
        .unwrap()
        .document()
        .clone();
    controller.incidence_bounds_rad[0] = [-0.3, 0.3];
    let controller = serde_json::to_vec(&controller).unwrap();
    let mut aircraft: serde_json::Value =
        serde_json::from_slice(crate::SelectedAircraft::bundled().unwrap().original()).unwrap();
    let tail = aircraft["surfaces"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|surface| surface["role"] == "horizontal_tail")
        .unwrap();
    tail["actuator"]["incidence_bounds_rad"] = serde_json::json!([-0.4, 0.4]);
    let aircraft = serde_json::to_vec(&aircraft).unwrap();
    for controller_first in [true, false] {
        let mut application = ApplicationSession::default();
        execute(&mut application, SessionCommand::OpenSetup {});
        if controller_first {
            application
                .select_controller(crate::SelectedController::decode(controller.clone()).unwrap())
                .unwrap();
            assert!(application.controller_pair().is_err());
            assert!(
                application
                    .execute(SessionCommand::Prepare {}, BackendReadiness::Ready)
                    .is_err()
            );
        }
        application
            .select_aircraft(crate::SelectedAircraft::decode(aircraft.clone()).unwrap())
            .unwrap();
        if !controller_first {
            application
                .select_controller(crate::SelectedController::decode(controller.clone()).unwrap())
                .unwrap();
        }
        assert!(application.controller_pair().is_ok());
        execute(&mut application, SessionCommand::Prepare {});
    }
}

#[test]
fn archive_owner_preserves_saved_settings_text_and_player_selection_without_reintegration() {
    use birdman_game_format::{DifficultyPreset, HudCue, TailFlightRecordDocument};
    for custom in [false, true] {
        let mut source = ApplicationSession::new(ControlMode::Manual, 42);
        execute(&mut source, SessionCommand::OpenSetup {});
        execute(
            &mut source,
            SessionCommand::SelectPreset {
                preset: DifficultyPreset::Realistic,
            },
        );
        if custom {
            execute(
                &mut source,
                SessionCommand::SetCue {
                    cue: HudCue::Wind,
                    visible: true,
                },
            );
        }
        execute(&mut source, SessionCommand::Prepare {});
        launch(&mut source);
        for _ in 0..2 {
            source.advance_tail_flight_tick(neutral()).unwrap();
        }
        execute(&mut source, SessionCommand::Abort {});
        let mut document = TailFlightRecordDocument::from_record(
            source.core_session().flight_record().unwrap(),
            source.difficulty(),
            source.prepared().unwrap().record_identity.clone(),
        )
        .unwrap();
        document.header.aircraft_model_version = 999;
        document.identity_metadata =
            birdman_game_format::FlightRecordIdentityMetadata::Unrecognized(
                serde_json::json!({"comparison_version": if custom { 2 } else { 900 }, "retained": {"description": "保存された来歴"}}),
            );
        let json = format!(
            "\n{}\n ",
            String::from_utf8(document.encode_json().unwrap()).unwrap()
        );
        let mut viewer = ApplicationSession::default();
        let selection = viewer.difficulty();
        let empty_source = viewer.record_source_id();
        viewer.open_archived_record_json(&json).unwrap();
        let opened_source = viewer.record_source_id();
        assert_ne!(opened_source, empty_source);
        assert!(viewer.prepared().is_none());
        assert_eq!(viewer.archive().unwrap().original_json(), json);
        assert_eq!(
            viewer.archive().unwrap().identity_metadata(),
            &document.identity_metadata
        );
        assert_eq!(
            viewer.archive().unwrap().difficulty(),
            document.header.difficulty
        );
        assert_eq!(
            viewer.archive().unwrap().control_identity(),
            &document.control_identity
        );
        assert_eq!(viewer.display_preset(), source.difficulty().preset_label());
        assert_eq!(
            viewer.display_difficulty().hud_profile(),
            source.difficulty().hud_profile()
        );
        assert_eq!(
            viewer.display_difficulty().weather(),
            source.difficulty().weather()
        );
        assert_eq!(viewer.difficulty(), selection);
        assert!(!viewer.replay_available());
        assert_eq!(
            viewer.set_playback_playing(true),
            Err(GameSessionError::InvalidTransition)
        );
        viewer.set_playback_playing(false).unwrap();
        let before = viewer.core_session().snapshot();
        viewer.seek_playback(0.005).unwrap();
        let clock = viewer.core_session().playback_clock();
        assert_eq!(
            viewer.open_archived_record_json("{}"),
            Err(ArchiveError::Format(
                birdman_game_format::FlightRecordFormatError::InvalidJson
            ))
        );
        assert_eq!(
            viewer.open_archived_record_json(&json),
            Err(ArchiveError::Session(GameSessionError::InvalidTransition))
        );
        assert_eq!(viewer.core_session().snapshot(), before);
        assert_eq!(viewer.core_session().playback_clock(), clock);
        assert_eq!(viewer.record_source_id(), opened_source);
        assert_eq!(viewer.archive().unwrap().original_json(), json);
        execute(&mut viewer, SessionCommand::LeaveReplay {});
        assert_eq!(viewer.record_source_id(), opened_source);
        assert_eq!(
            viewer.core_session().snapshot().phase(),
            SessionPhase::Title
        );
        assert!(viewer.archive().is_none());
        assert_eq!(viewer.difficulty(), selection);
        assert_eq!(viewer.display_preset(), selection.preset_label());
    }
}

#[test]
fn exhausted_record_source_ids_keep_domain_execution_available() {
    let mut application = ApplicationSession::new(ControlMode::Manual, 42);
    application.record_source_id = Some(RecordSourceId(u64::MAX));
    execute(&mut application, SessionCommand::OpenSetup {});
    assert_eq!(
        application.record_source_id(),
        Some(RecordSourceId(u64::MAX))
    );
    execute(&mut application, SessionCommand::Prepare {});
    assert_eq!(application.record_source_id(), None);
    launch(&mut application);
    application.advance_tail_flight_tick(neutral()).unwrap();
    assert_eq!(application.record_source_id(), None);
}

#[test]
fn record_commands_keep_the_four_wire_shapes_and_reject_other_ui_actions() {
    for (command, json) in [
        (
            RecordCommand::SeekAnalysis { time_seconds: 0.01 },
            r#"{"kind":"seek_analysis","time_seconds":0.01}"#,
        ),
        (
            RecordCommand::SeekReplay { time_seconds: 0.01 },
            r#"{"kind":"seek_replay","time_seconds":0.01}"#,
        ),
        (
            RecordCommand::ToggleReplayPlaying {},
            r#"{"kind":"toggle_replay_playing"}"#,
        ),
        (
            RecordCommand::SetReplayRate { code: 2 },
            r#"{"kind":"set_replay_rate","code":2}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(
            serde_json::from_str::<RecordCommand>(json).unwrap(),
            command
        );
    }
    for json in [
        r#"{"kind":"toggle_technical"}"#,
        r#"{"kind":"session","command":{"kind":"pause"}}"#,
        r#"{"kind":"toggle_replay_playing","code":1}"#,
    ] {
        assert!(serde_json::from_str::<RecordCommand>(json).is_err());
    }
}

#[test]
fn canonical_record_effects_keep_clock_results_record_content_and_classified_failures() {
    let mut application = prepared();
    assert_eq!(
        application.execute_record(RecordCommand::SeekReplay { time_seconds: 0.0 }),
        Err(ApplicationError::Session(
            GameSessionError::InvalidTransition
        ))
    );
    launch(&mut application);
    for _ in 0..3 {
        application.advance_tail_flight_tick(neutral()).unwrap();
    }
    execute(&mut application, SessionCommand::Abort {});
    execute(&mut application, SessionCommand::EnterReplay {});
    let record = application.core_session().playback_record().unwrap();
    let samples = record.samples().to_vec();
    let finalization = record.finalization();
    for (command, time, playing, rate) in [
        (
            RecordCommand::SeekAnalysis {
                time_seconds: 0.015,
            },
            0.0,
            false,
            1,
        ),
        (
            RecordCommand::SeekReplay { time_seconds: 0.01 },
            0.01,
            false,
            1,
        ),
        (RecordCommand::ToggleReplayPlaying {}, 0.01, true, 1),
        (RecordCommand::SetReplayRate { code: 2 }, 0.01, true, 2),
        (RecordCommand::ToggleReplayPlaying {}, 0.01, false, 2),
    ] {
        application.execute_record(command).unwrap();
        let clock = application.core_session().playback_clock().unwrap();
        assert_eq!(
            (
                clock.time_seconds(),
                clock.is_playing(),
                clock.rate().code()
            ),
            (time, playing, rate)
        );
    }
    for (command, expected) in [
        (
            RecordCommand::SeekAnalysis {
                time_seconds: f64::NAN,
            },
            ApplicationError::Record(FlightRecordQueryError::InvalidTime),
        ),
        (
            RecordCommand::SeekAnalysis {
                time_seconds: f64::INFINITY,
            },
            ApplicationError::Record(FlightRecordQueryError::InvalidTime),
        ),
        (
            RecordCommand::SeekAnalysis {
                time_seconds: -0.01,
            },
            ApplicationError::Record(FlightRecordQueryError::InvalidTime),
        ),
        (
            RecordCommand::SeekAnalysis { time_seconds: 0.04 },
            ApplicationError::Record(FlightRecordQueryError::OutsideRecordedRange),
        ),
        (
            RecordCommand::SeekReplay { time_seconds: 0.04 },
            ApplicationError::Session(GameSessionError::PlaybackClock(
                ReplayClockError::InvalidSeekTime,
            )),
        ),
        (
            RecordCommand::SetReplayRate { code: 99 },
            ApplicationError::Session(GameSessionError::PlaybackClock(
                ReplayClockError::UnsupportedRate,
            )),
        ),
    ] {
        let clock = application.core_session().playback_clock();
        assert_eq!(application.execute_record(command), Err(expected));
        assert_eq!(application.core_session().playback_clock(), clock);
    }
    let record = application.core_session().playback_record().unwrap();
    assert_eq!(record.samples(), samples);
    assert_eq!(record.finalization(), finalization);
}

#[test]
fn resource_readiness_is_independent_of_physical_preparation_and_retry() {
    let mut application = ApplicationSession::default();
    let empty_source = application.record_source_id();
    execute(&mut application, SessionCommand::OpenSetup {});
    application
        .execute(SessionCommand::Prepare {}, BackendReadiness::Preparing)
        .unwrap();
    let prepared_source = application.record_source_id();
    assert_ne!(prepared_source, empty_source);
    let initial = application.core_session().prepared_launch_state().unwrap();
    let identity = application.prepared().unwrap().record_identity.clone();
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::BriefingPreparing
    );
    assert!(
        application
            .execute(SessionCommand::StartCountdown {}, BackendReadiness::Ready)
            .is_err()
    );
    application
        .observe_readiness(BackendReadiness::Failed(BriefingFailure::AssetUnavailable))
        .unwrap();
    assert_eq!(application.record_source_id(), prepared_source);
    application
        .execute(
            SessionCommand::RetryBriefing {},
            BackendReadiness::Preparing,
        )
        .unwrap();
    let retried_source = application.record_source_id();
    assert_ne!(retried_source, prepared_source);
    assert_eq!(
        application.core_session().prepared_launch_state(),
        Some(initial)
    );
    assert_eq!(application.prepared().unwrap().record_identity, identity);
    application
        .observe_readiness(BackendReadiness::Ready)
        .unwrap();
    assert_eq!(application.record_source_id(), retried_source);
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::BriefingReady
    );
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .sample_count(),
        0
    );
}

#[test]
fn selection_rejects_outside_setup_without_changing_sealed_metadata() {
    let mut application = prepared();
    let snapshot = application.core_session().snapshot();
    let difficulty = application.difficulty();
    let identity = application.prepared().unwrap().record_identity.clone();
    assert_eq!(
        application.execute(
            SessionCommand::SelectAssistance {
                assistance: AssistanceLevel::Strong,
            },
            BackendReadiness::Ready
        ),
        Err(ApplicationError::Session(
            GameSessionError::InvalidTransition
        ))
    );
    assert_eq!(application.core_session().snapshot(), snapshot);
    assert_eq!(application.difficulty(), difficulty);
    assert_eq!(application.prepared().unwrap().record_identity, identity);
    execute(&mut application, SessionCommand::CancelBriefing {});
    assert!(application.prepared().is_none());
    assert_eq!(application.difficulty(), difficulty);
}

#[test]
fn countdown_retains_elapsed_time_attempt_identity_and_once_only_launch() {
    let mut application = prepared();
    execute(&mut application, SessionCommand::StartCountdown {});
    let cancelled = application.core_session().countdown_token().unwrap();
    application.observe_countdown(cancelled, 0.8, true).unwrap();
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::Countdown {
            remaining_seconds: 3
        }
    );
    assert_eq!(
        application.observe_countdown(cancelled, 0.0, false),
        Ok(CountdownProgress::Cancelled)
    );
    execute(&mut application, SessionCommand::StartCountdown {});
    let current = application.core_session().countdown_token().unwrap();
    assert_ne!(current, cancelled);
    assert_eq!(
        application.observe_countdown(cancelled, 30.0, true),
        Ok(CountdownProgress::Ignored)
    );
    assert_eq!(
        application.core_session().countdown_elapsed_seconds(),
        Some(0.0)
    );
    assert_eq!(
        application.observe_countdown(current, 3.0, true),
        Ok(CountdownProgress::Launched)
    );
    assert_eq!(
        application.observe_countdown(current, 3.0, true),
        Ok(CountdownProgress::Ignored)
    );
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .sample_count(),
        1
    );
    assert_eq!(
        application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap()
            .tick_index(),
        0
    );
}

#[test]
fn backend_and_xr_observations_gate_launch_and_recover_independently() {
    let mut application = prepared();
    let ready = XrAvailability {
        visibility: XrVisibility::Visible,
        input_focused: true,
        tracking_valid: true,
    };
    application
        .observe_presentation(PresentationObservation::Backend { ready: false })
        .unwrap();
    application
        .observe_presentation(PresentationObservation::Xr {
            observation: Some(ready),
        })
        .unwrap();
    assert!(!application.presentation_available());
    assert_eq!(
        application.start_countdown(3),
        Err(GameSessionError::PauseConditionsRemain)
    );
    application
        .observe_presentation(PresentationObservation::Backend { ready: true })
        .unwrap();
    launch(&mut application);
    for observation in [
        XrAvailability {
            visibility: XrVisibility::Blurred,
            ..ready
        },
        XrAvailability {
            input_focused: false,
            ..ready
        },
        XrAvailability {
            tracking_valid: false,
            ..ready
        },
    ] {
        application
            .observe_presentation(PresentationObservation::Xr {
                observation: Some(observation),
            })
            .unwrap();
        assert!(!application.can_resume());
        application
            .observe_presentation(PresentationObservation::Backend { ready: false })
            .unwrap();
        application
            .observe_presentation(PresentationObservation::Xr { observation: None })
            .unwrap();
        assert!(!application.can_resume());
        application
            .observe_presentation(PresentationObservation::Backend { ready: true })
            .unwrap();
        assert!(application.can_resume());
        assert!(matches!(
            application.core_session().snapshot().phase(),
            SessionPhase::FlightPaused { .. }
        ));
        execute(&mut application, SessionCommand::Resume {});
    }
}

#[test]
fn unavailable_presentation_cancels_countdown_and_retires_its_attempt() {
    let mut application = prepared();
    execute(&mut application, SessionCommand::StartCountdown {});
    let token = application.core_session().countdown_token().unwrap();
    application
        .observe_availability(ExternalPauseReason::TrackingSuspended, false)
        .unwrap();
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::BriefingReady
    );
    application
        .observe_availability(ExternalPauseReason::TrackingSuspended, true)
        .unwrap();
    assert_eq!(
        application.observe_countdown(token, 3.0, true),
        Ok(CountdownProgress::Ignored)
    );
    assert_eq!(application.core_session().countdown_token(), None);
}

#[test]
fn unavailable_presentation_stops_replay_and_recovery_resumes_it() {
    let mut application = prepared();
    launch(&mut application);
    application.advance_tail_flight_tick(neutral()).unwrap();
    execute(&mut application, SessionCommand::Abort {});
    execute(&mut application, SessionCommand::EnterReplay {});
    application.set_playback_playing(true).unwrap();
    let delayed = 1000.0 + f64::from(crate::MAXIMUM_FLIGHT_FRAME_GAP_MILLISECONDS) + 0.001;
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    application
        .advance_flight_frame(delayed, &[], true)
        .unwrap();
    assert!(
        application
            .core_session()
            .playback_clock()
            .unwrap()
            .is_playing()
    );
    application.advance_playback(0.005).unwrap();
    assert_eq!(
        application
            .core_session()
            .playback_clock()
            .unwrap()
            .time_seconds(),
        0.005
    );
    let time = application
        .core_session()
        .playback_clock()
        .unwrap()
        .time_seconds();
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, false)
        .unwrap();
    let clock = application.core_session().playback_clock().unwrap();
    assert_eq!(clock.time_seconds(), time);
    assert!(!clock.is_playing());
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, true)
        .unwrap();
    let clock = application.core_session().playback_clock().unwrap();
    assert_eq!(clock.time_seconds(), time);
    assert!(clock.is_playing());
    application.set_playback_playing(true).unwrap();
    assert!(
        application
            .core_session()
            .playback_clock()
            .unwrap()
            .is_playing()
    );
    execute(&mut application, SessionCommand::LeaveReplay {});
    execute(&mut application, SessionCommand::ReturnToTitle {});
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(&mut application, SessionCommand::Prepare {});
    execute(&mut application, SessionCommand::StartCountdown {});
    let token = application.core_session().countdown_token().unwrap();
    application
        .advance_flight_frame(delayed + 10.0, &[], true)
        .unwrap();
    application.observe_countdown(token, 0.01, true).unwrap();
    assert_eq!(application.core_session().countdown_token(), Some(token));
}

#[test]
fn explicit_resume_clears_manual_only_and_external_recovery_never_auto_resumes() {
    let mut application = prepared();
    launch(&mut application);
    application.advance_tail_flight_tick(neutral()).unwrap();
    let state = application.core_session().snapshot().tail_flight_state();
    let count = application
        .core_session()
        .flight_record()
        .unwrap()
        .sample_count();
    execute(&mut application, SessionCommand::Pause {});
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, false)
        .unwrap();
    application
        .observe_availability(ExternalPauseReason::TrackingSuspended, false)
        .unwrap();
    assert_eq!(
        application.execute(SessionCommand::Resume {}, BackendReadiness::Ready),
        Err(ApplicationError::Session(
            GameSessionError::PauseConditionsRemain
        ))
    );
    let SessionPhase::FlightPaused { reasons } = application.core_session().snapshot().phase()
    else {
        panic!("paused");
    };
    assert!(!reasons.contains(PauseReason::Manual));
    assert!(reasons.contains(PauseReason::DocumentHidden));
    assert!(reasons.contains(PauseReason::TrackingSuspended));
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, true)
        .unwrap();
    assert!(!application.core_session().can_resume());
    application
        .observe_availability(ExternalPauseReason::TrackingSuspended, true)
        .unwrap();
    assert!(matches!(
        application.core_session().snapshot().phase(),
        SessionPhase::FlightPaused { .. }
    ));
    assert_eq!(
        application.core_session().snapshot().tail_flight_state(),
        state
    );
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .sample_count(),
        count
    );
    execute(&mut application, SessionCommand::Resume {});
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::FlightRunning
    );
}

#[test]
fn finalized_result_replay_retry_and_rejected_tick_keep_the_same_core_contract() {
    let mut application = prepared();
    let source = application.record_source_id();
    let initial = application.core_session().prepared_launch_state();
    let identity = application.core_session().configuration_identity();
    launch(&mut application);
    for _tick in 0..3 {
        application.advance_tail_flight_tick(neutral()).unwrap();
    }
    execute(&mut application, SessionCommand::Abort {});
    let terminal = application.core_session().snapshot();
    assert_eq!(
        terminal.result().unwrap().reason,
        SessionEndReason::ManualAbort
    );
    let count = application
        .core_session()
        .flight_record()
        .unwrap()
        .sample_count();
    assert!(application.advance_tail_flight_tick(neutral()).is_err());
    assert_eq!(application.core_session().snapshot(), terminal);
    execute(&mut application, SessionCommand::EnterReplay {});
    application.seek_playback(0.01).unwrap();
    execute(&mut application, SessionCommand::LeaveReplay {});
    assert_eq!(application.core_session().snapshot(), terminal);
    assert_eq!(application.record_source_id(), source);
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .sample_count(),
        count
    );
    execute(&mut application, SessionCommand::Retry {});
    assert_ne!(application.record_source_id(), source);
    assert_eq!(application.core_session().prepared_launch_state(), initial);
    assert_eq!(
        application.core_session().configuration_identity(),
        identity
    );
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .sample_count(),
        0
    );
    assert_eq!(application.seed(), 42);
}

#[test]
fn shared_attract_keeps_player_selection_and_reuses_the_installed_record() {
    let mut application = ApplicationSession::default();
    let empty_source = application.record_source_id();
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(
        &mut application,
        SessionCommand::SelectInformation {
            information: InformationLevel::Full,
        },
    );
    let selection = application.difficulty();
    execute(&mut application, SessionCommand::ReturnToTitle {});
    execute(&mut application, SessionCommand::EnterAttract {});
    let source = application.record_source_id();
    assert_ne!(source, empty_source);
    let record = application.core_session().playback_record().unwrap();
    let address = record.samples().as_ptr();
    assert!(
        record
            .header()
            .execution
            .and_then(|execution| execution.builtin_mode())
            .is_some()
    );
    assert_eq!(
        application.display_control_mode(),
        record
            .header()
            .execution
            .and_then(|execution| execution.builtin_mode())
    );
    assert!(record.duration_seconds().unwrap() > 0.0);
    assert!(
        record
            .samples()
            .first()
            .unwrap()
            .wing_bending_factor
            .is_some()
    );
    assert!(
        record
            .samples()
            .last()
            .unwrap()
            .wing_bending_factor
            .is_some()
    );
    assert!(application.display_control_identity().is_some());
    assert_eq!(
        application.display_difficulty().information(),
        InformationLevel::Minimal
    );
    assert_eq!(application.difficulty(), selection);
    assert!(application.prepared().is_none());
    execute(&mut application, SessionCommand::LeaveAttract {});
    execute(&mut application, SessionCommand::EnterAttract {});
    assert_eq!(application.record_source_id(), source);
    assert_eq!(
        application
            .core_session()
            .playback_record()
            .unwrap()
            .samples()
            .as_ptr(),
        address
    );
    assert_eq!(
        application
            .core_session()
            .playback_clock()
            .unwrap()
            .time_seconds(),
        0.0
    );
}

#[test]
fn display_settings_are_admitted_on_title_setup_pause_and_replay() {
    use crate::display_settings::DisplaySettings;
    let settings = DisplaySettings {
        brightness: 1.25,
        contrast: 0.75,
        saturation: 1.5,
        ..Default::default()
    };
    let mut application = ApplicationSession::new(ControlMode::Manual, 42);
    assert_eq!(application.display_settings(), DisplaySettings::default());
    execute(
        &mut application,
        SessionCommand::SetDisplaySettings { settings },
    );
    assert_eq!(application.display_settings(), settings);
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(
        &mut application,
        SessionCommand::SetDisplaySettings {
            settings: DisplaySettings::default(),
        },
    );
    assert_eq!(application.display_settings(), DisplaySettings::default());
    execute(
        &mut application,
        SessionCommand::SetDisplaySettings { settings },
    );
    // Invalid values are rejected without replacing the retained selection.
    assert!(
        application
            .execute(
                SessionCommand::SetDisplaySettings {
                    settings: DisplaySettings {
                        brightness: 2.0,
                        ..settings
                    },
                },
                BackendReadiness::Ready,
            )
            .is_err()
    );
    assert_eq!(application.display_settings(), settings);
    execute(&mut application, SessionCommand::Prepare {});
    // Briefing does not admit display changes.
    assert!(
        application
            .execute(
                SessionCommand::SetDisplaySettings {
                    settings: DisplaySettings::default(),
                },
                BackendReadiness::Ready,
            )
            .is_err()
    );
    launch(&mut application);
    execute(&mut application, SessionCommand::Pause {});
    execute(
        &mut application,
        SessionCommand::SetDisplaySettings {
            settings: DisplaySettings {
                brightness: 0.5,
                ..settings
            },
        },
    );
    assert_eq!(application.display_settings().brightness, 0.5);
    // The flight record identity never carries the display-only selection.
    assert_eq!(application.display_settings().contrast, settings.contrast);
    execute(&mut application, SessionCommand::Abort {});
    execute(&mut application, SessionCommand::EnterReplay {});
    execute(
        &mut application,
        SessionCommand::SetDisplaySettings { settings },
    );
    assert_eq!(application.display_settings(), settings);
}

#[test]
fn hitl_accepted_timeout_retains_last_boundary_first_fault_and_unranked_record() {
    use crate::{ControllerIoObservation, ControllerIoRequest, SelectedControllerExecution};
    use birdman_game_format::external_controller::{
        Admission, ControllerFault, ControllerFrame, ExchangeKind, NativeControllerConnection,
        NativeControllerDocument,
    };
    // Deterministic software observations exercise owner admission; no serial device is opened.
    for cleanup_failure in [
        None,
        Some(ControllerFault::TransportClosed),
        Some(ControllerFault::BadFrame),
        Some(ControllerFault::DeadlineMissed),
    ] {
        let document = NativeControllerDocument {
            schema_version: 1,
            connection: NativeControllerConnection::Hitl {
                port: "software-observations".into(),
                baud_rate: 2_000_000,
                hardware_id: "software-fixture".into(),
                firmware_id: "1".into(),
            },
        };
        let mut application = ApplicationSession::default();
        application
            .select_controller_execution(
                SelectedControllerExecution::decode(serde_json::to_vec(&document).unwrap())
                    .unwrap(),
            )
            .unwrap();
        application
            .observe_presentation(PresentationObservation::Backend { ready: true })
            .unwrap();
        execute(&mut application, SessionCommand::OpenSetup {});
        execute(
            &mut application,
            SessionCommand::SelectWeather {
                weather: WeatherClass::Calm,
            },
        );
        execute(&mut application, SessionCommand::Prepare {});
        let opening = application.take_controller_io();
        let [ControllerIoRequest::Open { generation, .. }] = opening.as_slice() else {
            panic!("HITL preparation must request one connection");
        };
        let generation = *generation;
        application.observe_controller_time(1.0).unwrap();
        application
            .observe_controller_io(
                ControllerIoObservation::Opened {
                    generation,
                    failure: None,
                },
                true,
            )
            .unwrap();
        let reply = |application: &mut ApplicationSession,
                     expected: ExchangeKind,
                     now: f64,
                     arrival_admitted: bool| {
            let requests = application.take_controller_io();
            let [
                ControllerIoRequest::Write {
                    generation,
                    write_id,
                    bytes,
                },
            ] = requests.as_slice()
            else {
                panic!("expected one owner-issued exchange");
            };
            let request = ControllerFrame::decode(bytes).unwrap();
            assert_eq!(request.header().kind, expected);
            if expected == ExchangeKind::Accepted {
                assert_eq!(
                    request.accepted_payload().unwrap().admission,
                    Admission::CancelledCandidate
                );
            }
            let response = if expected == ExchangeKind::Evaluate {
                ControllerFrame::angles(request.header(), [0.0; 2]).unwrap()
            } else {
                ControllerFrame::acknowledgement(request.header()).unwrap()
            };
            if arrival_admitted {
                application.observe_controller_time(now).unwrap();
            }
            application
                .observe_controller_io(
                    ControllerIoObservation::Written {
                        generation: *generation,
                        write_id: *write_id,
                        sent_ms: now,
                    },
                    arrival_admitted,
                )
                .unwrap();
            application
                .observe_controller_io(
                    ControllerIoObservation::Received {
                        generation: *generation,
                        bytes: response.as_bytes().to_vec(),
                        received_ms: now,
                    },
                    arrival_admitted,
                )
                .unwrap();
        };
        reply(&mut application, ExchangeKind::Init, 1.0, true);
        reply(&mut application, ExchangeKind::Evaluate, 2.0, true);
        reply(&mut application, ExchangeKind::Accepted, 3.0, true);
        assert!(application.controller_execution_ready());
        application
            .observe_readiness(BackendReadiness::Ready)
            .unwrap();
        launch(&mut application);
        application.advance_flight_frame(4.0, &[], true).unwrap();
        application.arm_controller_tick_deadline(24.0);
        application.advance_flight_frame(14.0, &[], true).unwrap();
        assert_eq!(
            application
                .core_session()
                .snapshot()
                .tail_flight_state()
                .unwrap()
                .tick_index(),
            0
        );
        reply(&mut application, ExchangeKind::Evaluate, 15.0, false);
        assert!(!application.controller_has_candidate());
        application.observe_controller_time(15.0).unwrap();
        assert!(application.controller_has_candidate());
        application.advance_flight_frame(15.0, &[], true).unwrap();
        let boundary = application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap();
        assert_eq!(boundary.tick_index(), 1);
        let requests = application.take_controller_io();
        let [
            ControllerIoRequest::Write {
                generation,
                write_id,
                bytes,
            },
        ] = requests.as_slice()
        else {
            panic!("accepted interval must be acknowledged");
        };
        let accepted = ControllerFrame::decode(bytes).unwrap();
        assert_eq!(accepted.header().kind, ExchangeKind::Accepted);
        assert_eq!(
            accepted.accepted_payload().unwrap().admission,
            Admission::Full
        );
        application.observe_controller_time(15.0).unwrap();
        application
            .observe_controller_io(
                ControllerIoObservation::Written {
                    generation: *generation,
                    write_id: *write_id,
                    sent_ms: 15.0,
                },
                true,
            )
            .unwrap();
        if let Some(cleanup_fault) = cleanup_failure {
            application.observe_controller_time(16.0).unwrap();
            application
                .observe_controller_io(
                    ControllerIoObservation::Received {
                        generation: *generation,
                        bytes: ControllerFrame::acknowledgement(accepted.header())
                            .unwrap()
                            .as_bytes()
                            .to_vec(),
                        received_ms: 16.0,
                    },
                    true,
                )
                .unwrap();
            execute(&mut application, SessionCommand::Abort {});
            let finalized = application.flight_record_document().unwrap();
            assert!(application.controller_fault().is_none());
            let finishing = application.take_controller_io();
            if cleanup_fault == ControllerFault::BadFrame {
                let [
                    ControllerIoRequest::Write {
                        generation,
                        write_id,
                        ..
                    },
                ] = finishing.as_slice()
                else {
                    panic!("expected one Finish write");
                };
                application
                    .observe_controller_io(
                        ControllerIoObservation::Written {
                            generation: *generation,
                            write_id: *write_id,
                            sent_ms: 16.0,
                        },
                        true,
                    )
                    .unwrap();
                application
                    .observe_controller_io(
                        ControllerIoObservation::Received {
                            generation: *generation,
                            bytes: vec![0; 64],
                            received_ms: 16.0,
                        },
                        true,
                    )
                    .unwrap();
            } else if cleanup_fault == ControllerFault::DeadlineMissed {
                let deadline = application.controller_next_deadline().unwrap();
                application.observe_controller_time(deadline).unwrap();
                application.observe_controller_deadline().unwrap();
            } else {
                application
                    .observe_controller_io(
                        ControllerIoObservation::Failed {
                            generation: *generation,
                            fault: ControllerFault::TransportClosed,
                            cause: "Finish delivery failed".to_owned(),
                        },
                        true,
                    )
                    .unwrap();
            }
            assert!(application.controller_fault().is_none());
            assert_eq!(application.flight_record_document().unwrap(), finalized);
            assert!(application.take_controller_cleanup_diagnostic().is_some());
            assert!(application.take_controller_cleanup_diagnostic().is_none());
            assert!(matches!(
                application.take_controller_io().as_slice(),
                [ControllerIoRequest::Close { .. }]
            ));
            continue;
        }
        assert_eq!(application.controller_next_deadline(), Some(24.0));
        application.observe_controller_time(24.0).unwrap();
        application.observe_controller_deadline().unwrap();
        assert_eq!(
            application.core_session().snapshot().phase(),
            SessionPhase::Result
        );
        let fault = application.controller_fault().unwrap().clone();
        assert_eq!(fault.fault, ControllerFault::DeadlineMissed);
        application
            .observe_controller_io(
                ControllerIoObservation::Failed {
                    generation: *generation,
                    fault: ControllerFault::TransportClosed,
                    cause: "later transport failure".into(),
                },
                true,
            )
            .unwrap();
        assert_eq!(application.controller_fault(), Some(&fault));
        let record = application.core_session().flight_record().unwrap();
        assert_eq!(record.finalization().unwrap().terminal_tick, 1);
        assert_eq!(
            record.terminal_sample().unwrap().flight_state,
            boundary.flight_state()
        );
        let document = application.flight_record_document().unwrap();
        assert_eq!(
            document.schema_version,
            birdman_game_format::TAIL_FLIGHT_RECORD_SCHEMA_VERSION
        );
        assert_eq!(document.controller_fault.as_ref(), Some(&fault));
        assert!(
            !document
                .control_identity
                .execution
                .as_ref()
                .unwrap()
                .personal_best_eligible()
        );
        assert!(document.header.personal_best_key.is_none());
        assert!(document.personal_best_candidate_score().unwrap().is_none());
        assert_eq!(
            birdman_game_format::TailFlightRecordDocument::decode_json(
                &document.encode_json().unwrap()
            )
            .unwrap(),
            document
        );
    }
}

#[test]
fn sitl_exchange_deadlines_survive_pause_and_bound_fault_and_abort_cleanup() {
    use crate::{ControllerIoObservation, ControllerIoRequest, SelectedControllerExecution};
    use birdman_game_format::external_controller::{
        ControllerFault, ControllerFrame, ExchangeKind, NativeControllerConnection,
        NativeControllerDocument, SITL_RESOURCE_POLICY_VERSION,
    };
    for scenario in ["evaluate", "accepted", "cancel", "abort"] {
        eprintln!("SITL exchange scenario: {scenario}");
        let document = NativeControllerDocument {
            schema_version: 1,
            connection: NativeControllerConnection::Sitl {
                program: "software-observations".into(),
                arguments: Vec::new(),
                program_id: "silent".into(),
                version: "1".into(),
                binary_sha256: "aa".repeat(32),
            },
        };
        let mut application = ApplicationSession::default();
        application
            .select_controller_execution(
                SelectedControllerExecution::decode(serde_json::to_vec(&document).unwrap())
                    .unwrap(),
            )
            .unwrap();
        application
            .observe_presentation(PresentationObservation::Backend { ready: true })
            .unwrap();
        execute(&mut application, SessionCommand::OpenSetup {});
        execute(
            &mut application,
            SessionCommand::SelectWeather {
                weather: WeatherClass::Calm,
            },
        );
        execute(&mut application, SessionCommand::Prepare {});
        let requests = application.take_controller_io();
        let [ControllerIoRequest::Open { generation, .. }] = requests.as_slice() else {
            panic!("expected one SITL connection");
        };
        let generation = *generation;
        application.observe_controller_time(1.0).unwrap();
        application
            .observe_controller_io(
                ControllerIoObservation::Opened {
                    generation,
                    failure: None,
                },
                true,
            )
            .unwrap();
        let reply = |application: &mut ApplicationSession, expected, now| {
            let requests = application.take_controller_io();
            let [
                ControllerIoRequest::Write {
                    generation,
                    write_id,
                    bytes,
                },
            ] = requests.as_slice()
            else {
                panic!("expected one exchange");
            };
            let request = ControllerFrame::decode(bytes).unwrap();
            assert_eq!(request.header().kind, expected);
            let response = if expected == ExchangeKind::Evaluate {
                ControllerFrame::angles(request.header(), [0.0; 2]).unwrap()
            } else {
                ControllerFrame::acknowledgement(request.header()).unwrap()
            };
            application.observe_controller_time(now).unwrap();
            application
                .observe_controller_io(
                    ControllerIoObservation::Written {
                        generation: *generation,
                        write_id: *write_id,
                        sent_ms: now,
                    },
                    true,
                )
                .unwrap();
            application
                .observe_controller_io(
                    ControllerIoObservation::Received {
                        generation: *generation,
                        bytes: response.as_bytes().to_vec(),
                        received_ms: now,
                    },
                    true,
                )
                .unwrap();
        };
        reply(&mut application, ExchangeKind::Init, 1.0);
        assert!(application.controller_execution_ready());
        application
            .observe_readiness(BackendReadiness::Ready)
            .unwrap();
        launch(&mut application);
        for now in [4.0, 14.0] {
            application.observe_controller_time(now).unwrap();
            application.advance_flight_frame(now, &[], true).unwrap();
        }
        assert_eq!(application.controller_next_deadline(), Some(5_014.0));
        if scenario == "accepted" {
            reply(&mut application, ExchangeKind::Evaluate, 15.0);
            application.advance_flight_frame(15.0, &[], true).unwrap();
            assert_eq!(application.controller_next_deadline(), Some(5_015.0));
        }
        application.observe_controller_time(16.0).unwrap();
        if matches!(scenario, "accepted" | "cancel") {
            execute(&mut application, SessionCommand::Pause {});
            assert_eq!(
                application.controller_next_deadline(),
                Some(if scenario == "accepted" {
                    5_015.0
                } else {
                    5_016.0
                })
            );
        } else if scenario == "abort" {
            execute(&mut application, SessionCommand::Abort {});
        }
        let requests = application.take_controller_io();
        let expected = match scenario {
            "evaluate" => ExchangeKind::Evaluate,
            "abort" => ExchangeKind::Finish,
            _ => ExchangeKind::Accepted,
        };
        assert_eq!(
            requests
                .iter()
                .filter_map(|request| match request {
                    ControllerIoRequest::Write { bytes, .. } =>
                        Some(ControllerFrame::decode(bytes).unwrap().header().kind),
                    _ => None,
                })
                .next_back(),
            Some(expected)
        );
        let deadline = application.controller_next_deadline().unwrap();
        if scenario == "abort" {
            assert_eq!(deadline, 116.0);
        }
        application.observe_controller_time(deadline - 0.5).unwrap();
        if scenario == "evaluate" {
            application
                .advance_flight_frame(deadline - 0.5, &[], true)
                .unwrap();
        }
        application.observe_controller_deadline().unwrap();
        assert!(application.controller_fault().is_none());
        application.observe_controller_time(deadline).unwrap();
        application.observe_controller_deadline().unwrap();
        if scenario != "abort" {
            assert_eq!(
                application.controller_fault().unwrap().fault,
                ControllerFault::DeadlineMissed
            );
            assert_eq!(
                application.controller_next_deadline(),
                Some(deadline + 100.0)
            );
            assert!(application.take_controller_io().iter().any(|request| matches!(request, ControllerIoRequest::Write { bytes, .. } if ControllerFrame::decode(bytes).unwrap().header().kind == ExchangeKind::Finish)));
            application
                .observe_controller_time(deadline + 100.0)
                .unwrap();
            application.observe_controller_deadline().unwrap();
        }
        assert!(matches!(
            application.take_controller_io().as_slice(),
            [ControllerIoRequest::Close { .. }]
        ));
        if scenario != "abort" {
            if scenario != "evaluate" {
                execute(&mut application, SessionCommand::Resume {});
            }
            let tick = application
                .core_session()
                .snapshot()
                .tail_flight_state()
                .unwrap()
                .tick_index();
            for now in [deadline + 101.0, deadline + 111.0] {
                application.observe_controller_time(now).unwrap();
                application.advance_flight_frame(now, &[], true).unwrap();
            }
            assert!(
                application
                    .core_session()
                    .snapshot()
                    .tail_flight_state()
                    .unwrap()
                    .tick_index()
                    > tick
            );
        }
        let descriptor = application
            .prepared()
            .unwrap()
            .record_identity
            .execution
            .as_ref()
            .unwrap();
        assert_eq!(
            descriptor.resource_policy_version,
            SITL_RESOURCE_POLICY_VERSION
        );
    }
}

#[test]
fn demo_record_flies_a_gentle_arc_to_water_contact() {
    let mut application = ApplicationSession::default();
    execute(&mut application, SessionCommand::EnterAttract {});
    let record = application.core_session().playback_record().unwrap();
    assert_eq!(
        record.finalization().unwrap().reason,
        SessionEndReason::WaterContact
    );
    let duration = record.duration_seconds().unwrap();
    assert!(
        (20.0..=34.0).contains(&duration),
        "demo duration {duration} s"
    );
    let positions: Vec<[f64; 3]> = record
        .samples()
        .iter()
        .map(|sample| sample.telemetry.composite_cg_position_ned_m.components())
        .collect();
    let first = positions.first().unwrap();
    let last = positions.last().unwrap();
    let chord = [last[0] - first[0], last[1] - first[1]];
    let chord_length = chord[0].hypot(chord[1]);
    assert!(chord_length > 0.0);
    let max_deviation = positions
        .iter()
        .map(|position| {
            let relative = [position[0] - first[0], position[1] - first[1]];
            (relative[0] * chord[1] - relative[1] * chord[0]).abs() / chord_length
        })
        .fold(0.0_f64, f64::max);
    assert!(
        max_deviation >= 8.0,
        "demo arc deviation {max_deviation} m is too small"
    );
}

#[test]
fn attract_playback_resumes_after_external_availability_recovers() {
    let mut application = ApplicationSession::default();
    execute(&mut application, SessionCommand::EnterAttract {});
    let playing = |application: &ApplicationSession| {
        application
            .core_session()
            .playback_clock()
            .unwrap()
            .is_playing()
    };
    assert!(playing(&application));
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, false)
        .unwrap();
    assert!(!playing(&application));
    assert_eq!(application.advance_playback(1.0).unwrap(), 0.0);
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, true)
        .unwrap();
    assert!(playing(&application));
    assert!(application.advance_playback(0.5).unwrap() > 0.0);
}

#[test]
fn replay_playback_resumes_only_after_every_external_cause_recovers() {
    let mut application = prepared();
    launch(&mut application);
    for _ in 0..3 {
        application.advance_tail_flight_tick(neutral()).unwrap();
    }
    execute(&mut application, SessionCommand::Abort {});
    execute(&mut application, SessionCommand::EnterReplay {});
    application
        .execute_record(RecordCommand::ToggleReplayPlaying {})
        .unwrap();
    let playing = |application: &ApplicationSession| {
        application
            .core_session()
            .playback_clock()
            .unwrap()
            .is_playing()
    };
    assert!(playing(&application));
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, false)
        .unwrap();
    application
        .observe_availability(ExternalPauseReason::TrackingSuspended, false)
        .unwrap();
    assert!(!playing(&application));
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, true)
        .unwrap();
    assert!(!playing(&application));
    application
        .observe_availability(ExternalPauseReason::TrackingSuspended, true)
        .unwrap();
    assert!(playing(&application));
}

#[test]
fn manually_paused_replay_does_not_resume_on_availability_recovery() {
    let mut application = prepared();
    launch(&mut application);
    for _ in 0..3 {
        application.advance_tail_flight_tick(neutral()).unwrap();
    }
    execute(&mut application, SessionCommand::Abort {});
    execute(&mut application, SessionCommand::EnterReplay {});
    application
        .execute_record(RecordCommand::ToggleReplayPlaying {})
        .unwrap();
    application
        .execute_record(RecordCommand::ToggleReplayPlaying {})
        .unwrap();
    let playing = |application: &ApplicationSession| {
        application
            .core_session()
            .playback_clock()
            .unwrap()
            .is_playing()
    };
    assert!(!playing(&application));
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, false)
        .unwrap();
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, true)
        .unwrap();
    assert!(!playing(&application));
}

#[test]
fn aerodynamic_limits_follow_the_latest_published_state() {
    // Outside a live flight there is no published state to evaluate.
    let mut application = ApplicationSession::new(ControlMode::Manual, 42);
    assert_eq!(application.aerodynamic_limits(), None);
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(
        &mut application,
        SessionCommand::SelectWeather {
            weather: WeatherClass::Calm,
        },
    );
    execute(&mut application, SessionCommand::Prepare {});
    assert_eq!(application.aerodynamic_limits(), None);
    launch(&mut application);
    // The accessor re-evaluates the published state with the prepared load
    // model, independently rebuilt here from the selected definition.
    let selected = crate::SelectedAircraft::bundled().unwrap();
    let definition = selected.definition();
    let surfaces = definition.surfaces().unwrap();
    let expected = |application: &ApplicationSession| {
        let state = application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap();
        let prepared = application.prepared().unwrap();
        let height_levels = definition.height_levels().unwrap();
        let loads = prepared
            .loads(definition, &surfaces, &height_levels)
            .unwrap();
        loads
            .evaluate_hybrid(&state.flight_state(), state.incidence())
            .unwrap()
            .limits()
    };
    assert_eq!(
        application.aerodynamic_limits(),
        Some(birdman_game_core::HybridLimits::empty())
    );
    assert_eq!(
        application.aerodynamic_limits(),
        Some(expected(&application))
    );
    for _ in 0..2 {
        application.advance_tail_flight_tick(neutral()).unwrap();
        assert_eq!(
            application.aerodynamic_limits(),
            Some(expected(&application))
        );
    }
    // Flights no longer end at a tick limit; fly this one out to the result.
    for _ in 0..200_000 {
        if application.core_session().snapshot().phase() == SessionPhase::Result {
            break;
        }
        application.advance_tail_flight_tick(neutral()).unwrap();
    }
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::Result
    );
    assert_eq!(application.aerodynamic_limits(), None);
}

#[test]
fn flight_loads_use_height_levels_like_preparation() {
    use birdman_game_core::{
        BodyVector, FlightState, HybridAerodynamicLoad, HybridModel, NedPoint, NedVector,
        TailIncidence, UnitQuaternion, WindField,
    };

    // Bundled aircraft plus one height level whose rows shift lift by +0.25.
    let mut aircraft: serde_json::Value =
        serde_json::from_slice(crate::SelectedAircraft::bundled().unwrap().original()).unwrap();
    let rows = aircraft["polar"]["rows"].as_array().unwrap().clone();
    let level_rows: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let mut row = row.clone();
            row["lift"] = serde_json::json!(row["lift"].as_f64().unwrap() + 0.25);
            row
        })
        .collect();
    aircraft["polar"]["height_levels"] =
        serde_json::json!([{ "height_ratio": 0.1, "rows": level_rows }]);
    let aircraft = serde_json::to_vec(&aircraft).unwrap();

    let mut application = ApplicationSession::new(ControlMode::Manual, 42);
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(
        &mut application,
        SessionCommand::SelectWeather {
            weather: WeatherClass::Calm,
        },
    );
    application
        .select_aircraft(crate::SelectedAircraft::decode(aircraft).unwrap())
        .unwrap();
    execute(&mut application, SessionCommand::Prepare {});

    let definition = application.aircraft.as_ref().unwrap().definition();
    let surfaces = definition.surfaces().unwrap();
    let height_levels = definition.height_levels().unwrap();
    assert_eq!(height_levels.len(), 1);
    let loads = application
        .prepared
        .as_ref()
        .unwrap()
        .loads(definition, &surfaces, &height_levels)
        .unwrap();

    // One metre above the surface at trim-like speed, identity attitude.
    let state = FlightState::try_new(
        NedPoint::try_new(0.0, 0.0, -1.0).unwrap(),
        NedVector::try_new(9.7, 0.0, 0.0).unwrap(),
        UnitQuaternion::IDENTITY,
        BodyVector::zero(),
        0.0,
        0.0,
    )
    .unwrap();
    let density = definition.document().trim.air_density_kg_m3;
    let flight_static = loads
        .evaluate_hybrid(&state, TailIncidence::neutral())
        .unwrap()
        .static_wrench()
        .force_body_newtons()
        .components();

    // The preparation path builds its load from the level-carrying polar;
    // the flight load must agree with it exactly.
    let prepared_load = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(
            definition.polar_with_levels(&height_levels).unwrap(),
            &surfaces,
        )
        .unwrap(),
        density,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let prepared_static = prepared_load
        .evaluate_hybrid(&state, TailIncidence::neutral())
        .unwrap()
        .static_wrench()
        .force_body_newtons()
        .components();
    assert_eq!(flight_static, prepared_static);

    // Against the plain table, the level's lift offset shows up in full at
    // this height (below the level, so the blend clamps to it).
    let base_load = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        density,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let base_static = base_load
        .evaluate_hybrid(&state, TailIncidence::neutral())
        .unwrap()
        .static_wrench()
        .force_body_newtons()
        .components();
    let dynamic_area =
        0.5 * density * 9.7 * 9.7 * definition.polar().unwrap().reference().area_square_meters();
    assert!(((base_static[2] - flight_static[2]) - dynamic_area * 0.25).abs() < 1.0);
}
