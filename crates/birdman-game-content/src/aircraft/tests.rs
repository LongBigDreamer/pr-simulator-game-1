use super::*;
use crate::{PLAYABLE_AIRCRAFT_JSON, playable_aircraft};

#[test]
fn registered_aircraft_integrates_post_stall_reverse_and_low_speed_flow() {
    use birdman_game_core::{
        ControlMode, FlightState, HybridAerodynamicLoad, NedPoint, NedVector, PilotPositionTarget,
        TailFlightTickConfig, TailFlightTickInput, TailFlightTickState, TailPilotIntent,
        TailPilotPositionCommand, TailRateTarget, UnitQuaternion, WindField,
        advance_tail_flight_tick,
    };
    let definition = playable_aircraft().unwrap();
    let aircraft = definition.aircraft();
    let surfaces = definition.surfaces().unwrap();
    let conditions = definition.document().trim.core_conditions().unwrap();
    let trim = definition.trim().unwrap();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        conditions.air_density_kg_m3(),
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let config = TailFlightTickConfig::new(
        ControlMode::Manual,
        birdman_game_format::controller::ControllerDocument::decode_json(
            crate::DEFAULT_CONTROLLER_JSON,
        )
        .unwrap()
        .core_profile(
            birdman_game_core::ControllerReference::try_new(
                trim.theta_rad(),
                conditions.airspeed_mps(),
            )
            .unwrap(),
            trim.alpha_rad(),
        )
        .unwrap(),
        trim.pilot_mapping().unwrap(),
        conditions.gravity(),
    );
    let input = TailFlightTickInput::new(
        TailPilotIntent::try_new(0.0, 0.0).unwrap(),
        TailRateTarget::try_new(0.0, 0.0).unwrap(),
        TailPilotPositionCommand::Hold,
    );
    for velocity in [
        [9.7 * libm::cos(0.9), 0.0, 9.7 * libm::sin(0.9)],
        [-9.7, 0.0, 0.0],
        [0.02, 0.0, 0.0],
    ] {
        let initial = FlightState::try_new(
            NedPoint::try_new(0.0, 0.0, -100.0).unwrap(),
            NedVector::try_new(velocity[0], velocity[1], velocity[2]).unwrap(),
            UnitQuaternion::IDENTITY,
            BodyVector::zero(),
            trim.pilot_position_m(),
            0.0,
        )
        .unwrap();
        let mut current = TailFlightTickState::try_new(
            &aircraft,
            0,
            initial,
            TailIncidence::neutral(),
            PilotPositionTarget::try_new(&aircraft, trim.pilot_position_m()).unwrap(),
        )
        .unwrap();
        for _ in 0..100 {
            current = advance_tail_flight_tick(&aircraft, current, config, input, &loads).unwrap();
        }
        assert_eq!(current.tick_index(), 100);
    }
}

#[test]
fn bundled_aircraft_prepares_its_nonrectangular_broken_dihedral_surfaces() {
    let definition = playable_aircraft().unwrap();
    assert_eq!(definition.document().model_version, 8);
    let surfaces = definition.surfaces().unwrap();
    let wing = surfaces[0].geometry();
    assert_eq!(wing.sections().len(), 69);
    assert!((wing.projected_span_m() - 20.863).abs() < 1.0e-12);
    let independent_area = wing
        .sections()
        .windows(2)
        .map(|pair| {
            let width =
                pair[1].quarter_chord().components()[1] - pair[0].quarter_chord().components()[1];
            width * (pair[0].chord_m() + pair[1].chord_m()) / 2.0
        })
        .sum::<f64>();
    assert!((wing.projected_area_m2() - independent_area).abs() < 1.0e-12);
    assert!(wing.sections()[0].chord_m() < wing.sections()[34].chord_m());
    assert!(wing.surface_area_m2() > wing.projected_area_m2());
    for surface in surfaces {
        let geometry = surface.geometry();
        let projected = surface
            .proxies()
            .iter()
            .map(|proxy| proxy.projected_area_m2())
            .sum::<f64>();
        assert!((projected - geometry.projected_area_m2()).abs() < 1.0e-10);
        for proxy in surface.proxies() {
            let axis = usize::from(geometry.role() == HybridSurfaceRole::VerticalTail) + 1;
            assert!(geometry.sections().windows(2).any(|pair| {
                proxy.interval_m()[0] >= pair[0].quarter_chord().components()[axis]
                    && proxy.interval_m()[1] <= pair[1].quarter_chord().components()[axis]
            }));
        }
    }
    let fin = surfaces[2].geometry();
    assert_eq!(
        fin.sections()[0].quarter_chord().components(),
        [-3.6, 0.0, -0.45]
    );
    assert_eq!(
        fin.sections()[1].quarter_chord().components(),
        [-3.6, 0.0, 0.25]
    );
    assert!(
        fin.sections()
            .iter()
            .all(|section| section.chord_m() == 0.7142857142857143)
    );
    // The previous arm is reconstructed from the same coefficients and sections;
    // uniform translation changes r x F without changing a stationary strip's force.
    let mut previous_document = definition.document().clone();
    for section in &mut previous_document
        .surfaces
        .iter_mut()
        .find(|surface| surface.role.core_role() == HybridSurfaceRole::VerticalTail)
        .unwrap()
        .sections
    {
        section.quarter_chord_frd_m[0] += 1.8;
    }
    let previous = AircraftDefinition::from_document(previous_document).unwrap();
    let previous_surfaces = previous.surfaces().unwrap();
    let make_load = |surfaces| {
        birdman_game_core::HybridAerodynamicLoad::try_new(
            HybridModel::try_new(definition.polar().unwrap(), surfaces).unwrap(),
            definition.document().trim.air_density_kg_m3,
            birdman_game_core::WindField::uniform(birdman_game_core::NedVector::zero()),
        )
        .unwrap()
    };
    let current_load = make_load(&surfaces);
    let previous_load = make_load(&previous_surfaces);
    for sign in [-1.0, 1.0] {
        for (beta, rudder) in [(sign * 0.02, 0.0), (0.0, sign * 0.02)] {
            let speed = definition.document().trim.airspeed_mps;
            let state = birdman_game_core::FlightState::try_new(
                birdman_game_core::NedPoint::origin(),
                birdman_game_core::NedVector::try_new(
                    speed * libm::cos(beta),
                    speed * libm::sin(beta),
                    0.0,
                )
                .unwrap(),
                birdman_game_core::UnitQuaternion::IDENTITY,
                birdman_game_core::BodyVector::zero(),
                0.0,
                0.0,
            )
            .unwrap();
            let incidence = birdman_game_core::TailIncidence::try_new(0.0, rudder).unwrap();
            let current = current_load
                .evaluate_hybrid(&state, incidence)
                .unwrap()
                .tail_wrenches()[1]
                .unwrap();
            let old = previous_load
                .evaluate_hybrid(&state, incidence)
                .unwrap()
                .tail_wrenches()[1]
                .unwrap();
            let force = current.force_body_newtons().components();
            for (actual, expected) in force.into_iter().zip(old.force_body_newtons().components()) {
                assert!((actual - expected).abs() < 1.0e-12);
            }
            let moment = current.moment_about_datum_newton_meters().components();
            let old_moment = old.moment_about_datum_newton_meters().components();
            for (actual, expected) in (0..3).map(|axis| {
                (
                    moment[axis] - old_moment[axis],
                    [0.0, 1.8 * force[2], -1.8 * force[1]][axis],
                )
            }) {
                assert!((actual - expected).abs() < 1.0e-12);
            }
            assert!(moment[2].abs() > old_moment[2].abs());
            assert!(if beta != 0.0 {
                sign * moment[2] > 0.0
            } else {
                sign * moment[2] < 0.0
            });
        }
    }
    let trim = definition.trim().unwrap();
    assert!(trim.alpha_rad() >= definition.document().trim.alpha_bounds_rad[0]);
    assert!(trim.alpha_rad() <= definition.document().trim.alpha_bounds_rad[1]);
}

#[test]
fn source_roles_and_partitions_determine_canonical_surface_views() {
    let mut document = AircraftDocument::decode_json(PLAYABLE_AIRCRAFT_JSON).unwrap();
    document.surfaces.swap(0, 2);
    let wing = document
        .surfaces
        .iter_mut()
        .find(|surface| surface.role.core_role() == HybridSurfaceRole::MainWing)
        .unwrap();
    wing.strip_fractions = alloc::vec![0.0, 0.37, 0.5, 0.63, 1.0];
    let definition = AircraftDefinition::from_document(document).unwrap();
    let surfaces = definition.surfaces().unwrap();
    assert_eq!(surfaces[0].geometry().role(), HybridSurfaceRole::MainWing);
    assert_eq!(
        surfaces[1].geometry().role(),
        HybridSurfaceRole::HorizontalTail
    );
    assert_eq!(
        surfaces[2].geometry().role(),
        HybridSurfaceRole::VerticalTail
    );
    assert!(surfaces[0].proxies().len() > 4);
}

#[test]
fn invalid_source_is_rejected_before_a_definition_is_published() {
    assert!(matches!(
        AircraftDefinition::decode_json(b"{}"),
        Err(AircraftDefinitionError::Format(
            AircraftFormatError::InvalidJson
        ))
    ));
    let mut document = AircraftDocument::decode_json(PLAYABLE_AIRCRAFT_JSON).unwrap();
    document.structure.wing_flexural_rigidity_nm2 = f64::NAN;
    assert!(matches!(
        AircraftDefinition::from_document(document),
        Err(AircraftDefinitionError::Format(
            AircraftFormatError::Validation(_)
        ))
    ));
}

#[test]
fn an_aircraft_without_a_trim_solution_is_rejected_during_preparation() {
    let mut document = AircraftDocument::decode_json(PLAYABLE_AIRCRAFT_JSON).unwrap();
    document.trim.airspeed_mps = 1.0;
    document.validate().unwrap();
    assert!(matches!(
        AircraftDefinition::from_document(document),
        Err(AircraftDefinitionError::Trim(_))
    ));
}

#[test]
fn registered_trim_balances_the_complete_hybrid_load_at_the_actual_dynamics_boundary() {
    use birdman_game_core::{
        HybridAerodynamicLoad, NedPoint, NedVector, PilotAcceleration, WindField, advance,
    };

    let definition = playable_aircraft().unwrap();
    let surfaces = definition.surfaces().unwrap();
    let model = HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap();
    let conditions = definition.document().trim.core_conditions().unwrap();
    let load = HybridAerodynamicLoad::try_new(
        model,
        conditions.air_density_kg_m3(),
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let trim = definition.trim().unwrap();
    for heading in [0.0, 1.1] {
        // The registered trim is a free-air property of the polar table, so the
        // balance is checked far above the surface, where the ground-effect
        // factor is 1 to within the assertion tolerance.
        let initial = trim
            .initial_state_for_ground_launch(
                NedPoint::try_new(0.0, 0.0, -100_000.0).unwrap(),
                heading,
            )
            .unwrap();
        let next = advance(
            &definition.aircraft(),
            &initial,
            PilotAcceleration::try_new(0.0).unwrap(),
            conditions.gravity(),
            &load,
            0.01,
        )
        .unwrap();
        for (actual, expected) in next
            .datum_velocity_ned()
            .components()
            .into_iter()
            .zip(initial.datum_velocity_ned().components())
        {
            assert!((actual - expected).abs() < 1.0e-11);
        }
        assert!(
            next.angular_velocity_body()
                .components()
                .into_iter()
                .all(|rate| rate.abs() < 1.0e-11)
        );
    }
}

#[test]
fn definition_with_height_levels_prepares_and_reflects_levels() {
    use birdman_game_core::{BodyVector, GroundEffect, HybridModel};

    // Clone the registered aircraft and add one height level whose rows are
    // the free-air rows with lift shifted by a constant offset.
    let mut document = playable_aircraft().unwrap().document().clone();
    let offset = 0.25;
    let level_rows: Vec<_> = document
        .polar
        .rows
        .iter()
        .map(|row| {
            let mut row = *row;
            row.lift += offset;
            row
        })
        .collect();
    document.polar.height_levels.push(
        birdman_game_format::aircraft::AircraftPolarHeightLevelDocument {
            height_ratio: 0.1,
            rows: level_rows,
        },
    );

    // Preparation itself runs the level path (height_levels, polar_with_levels,
    // HybridModel construction and trim) inside from_document.
    let definition = AircraftDefinition::from_document(document).unwrap();

    // (a) The level is exposed with its height ratio.
    let height_levels = definition.height_levels().unwrap();
    assert_eq!(height_levels.len(), 1);
    assert_eq!(height_levels[0].height_ratio(), 0.1);

    // (b) coefficients_at_height reflects the level rows.
    let polar = definition.polar_with_levels(&height_levels).unwrap();
    let free_air = polar.coefficients_at_height(0.0, 1.0).unwrap();
    let at_level = polar.coefficients_at_height(0.0, 0.1).unwrap();
    assert!((at_level.lift() - (free_air.lift() + offset)).abs() < 1.0e-12);
    // Below the lowest level the value clamps to that level.
    let below = polar.coefficients_at_height(0.0, 0.05).unwrap();
    assert!((below.lift() - at_level.lift()).abs() < 1.0e-12);
    // Halfway between the level and free air the offset is halved.
    let midway = polar.coefficients_at_height(0.0, 0.55).unwrap();
    assert!((midway.lift() - (free_air.lift() + 0.5 * offset)).abs() < 1.0e-12);

    // (e) The offset appears in a body-velocity load evaluation at low height
    // and is absent in free air.
    let reference = polar.reference();
    let dynamic_area = 0.5 * 1.225 * 10.0 * 10.0 * reference.area_square_meters();
    let velocity = BodyVector::try_new(10.0, 0.0, 0.0).unwrap();
    let low = GroundEffect::from_height_above_surface(1.0, reference.span_meters()).unwrap();
    let low_force = polar
        .evaluate_body_velocity(velocity, 1.225, low)
        .unwrap()
        .wrench()
        .force_body_newtons()
        .components();
    let free_force = polar
        .evaluate_body_velocity(velocity, 1.225, GroundEffect::FREE_AIR)
        .unwrap()
        .wrench()
        .force_body_newtons()
        .components();
    assert!(((low_force[2] - free_force[2]) + dynamic_area * offset).abs() < 1.0e-6);

    // (c) Trim still succeeds (it solves the free-air operating point).
    definition.trim().unwrap();

    // (d) The hybrid model builds over the level-carrying polar.
    let surfaces = definition.surfaces().unwrap();
    HybridModel::try_new(polar, &surfaces).unwrap();
}
