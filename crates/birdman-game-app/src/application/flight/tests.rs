use super::*;
use crate::application::{ApplicationError, BackendReadiness, SessionCommand};
use crate::flight_input::FlightControlKey;
use birdman_game_core::{
    ControlMode, CountdownProgress, TailFlightTickInput, TailPilotIntent, TailPilotPositionCommand,
    TailPilotPositionIntent, TailRateTarget,
};
use birdman_game_format::WeatherClass;

fn execute(application: &mut ApplicationSession, command: SessionCommand) {
    application
        .execute(command, BackendReadiness::Ready)
        .unwrap();
}

fn launch() -> ApplicationSession {
    let mut application = ApplicationSession::new(ControlMode::Manual, 42);
    execute(&mut application, SessionCommand::OpenSetup {});
    execute(
        &mut application,
        SessionCommand::SelectWeather {
            weather: WeatherClass::Calm,
        },
    );
    execute(&mut application, SessionCommand::Prepare {});
    execute(&mut application, SessionCommand::StartCountdown {});
    let token = application.core_session().countdown_token().unwrap();
    assert_eq!(
        application.observe_countdown(token, 3.0, true),
        Ok(CountdownProgress::Launched)
    );
    application
}

fn key(application: &mut ApplicationSession, key: FlightControlKey, pressed: bool, repeat: bool) {
    application.observe_flight_key(FlightKeyObservation {
        key,
        pressed,
        repeat,
    });
}

fn tick_count(report: FlightFrameReport) -> u32 {
    match report.advance {
        FlightFrameAdvance::Ticks { count, .. } => count,
        other => panic!("expected admitted ticks, got {other:?}"),
    }
}

#[test]
fn frame_ticks_integrate_against_each_confirmed_target_and_keep_the_last_render_interval() {
    let mut configured = ApplicationSession::default();
    execute(&mut configured, SessionCommand::OpenSetup {});
    let settings = crate::flight_input::KeyboardControlSettings {
        invert_pitch: true,
        ramp_seconds: 1.0,
        sensitivity: 0.5,
        pilot_target_rate_mps: 0.2,
        ..crate::flight_input::KeyboardControlSettings::default()
    };
    execute(
        &mut configured,
        SessionCommand::SetKeyboardControls { settings },
    );
    execute(&mut configured, SessionCommand::Prepare {});
    assert_eq!(
        configured.prepared.as_ref().unwrap().keyboard_controls,
        settings
    );
    assert!(
        configured
            .execute(
                SessionCommand::SetKeyboardControls {
                    settings: crate::flight_input::KeyboardControlSettings::default(),
                },
                BackendReadiness::Ready
            )
            .is_err()
    );
    execute(&mut configured, SessionCommand::StartCountdown {});
    let token = configured.core_session().countdown_token().unwrap();
    configured.observe_countdown(token, 3.0, true).unwrap();
    execute(&mut configured, SessionCommand::Abort {});
    execute(&mut configured, SessionCommand::Retry {});
    assert_eq!(
        configured.prepared.as_ref().unwrap().keyboard_controls,
        settings
    );

    let mut framed = launch();
    let mut direct = launch();
    key(&mut framed, FlightControlKey::KeyL, true, false);
    assert_eq!(
        tick_count(framed.advance_flight_frame(1000.0, &[], true).unwrap()),
        0
    );
    let report = framed.advance_flight_frame(1035.0, &[], true).unwrap();
    assert_eq!(tick_count(report), 3);
    assert_eq!(report.previous_tick.unwrap().tick_index(), 2);
    assert!((framed.flight_interpolation_fraction() - 0.5).abs() < 1e-12);
    for _tick in 0..3 {
        let before = direct
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap();
        let target = birdman_game_core::PilotPositionTarget::try_new(
            &direct.prepared.as_ref().unwrap().aircraft,
            before.pilot_position_demand().position_m() + 0.004,
        )
        .unwrap();
        let held = direct
            .core_session()
            .tail_pilot_position_mapping()
            .unwrap()
            .normalized_target(target)
            .unwrap()
            .value();
        direct
            .advance_tail_flight_tick(TailFlightTickInput::new(
                TailPilotIntent::try_new(0.0, 0.0).unwrap(),
                TailRateTarget::try_new(0.0, 0.0).unwrap(),
                TailPilotPositionCommand::Set(TailPilotPositionIntent::try_new(held).unwrap()),
            ))
            .unwrap();
    }
    assert_eq!(
        framed.core_session().snapshot(),
        direct.core_session().snapshot()
    );
    assert_eq!(
        framed.core_session().flight_record().unwrap().samples(),
        direct.core_session().flight_record().unwrap().samples()
    );
    for (control, direction) in [
        (FlightControlKey::KeyJ, -1.0),
        (FlightControlKey::KeyL, 1.0),
    ] {
        let mut application = launch();
        key(&mut application, control, true, false);
        application.advance_flight_frame(1000.0, &[], true).unwrap();
        let mut position = application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap()
            .flight_state()
            .pilot_position_m();
        let mut protected = false;
        let mut stopped = false;
        for tick in 1..=300 {
            application
                .advance_flight_frame(1000.0 + f64::from(tick) * 10.0, &[], true)
                .unwrap();
            let body = application
                .core_session()
                .snapshot()
                .tail_flight_state()
                .unwrap();
            let next = body.flight_state().pilot_position_m();
            assert!(direction * (next - position) >= -1.0e-12);
            if body.pilot_motion_limited() {
                protected = true;
                if body.flight_state().pilot_velocity_mps() == 0.0 {
                    stopped = true;
                    assert_eq!(next, body.pilot_stopping_target().unwrap().position_m());
                }
            }
            position = next;
        }
        assert!(protected && stopped);
        let demand = application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap()
            .pilot_position_demand();
        key(&mut application, control, false, false);
        application.advance_flight_frame(4010.0, &[], true).unwrap();
        let held = application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap();
        assert_eq!(held.pilot_position_demand(), demand);
        assert_eq!(held.flight_state().pilot_position_m(), position);
        assert_eq!(held.flight_state().pilot_velocity_mps(), 0.0);
    }
}

#[test]
fn touch_reversal_retakes_the_certified_stop_without_crossing_its_absolute_coordinate() {
    use crate::flight_input::{FlightTouchControl, FlightTouchObservation, FlightTouchPhase};

    let mut application = launch();
    let mapping = application
        .core_session()
        .tail_pilot_position_mapping()
        .unwrap();
    let state = |application: &ApplicationSession| {
        application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap()
    };
    let touch = |phase, value| FlightTouchObservation {
        generation: 1,
        control: FlightTouchControl::PilotSlider,
        phase,
        axes: [value, 0.0],
    };
    let initial = mapping
        .normalized_target(state(&application).pilot_position_demand())
        .unwrap()
        .value();
    assert!(application.observe_flight_touch(touch(FlightTouchPhase::Acquire, initial)));
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    application.advance_flight_frame(1010.0, &[], true).unwrap();
    assert!(application.observe_flight_touch(touch(FlightTouchPhase::Change, 1.0)));
    let mut tick = 2;
    loop {
        application
            .advance_flight_frame(1000.0 + f64::from(tick) * 10.0, &[], true)
            .unwrap();
        let body = state(&application);
        if body.pilot_motion_limited() && body.flight_state().pilot_velocity_mps() == 0.0 {
            assert_eq!(
                body.flight_state().pilot_position_m(),
                body.pilot_stopping_target().unwrap().position_m()
            );
            break;
        }
        tick += 1;
        assert!(
            tick < 300,
            "expected the genuine flight to reach its protective stop"
        );
    }
    let stopped = state(&application);
    let held = mapping
        .normalized_target(stopped.pilot_stopping_target().unwrap())
        .unwrap()
        .value();
    assert!(held < 0.99);
    assert!(application.observe_flight_touch(touch(FlightTouchPhase::Change, 0.99)));
    tick += 1;
    application
        .advance_flight_frame(1000.0 + f64::from(tick) * 10.0, &[], true)
        .unwrap();
    let resumed = state(&application);
    let demand = mapping
        .normalized_target(resumed.pilot_position_demand())
        .unwrap()
        .value();
    assert!((demand - (held - 0.01)).abs() < 1e-12);
    assert!(resumed.flight_state().pilot_position_m() < stopped.flight_state().pilot_position_m());
    assert!(resumed.flight_state().pilot_velocity_mps() < 0.0);
    // A small reversal immediately after resuming keeps the same acquired gesture.
    assert!(application.observe_flight_touch(touch(FlightTouchPhase::Change, 0.995)));
    tick += 1;
    application
        .advance_flight_frame(1000.0 + f64::from(tick) * 10.0, &[], true)
        .unwrap();
    assert!(
        (mapping
            .normalized_target(state(&application).pilot_position_demand())
            .unwrap()
            .value()
            - (held - 0.005))
            .abs()
            < 1e-12
    );
}

#[test]
fn pause_resume_between_frames_retires_time_and_requires_a_fresh_key_press() {
    let mut application = launch();
    key(&mut application, FlightControlKey::KeyL, true, false);
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    application.advance_flight_frame(1015.0, &[], true).unwrap();
    let held = application
        .core_session()
        .snapshot()
        .tail_flight_state()
        .unwrap()
        .pilot_position_target();
    execute(&mut application, SessionCommand::Pause {});
    key(&mut application, FlightControlKey::KeyL, true, true);
    execute(&mut application, SessionCommand::Resume {});
    key(&mut application, FlightControlKey::KeyL, true, true);
    assert_eq!(
        tick_count(application.advance_flight_frame(6000.0, &[], true).unwrap()),
        0
    );
    assert_eq!(
        tick_count(application.advance_flight_frame(6010.0, &[], true).unwrap()),
        1
    );
    assert_eq!(
        application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap()
            .pilot_position_target(),
        held
    );
    key(&mut application, FlightControlKey::KeyL, false, false);
    key(&mut application, FlightControlKey::KeyL, true, false);
    application.advance_flight_frame(6020.0, &[], true).unwrap();
    assert!(
        application
            .core_session()
            .snapshot()
            .tail_flight_state()
            .unwrap()
            .pilot_position_target()
            .position_m()
            > held.position_m()
    );
}

#[test]
fn processing_delay_recovery_clears_only_its_cause_and_explicit_resume_restarts_at_zero() {
    let mut application = launch();
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    assert_eq!(
        tick_count(application.advance_flight_frame(1150.0, &[], true).unwrap()),
        15
    );
    let retained = application
        .core_session()
        .flight_record()
        .unwrap()
        .samples()
        .to_vec();
    assert_eq!(
        application
            .advance_flight_frame(1300.001, &[], true)
            .unwrap()
            .advance,
        FlightFrameAdvance::ProcessingDelay { blocked: true }
    );
    assert!(!application.core_session().can_resume());
    assert_eq!(
        application.execute(SessionCommand::Resume {}, BackendReadiness::Ready),
        Err(ApplicationError::Session(
            GameSessionError::PauseConditionsRemain
        ))
    );
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, false)
        .unwrap();
    assert_eq!(
        application
            .advance_flight_frame(1310.001, &[], false)
            .unwrap()
            .advance,
        FlightFrameAdvance::ProcessingDelay { blocked: false }
    );
    assert!(!application.core_session().can_resume());
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, true)
        .unwrap();
    assert!(application.core_session().can_resume());
    application
        .advance_flight_frame(1320.001, &[], true)
        .unwrap();
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .samples(),
        retained
    );
    execute(&mut application, SessionCommand::Resume {});
    assert_eq!(
        tick_count(application.advance_flight_frame(9000.0, &[], true).unwrap()),
        0
    );
    assert_eq!(
        tick_count(application.advance_flight_frame(9010.0, &[], true).unwrap()),
        1
    );
}

#[test]
fn terminal_tick_retires_the_rest_of_a_multi_tick_budget() {
    let mut application = launch();
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    // Fly in 150 ms frames (a 15-tick budget each) until the flight reaches
    // its natural termination by water contact; the terminal frame must
    // consume only the ticks up to the terminal tick and retire the rest.
    let mut timestamp = 1000.0;
    let report = loop {
        timestamp += 150.0;
        let report = application
            .advance_flight_frame(timestamp, &[], true)
            .unwrap();
        if application.core_session().snapshot().phase() == SessionPhase::Result {
            break report;
        }
    };
    let consumed = tick_count(report);
    assert!((1..15).contains(&consumed));
    let sample_count = application
        .core_session()
        .flight_record()
        .unwrap()
        .sample_count();
    assert_eq!(
        report.previous_tick.unwrap().tick_index(),
        (sample_count - 2) as u64
    );
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::Result
    );
    assert_eq!(application.flight_interpolation_fraction(), 0.0);
    let retained = application
        .core_session()
        .flight_record()
        .unwrap()
        .samples()
        .to_vec();
    assert_eq!(
        tick_count(
            application
                .advance_flight_frame(timestamp + 10.0, &[], true)
                .unwrap()
        ),
        0
    );
    execute(&mut application, SessionCommand::EnterReplay {});
    assert_eq!(
        tick_count(
            application
                .advance_flight_frame(timestamp + 20.0, &[], true)
                .unwrap()
        ),
        0
    );
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .samples(),
        retained
    );
}

#[test]
fn driver_failure_retains_the_original_cause_until_a_new_flight_is_prepared() {
    let mut application = launch();
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    let retained = application
        .core_session()
        .flight_record()
        .unwrap()
        .samples()
        .to_vec();
    let error = FlightFrameError::Clock(FlightClockError::NonMonotonicTimestamp);
    assert_eq!(
        application.advance_flight_frame(999.0, &[], true),
        Err(error)
    );
    assert_eq!(
        application.advance_flight_frame(1010.0, &[], true),
        Err(error)
    );
    assert_eq!(
        application.execute(SessionCommand::Resume {}, BackendReadiness::Ready),
        Err(ApplicationError::Flight(error))
    );
    assert_eq!(application.flight_failure(), Some(error));
    assert!(!application.can_resume());
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .samples(),
        retained
    );
    execute(&mut application, SessionCommand::Abort {});
    assert_eq!(application.flight_failure(), Some(error));
    assert_eq!(
        tick_count(application.advance_flight_frame(1020.0, &[], true).unwrap()),
        0
    );
    execute(&mut application, SessionCommand::EnterReplay {});
    assert_eq!(application.flight_failure(), Some(error));
    assert_eq!(
        tick_count(application.advance_flight_frame(1030.0, &[], true).unwrap()),
        0
    );
    execute(&mut application, SessionCommand::LeaveReplay {});
    execute(&mut application, SessionCommand::Retry {});
    assert_eq!(application.flight_failure(), None);
    assert_eq!(
        tick_count(application.advance_flight_frame(1040.0, &[], true).unwrap()),
        0
    );
}

#[test]
fn menus_observe_frames_without_consuming_live_flight_ticks() {
    let mut application = ApplicationSession::default();
    assert_eq!(
        tick_count(application.advance_flight_frame(1000.0, &[], true).unwrap()),
        0
    );
    assert_eq!(
        tick_count(application.advance_flight_frame(1100.0, &[], true).unwrap()),
        0
    );
    assert_eq!(application.flight_interpolation_fraction(), 0.0);
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::Title
    );
}

#[test]
fn unavailable_frames_cancel_countdown_and_pause_live_flight_until_explicit_resume() {
    let mut application = launch();
    key(&mut application, FlightControlKey::ArrowUp, true, false);
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    let retained = application
        .core_session()
        .flight_record()
        .unwrap()
        .samples()
        .to_vec();
    let report = application
        .advance_flight_frame(1010.0, &[], false)
        .unwrap();
    assert!(report.phase_changed);
    assert_eq!(tick_count(report), 0);
    assert!(!application.can_resume());
    assert!(
        application
            .advance_flight_frame(1020.0, &[], true)
            .unwrap()
            .phase_changed
    );
    assert!(application.can_resume());
    assert_eq!(
        application
            .core_session()
            .flight_record()
            .unwrap()
            .samples(),
        retained
    );
    execute(&mut application, SessionCommand::Resume {});
    assert_eq!(
        tick_count(application.advance_flight_frame(9000.0, &[], true).unwrap()),
        0
    );
    assert_eq!(
        tick_count(application.advance_flight_frame(9010.0, &[], true).unwrap()),
        1
    );
    execute(&mut application, SessionCommand::Abort {});
    execute(&mut application, SessionCommand::Retry {});
    execute(&mut application, SessionCommand::StartCountdown {});
    let token = application.core_session().countdown_token().unwrap();
    assert!(
        application
            .advance_flight_frame(9020.0, &[], false)
            .unwrap()
            .phase_changed
    );
    assert_eq!(
        application.core_session().snapshot().phase(),
        SessionPhase::BriefingReady
    );
    assert_eq!(
        application.observe_countdown(token, 3.0, true),
        Ok(CountdownProgress::Ignored)
    );
}
