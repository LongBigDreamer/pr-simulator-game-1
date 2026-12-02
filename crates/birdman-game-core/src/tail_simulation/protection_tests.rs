use super::*;
use crate::tail_control::test_control as advance_tail_control;
use crate::{
    AerodynamicStage, BodyPoint, BodyVector, FbwAuthority, HybridError, HybridModel, HybridSite,
    NedPoint, NedVector, TailAngleOfAttackGuard, TailPilotPositionIntent, TestAircraft,
    UnitQuaternion, WindError, WindField,
};
use core::cell::Cell;

#[test]
fn pid_memory_admission_uses_the_actual_full_partial_or_zero_physical_interval() {
    let definition = TestAircraft::try_new().unwrap();
    let aircraft = definition.aircraft();
    let surfaces = definition.surfaces().unwrap();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        1.225,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let rate = crate::PidConfig::try_new(0.0, 1.0, 0.0, [-0.2, 0.2], [-0.2, 0.2], 0.0).unwrap();
    let profile = crate::TailControlProfile::try_new(
        crate::PitchController::Rate { rate },
        crate::YawController::Rate { rate },
        [[-0.2, 0.2]; 2],
        [[-0.2, 0.2]; 2],
        1.0,
        crate::ControllerReference::try_new(0.0, 10.0).unwrap(),
    )
    .unwrap();
    let config = TailFlightTickConfig::new(
        ControlMode::Automatic,
        profile,
        TailPilotPositionMapping::try_new(&aircraft, 0.0).unwrap(),
        Gravity::try_new(0.0).unwrap(),
    );
    let input = TailFlightTickInput::new(
        TailPilotIntent::try_new(0.0, 0.0).unwrap(),
        TailRateTarget::try_new(0.1, 0.0).unwrap(),
        TailPilotPositionCommand::Hold,
    );
    let points = [BodyPoint::try_new(0.0, 0.0, 0.0).unwrap()];
    let geometry = WaterContactGeometry::try_new(&points).unwrap();
    for down in [-10.0, -0.004, 0.0] {
        let previous = state(
            &aircraft,
            [10.0, 0.0, 1.0],
            [0.0; 3],
            TailIncidence::neutral(),
            down,
        );
        let report = advance_tail_flight_tick_with_contact_report(
            &aircraft, previous, config, input, &loads, geometry,
        )
        .unwrap();
        let (memory, elapsed) = match report.outcome() {
            TailFlightTickOutcome::Advanced(next) => (next.controller_state(), PHYSICS_DT_SECONDS),
            TailFlightTickOutcome::WaterContact(sample) => {
                if down < 0.0 {
                    assert!(sample.fraction() > 0.0 && sample.fraction() < 1.0);
                }
                (
                    sample.controller_state(),
                    sample.fraction() * PHYSICS_DT_SECONDS,
                )
            }
        };
        assert!((memory.stages()[3].integral() - 0.1 * elapsed).abs() < 1e-15);
        if elapsed == 0.0 {
            assert_eq!(memory, previous.controller_state());
        } else {
            assert_eq!(memory.stages()[3].previous_measurement(), Some(0.0));
        }
        let sensors = observe_tail_controller(&aircraft, previous, &loads).unwrap();
        assert_eq!(
            sensors.composite_cg_velocity_ned_mps,
            previous.flight_state().datum_velocity_ned()
        );
        assert_eq!(
            sensors.water_clearance_m,
            -sensors.telemetry.composite_cg_position_ned_m.components()[2]
        );
        let total = loads
            .evaluate_hybrid(&previous.flight_state(), previous.incidence())
            .unwrap()
            .total_wrench()
            .force_body_newtons()
            .components();
        for (actual, force) in sensors
            .specific_force_frd_mps2
            .components()
            .into_iter()
            .zip(total)
        {
            assert!(
                (actual - force / (aircraft.airframe_mass_kg() + aircraft.pilot_mass_kg())).abs()
                    < 1e-12 * (actual.abs() + 1.0)
            );
        }
        // Flight equivalence uses the same pilot Hold with no pilot-guard intervention.
        let candidate = crate::advance_tail_control(
            previous.incidence(),
            previous.controller_state(),
            profile,
            ControlMode::Automatic,
            input.manual_intent(),
            input.desired_body_rate(),
            crate::TailControlObservation {
                body_rate: previous.flight_state().angular_velocity_body(),
                euler_rad: Some([0.0; 3]),
                airspeed_mps: sensors.telemetry.airspeed_mps,
                datum_alpha_rad: sensors.datum_alpha_rad,
            },
            PHYSICS_DT_SECONDS,
            aircraft.tail_actuators(),
        )
        .unwrap();
        let external_input = input.with_external_request(candidate.hardware().requested());
        let external_config = TailFlightTickConfig::external(
            ControlMode::Automatic,
            config.pilot_mapping,
            config.gravity,
        );
        let external = advance_tail_flight_tick_with_contact_report(
            &aircraft,
            previous,
            external_config,
            external_input,
            &loads,
            geometry,
        )
        .unwrap();
        match (report.outcome(), external.outcome()) {
            (TailFlightTickOutcome::Advanced(a), TailFlightTickOutcome::Advanced(b)) => {
                assert_eq!(a.flight_state(), b.flight_state());
                assert_eq!(a.incidence(), b.incidence());
                assert_eq!(a.pilot_position_target(), b.pilot_position_target());
                assert_eq!(b.controller_state(), previous.controller_state());
            }
            (TailFlightTickOutcome::WaterContact(a), TailFlightTickOutcome::WaterContact(b)) => {
                assert_eq!(a.flight_state(), b.flight_state());
                assert_eq!(a.incidence(), b.incidence());
                assert_eq!(a.fraction(), b.fraction());
                assert_eq!(a.moment(), b.moment());
            }
            _ => panic!("external and builtin physical outcomes diverged"),
        }
        if let Some(applied) = external.applied_controls() {
            let actual = applied.commands().external().unwrap();
            assert_eq!(
                candidate
                    .admitted_state_with_hardware(elapsed, actual)
                    .unwrap(),
                memory
            );
            let recorded = crate::FlightRecordTailInput::from_applied(
                applied,
                previous.pilot_position_target(),
            );
            assert_eq!(recorded.manual_incidence_target(), None);
            assert_eq!(recorded.commands(), TailControlReport::External(actual));
        } else {
            assert_eq!(candidate.admitted_state(0.0).unwrap(), memory);
        }
        assert!(
            advance_tail_flight_tick_with_contact_report(
                &aircraft,
                previous,
                config,
                external_input,
                &loads,
                geometry
            )
            .is_err()
        );
        assert!(
            advance_tail_flight_tick_with_contact_report(
                &aircraft,
                previous,
                external_config,
                input,
                &loads,
                geometry
            )
            .is_err()
        );
    }
}

#[test]
fn evaluated_report_transfers_controls_and_normalizes_only_zero_contact() {
    let definition = TestAircraft::try_new().unwrap();
    let aircraft = definition.aircraft();
    let previous = state(
        &aircraft,
        [10.0, 0.0, 0.0],
        [0.0; 3],
        TailIncidence::try_new(-0.02, 0.01).unwrap(),
        -10.0,
    );
    let next = TailFlightTickState {
        tick_index: previous.tick_index + 1,
        pilot_position_target: PilotPositionTarget::try_new(&aircraft, 0.1).unwrap(),
        ..state(
            &aircraft,
            [9.0, 0.0, 1.0],
            [0.0; 3],
            TailIncidence::try_new(0.03, -0.01).unwrap(),
            0.0,
        )
    };
    let input = input_holding_incidence(next.incidence);
    let controls = TailAppliedControls {
        input,
        commands: TailControlReport::BuiltIn(
            commands(previous, config(&aircraft, ControlMode::Manual, 1.0), input).commands(),
        ),
    };
    let report = evaluated_tick_report(previous, next, controls, None);
    assert_eq!(report.outcome(), TailFlightTickOutcome::Advanced(next));
    assert_eq!(report.applied_controls(), Some(controls));
    for fraction in [0.0, -0.0, f64::from_bits(1), 0.5, 1.0] {
        let contact = TailWaterContactSample {
            controller_state: next.controller_state,
            interval_start_tick: previous.tick_index,
            fraction,
            moment: if fraction == 0.0 {
                TailWaterContactMoment::ExistingBoundary
            } else {
                TailWaterContactMoment::WithinInterval
            },
            contact_point_index: 3,
            flight_state: next.flight_state,
            incidence: next.incidence,
            pilot_position_target: next.pilot_position_target,
            wing_bending_factor: next.wing_bending_factor,
        };
        let report = evaluated_tick_report(previous, next, controls, Some(contact));
        let TailFlightTickOutcome::WaterContact(published) = report.outcome() else {
            panic!("expected the evaluated contact");
        };
        assert_eq!(published.fraction().to_bits(), fraction.to_bits());
        assert_eq!(published.contact_point_index(), 3);
        if fraction == 0.0 {
            assert_eq!(report.applied_controls(), None);
            assert_eq!(published.flight_state(), previous.flight_state());
            assert_eq!(published.incidence(), previous.incidence());
            assert_eq!(
                published.pilot_position_target(),
                previous.pilot_position_target()
            );
        } else {
            assert_eq!(report.applied_controls(), Some(controls));
            assert_eq!(published, contact);
        }
    }
}

#[test]
fn existing_contact_retains_accepted_state_before_a_future_wind_domain_failure() {
    let definition = TestAircraft::try_new().unwrap();
    let surfaces = definition.surfaces().unwrap();
    let aircraft = definition.aircraft();
    let previous = state(
        &aircraft,
        [10.0, 0.0, 1.0],
        [0.0; 3],
        TailIncidence::neutral(),
        0.0,
    );
    let maximum_down = surfaces
        .iter()
        .flat_map(|surface| surface.proxies())
        .map(|proxy| proxy.point().components()[2])
        .fold(0.0, f64::max);
    let wind_samples = [NedVector::zero(); 8];
    let wind = WindField::grid(
        NedPoint::try_new(-32.0, -32.0, -32.0).unwrap(),
        NedVector::try_new(64.0, 64.0, 32.0 + maximum_down + 0.001).unwrap(),
        [2; 3],
        &wind_samples,
    )
    .unwrap();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        1.225,
        wind,
    )
    .unwrap();
    loads
        .evaluate_hybrid(&previous.flight_state(), previous.incidence())
        .unwrap();
    let config = config(&aircraft, ControlMode::Manual, 1.0);
    let input = input_holding_incidence(TailIncidence::try_new(0.03, -0.04).unwrap());
    let future_error =
        advance_tail_flight_tick(&aircraft, previous, config, input, &loads).unwrap_err();
    let cause = hybrid_error(future_error);
    assert_eq!(cause.cause(), AeroError::Wind(WindError::OutsideGrid));
    assert_ne!(cause.stage(), Some(AerodynamicStage::First));
    let points = [
        BodyPoint::try_new(0.0, 0.0, -0.1).unwrap(),
        BodyPoint::origin(),
        BodyPoint::try_new(0.0, 0.0, 0.1).unwrap(),
    ];
    let geometry = WaterContactGeometry::try_new(&points).unwrap();
    let report = advance_tail_flight_tick_with_contact_report(
        &aircraft, previous, config, input, &loads, geometry,
    )
    .unwrap();
    let TailFlightTickOutcome::WaterContact(contact) = report.outcome() else {
        panic!("expected the existing boundary contact");
    };
    assert_eq!(contact.interval_start_tick(), previous.tick_index());
    assert_eq!(contact.fraction(), 0.0);
    assert_eq!(contact.contact_point_index(), 1);
    assert_eq!(contact.flight_state(), previous.flight_state());
    assert_eq!(contact.incidence(), previous.incidence());
    assert_eq!(
        contact.pilot_position_target(),
        previous.pilot_position_target()
    );
    assert_eq!(report.applied_controls(), None);
}

#[test]
fn alpha_guard_applies_effective_pilot_targets_without_clamping_state_or_losing_hold_set_reports() {
    let definition = TestAircraft::try_new().unwrap();
    let surfaces = definition.surfaces().unwrap();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        1.225,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let aircraft = definition.aircraft();
    let alpha: f64 = 0.08;
    let previous = state(
        &aircraft,
        [10.0 * libm::cos(alpha), 0.0, 10.0 * libm::sin(alpha)],
        [0.0; 3],
        TailIncidence::neutral(),
        -50.0,
    );
    let before = previous;
    let profile = crate::tail_control::test_profile(0.2, 0.2).with_angle_of_attack_guard(
        TailAngleOfAttackGuard::try_new([-0.09, 0.09], 0.04, 0.5, 1.0, 1.6).unwrap(),
    );
    let points = [BodyPoint::origin()];
    let geometry = WaterContactGeometry::try_new(&points).unwrap();
    for mode in [
        ControlMode::Manual,
        ControlMode::Shared(FbwAuthority::try_new(0.5).unwrap()),
        ControlMode::Automatic,
    ] {
        let config = TailFlightTickConfig::new(
            mode,
            profile,
            TailPilotPositionMapping::try_new(&aircraft, 0.0).unwrap(),
            Gravity::try_new(0.0).unwrap(),
        );
        let set = TailFlightTickInput::new(
            TailPilotIntent::try_new(0.0, 0.0).unwrap(),
            TailRateTarget::try_new(0.0, 0.0).unwrap(),
            TailPilotPositionCommand::Set(TailPilotPositionIntent::try_new(-0.5).unwrap()),
        );
        let report = advance_tail_flight_tick_with_contact_report(
            &aircraft, previous, config, set, &loads, geometry,
        )
        .unwrap();
        let TailFlightTickOutcome::Advanced(next) = report.outcome() else {
            panic!("expected airborne pilot protection");
        };
        assert!((next.pilot_position_target().position_m() + 0.08).abs() < 1.0e-14);
        assert!(
            next.flight_state().pilot_position_m() < previous.flight_state().pilot_position_m()
        );
        assert!(next.flight_state().pilot_position_m() > next.pilot_position_target().position_m());
        assert_eq!(report.applied_controls().unwrap().input(), set);
        assert_eq!(
            report.applied_controls().unwrap().commands(),
            TailControlReport::BuiltIn(commands(previous, config, set).commands())
        );
        let hold = TailFlightTickInput::new(
            set.manual_intent(),
            set.desired_body_rate(),
            TailPilotPositionCommand::Hold,
        );
        let held_report = advance_tail_flight_tick_with_contact_report(
            &aircraft, next, config, hold, &loads, geometry,
        )
        .unwrap();
        let TailFlightTickOutcome::Advanced(held) = held_report.outcome() else {
            panic!("expected airborne held-target protection");
        };
        assert_eq!(
            held_report
                .applied_controls()
                .unwrap()
                .input()
                .pilot_position_command(),
            TailPilotPositionCommand::Hold
        );
        // Hold retains the demand resolved by Set, and the guard projects
        // that demand again; the previous applied target is not re-projected.
        assert_eq!(held.pilot_position_demand(), next.pilot_position_demand());
        assert!(
            held.pilot_position_target().position_m() <= 0.0
                && held.pilot_position_target().position_m()
                    >= next.pilot_position_demand().position_m()
        );
        let safe = TailFlightTickInput::new(
            set.manual_intent(),
            set.desired_body_rate(),
            TailPilotPositionCommand::Set(TailPilotPositionIntent::try_new(1.0).unwrap()),
        );
        assert_eq!(
            advance_tail_flight_tick(&aircraft, previous, config, safe, &loads)
                .unwrap()
                .pilot_position_target()
                .position_m(),
            0.4
        );
    }
    assert_eq!(previous, before);
}

#[test]
fn undefined_or_unavailable_datum_alpha_keeps_original_physics_and_first_stage_failure() {
    let definition = TestAircraft::try_new().unwrap();
    let surfaces = definition.surfaces().unwrap();
    let model = HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap();
    let aircraft = definition.aircraft();
    let previous = state(
        &aircraft,
        [0.0; 3],
        [0.0; 3],
        TailIncidence::neutral(),
        -50.0,
    );
    let original_config = config(&aircraft, ControlMode::Manual, 1.0);
    let guarded_config = TailFlightTickConfig::new(
        original_config.mode,
        original_config.profile.unwrap().with_angle_of_attack_guard(
            TailAngleOfAttackGuard::try_new([-0.09, 0.09], 0.04, 0.5, 1.0, 1.6).unwrap(),
        ),
        original_config.pilot_mapping,
        original_config.gravity,
    );
    let input = input_holding_incidence(TailIncidence::neutral());
    let uniform =
        HybridAerodynamicLoad::try_new(model, 1.225, WindField::uniform(NedVector::zero()))
            .unwrap();
    assert_eq!(
        datum_angle_of_attack(previous.flight_state(), &uniform),
        Ok(None)
    );
    assert_eq!(
        observe_tail_controller(&aircraft, previous, &uniform)
            .unwrap()
            .datum_alpha_rad,
        None
    );
    // A field can cover the composite CG while excluding the distinct datum point.
    let displaced = TailFlightTickState::try_new(
        &aircraft,
        previous.tick_index(),
        FlightState::try_new(
            previous.flight_state().datum_position_ned(),
            NedVector::try_new(10.0, 0.0, 1.0).unwrap(),
            UnitQuaternion::IDENTITY,
            BodyVector::zero(),
            0.2,
            0.0,
        )
        .unwrap(),
        TailIncidence::neutral(),
        previous.pilot_position_target(),
    )
    .unwrap();
    let cg = observe_tail_controller(&aircraft, displaced, &uniform)
        .unwrap()
        .telemetry
        .composite_cg_position_ned_m
        .components();
    assert_ne!(
        cg[0],
        displaced.flight_state().datum_position_ned().components()[0]
    );
    let samples = [NedVector::zero(); 8];
    let cg_only = HybridAerodynamicLoad::try_new(
        model,
        1.225,
        WindField::grid(
            NedPoint::try_new(cg[0] - 0.001, cg[1] - 0.001, cg[2] - 0.001).unwrap(),
            NedVector::try_new(0.002, 0.002, 0.002).unwrap(),
            [2; 3],
            &samples,
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        crate::scenario::derive_flight_telemetry(&aircraft, displaced.flight_state(), |point| {
            cg_only.wind_velocity_at(point)
        },)
        .is_ok()
    );
    assert_eq!(
        observe_tail_controller(&aircraft, displaced, &cg_only),
        Err(TailFlightTickError::Telemetry(
            crate::FlightTelemetryError::Wind(WindError::OutsideGrid)
        ))
    );
    assert_eq!(
        advance_tail_flight_tick(&aircraft, previous, guarded_config, input, &uniform),
        advance_tail_flight_tick(&aircraft, previous, original_config, input, &uniform)
    );
    let velocities = [NedVector::zero(); 8];
    let wind = WindField::grid(
        NedPoint::origin(),
        NedVector::try_new(1.0, 1.0, 1.0).unwrap(),
        [2; 3],
        &velocities,
    )
    .unwrap();
    let loads = HybridAerodynamicLoad::try_new(model, 1.225, wind).unwrap();
    let original =
        advance_tail_flight_tick(&aircraft, previous, original_config, input, &loads).unwrap_err();
    assert_eq!(
        advance_tail_flight_tick(&aircraft, previous, guarded_config, input, &loads),
        Err(original)
    );
    let cause = hybrid_error(original);
    assert_eq!(cause.site(), HybridSite::Datum);
    assert_eq!(cause.cause(), AeroError::Wind(WindError::OutsideGrid));
    assert_eq!(cause.stage(), Some(AerodynamicStage::First));
    let points = [BodyPoint::origin()];
    assert_eq!(
        advance_tail_flight_tick_with_contact_report(
            &aircraft,
            previous,
            original_config,
            input,
            &loads,
            WaterContactGeometry::try_new(&points).unwrap(),
        ),
        Err(original)
    );
}

#[test]
fn shortened_contact_search_retains_contact_errors_and_elapsed_time() {
    let definition = TestAircraft::try_new().unwrap();
    let aircraft = definition.aircraft();
    let state = state(
        &aircraft,
        [10.0, 0.0, 1.0],
        [0.0; 3],
        TailIncidence::neutral(),
        -1.0,
    )
    .flight_state();
    let wind_failure = |stage| {
        TailFlightTickError::Dynamics(DynamicsError::Load(LoadError::Aerodynamic(
            AerodynamicEvaluationError::Hybrid(
                HybridError::new(HybridSite::Datum, AeroError::Wind(WindError::OutsideGrid))
                    .with_stage(stage),
            ),
        )))
    };
    let original = wind_failure(AerodynamicStage::Second);
    assert!(!future_wind_domain_failure(wind_failure(
        AerodynamicStage::First
    )));
    assert!(!future_wind_domain_failure(TailFlightTickError::Dynamics(
        DynamicsError::NonFinite
    )));
    for error in [
        ContactError::UnresolvedMotion,
        ContactError::Math(crate::MathError::NonFinite),
    ] {
        assert_eq!(
            contact_before_wind_exit(|_| Err(TailFlightTickError::Contact(error)), original),
            Err(TailFlightTickError::Contact(error))
        );
    }
    assert_eq!(
        contact_before_wind_exit(
            |_| Err(TailFlightTickError::Dynamics(DynamicsError::NonFinite)),
            original,
        ),
        Err(original)
    );
    let calls = Cell::new(0);
    let (_, contact, _) = contact_before_wind_exit(
        |fraction| {
            calls.set(calls.get() + 1);
            if fraction > 0.1 {
                return Err(original);
            }
            Ok((
                state,
                (fraction >= 0.025).then_some(FlightStateContactSample {
                    interval_start_tick: 7,
                    fraction: 0.025 / fraction,
                    contact_point_index: 0,
                    flight_state: state,
                }),
                PublishedLoad {
                    tail_wrenches: [None; 2],
                    drag_breakdown: DragBreakdown::zero(),
                    limits: HybridLimits::empty(),
                },
            ))
        },
        original,
    )
    .unwrap();
    assert_eq!(contact.fraction, 0.025);
    assert_eq!(contact.interval_start_tick, 7);
    assert_eq!(calls.get(), 48);
    for (failure, expected_calls) in [
        (TailFlightTickError::Dynamics(DynamicsError::NonFinite), 2),
        (wind_failure(AerodynamicStage::Fourth), 48),
    ] {
        let calls = Cell::new(0);
        assert_eq!(
            contact_before_wind_exit(
                |_| {
                    calls.set(calls.get() + 1);
                    if calls.get() > 1 {
                        return Err(failure);
                    }
                    Ok((
                        state,
                        Some(contact),
                        PublishedLoad {
                            tail_wrenches: [None; 2],
                            drag_breakdown: DragBreakdown::zero(),
                            limits: HybridLimits::empty(),
                        },
                    ))
                },
                original,
            ),
            Err(original)
        );
        assert_eq!(calls.get(), expected_calls);
    }
    assert_eq!(
        contact_before_wind_exit(
            |_| {
                Ok((
                    state,
                    Some(FlightStateContactSample {
                        interval_start_tick: 7,
                        fraction: f64::from_bits(1),
                        contact_point_index: 0,
                        flight_state: state,
                    }),
                    PublishedLoad {
                        tail_wrenches: [None; 2],
                        drag_breakdown: DragBreakdown::zero(),
                        limits: HybridLimits::empty(),
                    },
                ))
            },
            original,
        ),
        Err(TailFlightTickError::Contact(ContactError::UnresolvedMotion))
    );
}

pub(super) fn state(
    aircraft: &AircraftModel,
    velocity: [f64; 3],
    rates: [f64; 3],
    incidence: TailIncidence,
    down: f64,
) -> TailFlightTickState {
    TailFlightTickState::try_new(
        aircraft,
        7,
        FlightState::try_new(
            NedPoint::try_new(0.0, 0.0, down).unwrap(),
            NedVector::try_new(velocity[0], velocity[1], velocity[2]).unwrap(),
            UnitQuaternion::IDENTITY,
            BodyVector::try_new(rates[0], rates[1], rates[2]).unwrap(),
            0.0,
            0.0,
        )
        .unwrap(),
        incidence,
        TailPilotPositionMapping::try_new(aircraft, 0.0)
            .unwrap()
            .trim_target(),
    )
    .unwrap()
}

pub(super) fn config(
    aircraft: &AircraftModel,
    mode: ControlMode,
    _slew_rad_per_second: f64,
) -> TailFlightTickConfig {
    TailFlightTickConfig::new(
        mode,
        crate::tail_control::test_profile(0.2, 0.2),
        TailPilotPositionMapping::try_new(aircraft, 0.0).unwrap(),
        Gravity::try_new(0.0).unwrap(),
    )
}

pub(super) fn trial<'provider, 'environment>(
    aircraft: &'provider AircraftModel,
    previous: TailFlightTickState,
    config: TailFlightTickConfig,
    input: TailFlightTickInput,
    loads: &'provider HybridAerodynamicLoad<'environment>,
) -> TailTickTrial<'provider, 'environment, 'static> {
    let target = config
        .pilot_mapping
        .resolve(
            aircraft,
            previous.pilot_position_target,
            input.pilot_position,
        )
        .unwrap();
    TailTickTrial {
        aircraft,
        previous,
        tick_index: previous.tick_index + 1,
        pilot_position_target: target,
        pilot_acceleration: pilot_target_acceleration(
            aircraft,
            &previous.flight_state,
            target,
            PHYSICS_DT_SECONDS,
        )
        .unwrap(),
        gravity: config.gravity,
        loads,
        geometry: TailTrialGeometry::None,
    }
}

pub(super) fn commands(
    previous: TailFlightTickState,
    config: TailFlightTickConfig,
    input: TailFlightTickInput,
) -> crate::TailControlUpdate {
    advance_tail_control(
        previous.incidence,
        config.profile.unwrap(),
        config.mode,
        input.pilot,
        input.desired_rate,
        previous.flight_state.angular_velocity_body(),
        PHYSICS_DT_SECONDS,
        [crate::TailActuatorLimits::try_new([-0.2, 0.2], 1.0).unwrap(); 2],
    )
    .unwrap()
}

fn hybrid_error(error: TailFlightTickError) -> HybridError {
    let TailFlightTickError::Dynamics(DynamicsError::Load(LoadError::Aerodynamic(
        AerodynamicEvaluationError::Hybrid(error),
    ))) = error
    else {
        panic!("expected the original hybrid aerodynamic failure");
    };
    error
}

fn rejected_trial(result: Result<TailTrialOutcome, TailFlightTickError>) -> TailFlightTickError {
    match result {
        Err(error) => error,
        Ok(_) => panic!("expected a rejected nominal trial"),
    }
}

pub(super) fn input_holding_incidence(incidence: TailIncidence) -> TailFlightTickInput {
    TailFlightTickInput::new(
        TailPilotIntent::try_new(
            -incidence.elevator_rad() / 0.2,
            -incidence.rudder_rad() / 0.2,
        )
        .unwrap(),
        TailRateTarget::try_new(0.0, 0.0).unwrap(),
        TailPilotPositionCommand::Hold,
    )
}

struct ObservedStages<'provider, 'environment> {
    held: HeldTailLoad<'provider, 'environment>,
    states: Cell<[Option<FlightState>; 4]>,
    count: Cell<usize>,
}

impl ExternalLoadProvider for ObservedStages<'_, '_> {
    fn evaluate(&self, aircraft: &AircraftModel, state: &FlightState) -> Result<Wrench, LoadError> {
        let index = self.count.get();
        assert!(index < 4);
        let mut states = self.states.get();
        states[index] = Some(*state);
        self.states.set(states);
        self.count.set(index + 1);
        self.held.evaluate(aircraft, state)
    }
}

#[test]
fn weighted_endpoint_failure_is_not_fourth_stage_or_a_post_contact_rejection() {
    let definition = TestAircraft::try_new().unwrap();
    let surfaces = definition.surfaces().unwrap();
    let horizontal_tail = [surfaces[1]];
    let model = HybridModel::try_new(definition.polar().unwrap(), &horizontal_tail).unwrap();
    let uniform_loads =
        HybridAerodynamicLoad::try_new(model, 1.2, WindField::uniform(NedVector::zero())).unwrap();
    let aircraft = definition.aircraft();
    let previous = state(
        &aircraft,
        [10.0, 0.0, 1.0],
        [0.0; 3],
        TailIncidence::try_new(0.01, 0.0).unwrap(),
        -0.0005,
    );
    let before = previous;
    let config = config(&aircraft, ControlMode::Manual, 1.0);
    let input = TailFlightTickInput::new(
        TailPilotIntent::try_new(-0.25, 0.0).unwrap(),
        TailRateTarget::try_new(0.0, 0.0).unwrap(),
        TailPilotPositionCommand::Set(TailPilotPositionIntent::try_new(0.5).unwrap()),
    );
    let nominal = commands(previous, config, input);
    let nominal_trial = trial(&aircraft, previous, config, input, &uniform_loads);
    let observer = ObservedStages {
        held: HeldTailLoad {
            loads: &uniform_loads,
            incidence: nominal.incidence(),
        },
        states: Cell::new([None; 4]),
        count: Cell::new(0),
    };
    let weighted = advance(
        &aircraft,
        &previous.flight_state,
        nominal_trial.pilot_acceleration,
        config.gravity,
        &observer,
        PHYSICS_DT_SECONDS,
    )
    .unwrap();
    assert_eq!(observer.count.get(), 4);
    let greatest_stage_north = observer
        .states
        .get()
        .into_iter()
        .map(|stage| stage.unwrap().datum_position_ned().components()[0])
        .fold(f64::NEG_INFINITY, f64::max);
    let weighted_north = weighted.datum_position_ned().components()[0];
    assert!(weighted_north > greatest_stage_north);
    let boundary = greatest_stage_north + 0.5 * (weighted_north - greatest_stage_north);
    let velocities = [NedVector::zero(); 8];
    let wind = WindField::grid(
        NedPoint::try_new(-4.0, -4.0, -4.0).unwrap(),
        NedVector::try_new(boundary + 4.0, 8.0, 8.0).unwrap(),
        [2; 3],
        &velocities,
    )
    .unwrap();
    let loads = HybridAerodynamicLoad::try_new(model, 1.2, wind).unwrap();
    let held = HeldTailLoad {
        loads: &loads,
        incidence: nominal.incidence(),
    };
    assert_eq!(
        advance(
            &aircraft,
            &previous.flight_state,
            nominal_trial.pilot_acceleration,
            config.gravity,
            &held,
            PHYSICS_DT_SECONDS,
        )
        .unwrap(),
        weighted
    );
    let original = rejected_trial(
        trial(&aircraft, previous, config, input, &loads).evaluate(nominal.incidence()),
    );
    let cause = hybrid_error(original);
    assert_eq!(cause.site(), HybridSite::Datum);
    assert_eq!(cause.cause(), AeroError::Wind(WindError::OutsideGrid));
    assert_eq!(cause.stage(), None);
    assert_eq!(
        advance_tail_flight_tick(&aircraft, previous, config, input, &loads),
        Err(original)
    );
    let points = [BodyPoint::origin()];
    let geometry = WaterContactGeometry::try_new(&points).unwrap();
    let report = advance_tail_flight_tick_with_contact_report(
        &aircraft, previous, config, input, &loads, geometry,
    )
    .unwrap();
    let TailFlightTickOutcome::WaterContact(sample) = report.outcome() else {
        panic!("expected a valid fractional contact before the rejected integer endpoint");
    };
    assert!(sample.fraction() > 0.0 && sample.fraction() < 1.0);
    assert_eq!(sample.incidence(), nominal.incidence());
    assert_eq!(
        sample.pilot_position_target(),
        nominal_trial.pilot_position_target
    );
    let applied = report.applied_controls().unwrap();
    assert_eq!(applied.input(), input);
    assert_eq!(
        applied.commands(),
        TailControlReport::BuiltIn(nominal.commands())
    );
    loads
        .evaluate_hybrid(&sample.flight_state(), sample.incidence())
        .unwrap();
    let at_water = state(
        &aircraft,
        [10.0, 0.0, 1.0],
        [0.0; 3],
        previous.incidence,
        0.0,
    );
    let report = advance_tail_flight_tick_with_contact_report(
        &aircraft, at_water, config, input, &loads, geometry,
    )
    .unwrap();
    let TailFlightTickOutcome::WaterContact(sample) = report.outcome() else {
        panic!("expected contact at the interval start");
    };
    assert_eq!(sample.fraction(), 0.0);
    assert_eq!(sample.flight_state(), at_water.flight_state);
    assert_eq!(sample.incidence(), at_water.incidence);
    assert_ne!(sample.incidence(), nominal.incidence());
    assert_eq!(
        sample.pilot_position_target(),
        at_water.pilot_position_target
    );
    assert_ne!(
        sample.pilot_position_target(),
        nominal_trial.pilot_position_target
    );
    assert_eq!(report.applied_controls(), None);
    assert_eq!(previous, before);
}

#[test]
fn held_pilot_demand_is_monotonic_and_survives_guard_projection() {
    let definition = TestAircraft::try_new().unwrap();
    let surfaces = definition.surfaces().unwrap();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        1.225,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let aircraft = definition.aircraft();
    let alpha: f64 = 0.08;
    let mut current = state(
        &aircraft,
        [10.0 * libm::cos(alpha), 0.0, 10.0 * libm::sin(alpha)],
        [0.0; 3],
        TailIncidence::neutral(),
        -50.0,
    );
    let profile = crate::tail_control::test_profile(0.2, 0.2).with_angle_of_attack_guard(
        TailAngleOfAttackGuard::try_new([-0.09, 0.09], 0.04, 0.5, 1.0, 1.6).unwrap(),
    );
    let mapping = TailPilotPositionMapping::try_new(&aircraft, 0.0).unwrap();
    let config = TailFlightTickConfig::new(
        ControlMode::Manual,
        profile,
        mapping,
        Gravity::try_new(0.0).unwrap(),
    );
    // Hold the decrease direction for 150 ticks, integrating the requested
    // position from the retained demand exactly as the application does.
    let mut requested = current.pilot_position_demand().position_m();
    let mut velocity_sign_changes = 0_usize;
    let mut previous_velocity_sign = 0_i32;
    let mut guard_projected = false;
    for _ in 0..150 {
        requested = (requested - 0.004).clamp(-0.4, 0.4);
        let intent = mapping
            .normalized_target(PilotPositionTarget::try_new(&aircraft, requested).unwrap())
            .unwrap();
        let input = TailFlightTickInput::new(
            TailPilotIntent::try_new(0.0, 0.0).unwrap(),
            TailRateTarget::try_new(0.0, 0.0).unwrap(),
            TailPilotPositionCommand::Set(intent),
        );
        current = advance_tail_flight_tick(&aircraft, current, config, input, &loads).unwrap();
        let demand = current.pilot_position_demand().position_m();
        assert!(
            (demand - requested).abs() < 1.0e-12,
            "demand {demand} must store the resolved request {requested}"
        );
        let applied = current.pilot_position_target().position_m();
        assert!(
            demand <= applied && applied <= 0.0,
            "applied {applied} must be the guard projection of demand {demand} toward trim"
        );
        guard_projected |= applied - demand > 0.01;
        let velocity = current.flight_state().pilot_velocity_mps();
        let sign = if velocity > 1.0e-9 {
            1
        } else if velocity < -1.0e-9 {
            -1
        } else {
            0
        };
        if sign != 0 && previous_velocity_sign != 0 && sign != previous_velocity_sign {
            velocity_sign_changes += 1;
        }
        if sign != 0 {
            previous_velocity_sign = sign;
        }
    }
    assert!(
        guard_projected,
        "the guard must project the demand in this fixture"
    );
    assert!((current.pilot_position_demand().position_m() + 0.4).abs() < 1.0e-12);
    // Hold retains the demand verbatim while the guard keeps projecting it,
    // and the pilot settles on the applied target without hunting.
    let held_demand = current.pilot_position_demand();
    for _ in 0..50 {
        let input = TailFlightTickInput::new(
            TailPilotIntent::try_new(0.0, 0.0).unwrap(),
            TailRateTarget::try_new(0.0, 0.0).unwrap(),
            TailPilotPositionCommand::Hold,
        );
        current = advance_tail_flight_tick(&aircraft, current, config, input, &loads).unwrap();
        assert_eq!(current.pilot_position_demand(), held_demand);
        let velocity = current.flight_state().pilot_velocity_mps();
        let sign = if velocity > 1.0e-9 {
            1
        } else if velocity < -1.0e-9 {
            -1
        } else {
            0
        };
        if sign != 0 && previous_velocity_sign != 0 && sign != previous_velocity_sign {
            velocity_sign_changes += 1;
        }
        if sign != 0 {
            previous_velocity_sign = sign;
        }
    }
    assert!(
        velocity_sign_changes <= 1,
        "pilot velocity reversed {velocity_sign_changes} times during a single hold"
    );
    assert!(
        (current.flight_state().pilot_position_m() - current.pilot_position_target().position_m())
            .abs()
            < 0.01
    );
}
