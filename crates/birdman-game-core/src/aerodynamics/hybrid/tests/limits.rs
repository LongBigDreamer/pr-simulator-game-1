use super::*;

fn evaluate(fixture: &Fixture, velocity: [f64; 3], rate: [f64; 3]) -> HybridEvaluation {
    let surfaces = fixture.surfaces();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces).unwrap(),
        1.2,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    loads
        .evaluate_hybrid(&state(velocity, rate), TailIncidence::neutral())
        .unwrap()
}

fn only(limit: HybridLimit) -> HybridLimits {
    let mut limits = HybridLimits::empty();
    limits.insert(limit);
    limits
}

fn reference(velocity: [f64; 3]) -> ProxyReference {
    let velocity = vector(velocity);
    let speed = velocity.norm().unwrap();
    ProxyReference {
        velocity,
        speed,
        pressure: dynamic_pressure(speed, 1.2).unwrap(),
    }
}

#[test]
fn in_envelope_evaluation_reports_no_limits() {
    let fixture = Fixture::new(4);
    let evaluation = evaluate(&fixture, [10.0, 0.0, 0.5], [0.0; 3]);
    assert_eq!(evaluation.limits(), HybridLimits::empty());
}

#[test]
fn static_alpha_is_reported_with_the_pre_change_wrench() {
    let fixture = Fixture::new(4);
    let evaluation = evaluate(
        &fixture,
        [10.0 * libm::cos(0.5), 0.0, 10.0 * libm::sin(0.5)],
        [0.0; 3],
    );
    // The fin's local span axis is the body down axis, so the same datum
    // alpha also exceeds the fin proxies' local span-angle limit.
    let mut expected = only(HybridLimit::StaticAlpha);
    expected.insert(HybridLimit::LocalSpanAngle(HybridFlowKind::Actual));
    expected.insert(HybridLimit::LocalSpanAngle(HybridFlowKind::Reference));
    assert_eq!(evaluation.limits(), expected);
    // Pinned from the code before limits were recorded; the continuation
    // arithmetic itself is unchanged.
    assert_eq!(
        evaluation.total_wrench().force_body_newtons().components(),
        [32.82432352812466, 0.0, -248.07271022286582]
    );
    assert_eq!(
        evaluation
            .total_wrench()
            .moment_about_datum_newton_meters()
            .components(),
        [2.4660831473624865, 75.85468305915035, 4.932166294724973]
    );
}

#[test]
fn global_beta_is_reported_with_the_pre_change_wrench() {
    let fixture = Fixture::new(4);
    let evaluation = evaluate(&fixture, [10.0, 3.0, 0.0], [0.0; 3]);
    assert!(evaluation.limits().contains(HybridLimit::GlobalBeta));
    assert!(
        evaluation
            .limits()
            .contains(HybridLimit::LocalSpanAngle(HybridFlowKind::Actual))
    );
    assert_eq!(
        evaluation.total_wrench().force_body_newtons().components(),
        [-3.515418778645836, -23.675366723884288, -75.88563086628912]
    );
    assert_eq!(
        evaluation
            .total_wrench()
            .moment_about_datum_newton_meters()
            .components(),
        [6.024434348443083, 15.984986082410488, 68.42582429468091]
    );
}

#[test]
fn pure_span_flow_reports_undefined_reference_and_global_beta() {
    let fixture = Fixture::new(4);
    let evaluation = evaluate(&fixture, [0.0, 10.0, 0.0], [0.0; 3]);
    let mut expected = only(HybridLimit::UndefinedReference);
    expected.insert(HybridLimit::GlobalBeta);
    assert_eq!(evaluation.limits(), expected);
    assert_eq!(
        evaluation.total_wrench().force_body_newtons().components(),
        [0.0, -65.1465, 0.0]
    );
    assert_eq!(
        evaluation
            .total_wrench()
            .moment_about_datum_newton_meters()
            .components(),
        [0.48, 0.0, 157.0850625]
    );
}

#[test]
fn rotation_without_translation_reports_undefined_reference() {
    let fixture = Fixture::new(4);
    let evaluation = evaluate(&fixture, [0.0; 3], [1.0, 0.0, 0.0]);
    assert!(
        evaluation
            .limits()
            .contains(HybridLimit::UndefinedReference)
    );
}

#[test]
fn pitch_rate_reports_local_alpha_differences_with_the_pre_change_wrench() {
    let fixture = Fixture::new(4);
    let evaluation = evaluate(&fixture, [10.0, 0.0, 0.0], [0.0, 2.0, 0.0]);
    assert!(
        evaluation
            .limits()
            .contains(HybridLimit::LocalAlphaDifference)
    );
    assert!(
        evaluation
            .limits()
            .contains(HybridLimit::ControlledAlphaDifference)
    );
    assert_eq!(
        evaluation.total_wrench().force_body_newtons().components(),
        [-4.852306982740369, 0.0, -204.1919206678312]
    );
    assert_eq!(
        evaluation
            .total_wrench()
            .moment_about_datum_newton_meters()
            .components(),
        [9.6, -234.75036794474903, 19.2]
    );
}

#[test]
fn static_polar_evaluation_reports_static_alpha() {
    let fixture = Fixture::new(2);
    let polar = fixture.polar();
    let inside = polar
        .evaluate_body_velocity(vector([10.0, 0.0, 0.5]), 1.2, GroundEffect::FREE_AIR)
        .unwrap();
    assert_eq!(inside.limits(), HybridLimits::empty());
    let outside = polar
        .evaluate_body_velocity(
            vector([10.0 * libm::cos(0.5), 0.0, 10.0 * libm::sin(0.5)]),
            1.2,
            GroundEffect::FREE_AIR,
        )
        .unwrap();
    assert_eq!(outside.limits(), only(HybridLimit::StaticAlpha));
}

#[test]
fn proxy_speed_outside_the_reference_band_reports_local_speed() {
    let fixture = Fixture::new(2);
    let (_, _, _, limits) = proxy_increment(
        fixture.proxies[0][0],
        vector([20.0, 0.0, 0.0]),
        reference([10.0, 0.0, 0.0]),
        1.2,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert!(limits.contains(HybridLimit::LocalSpeed));
    assert!(!limits.contains(HybridLimit::LocalAlphaDifference));
}

#[test]
fn proxy_alpha_difference_reports_local_alpha_difference_only() {
    let fixture = Fixture::new(2);
    let (_, _, _, limits) = proxy_increment(
        fixture.proxies[0][0],
        vector([10.0 * libm::cos(0.5), 0.0, 10.0 * libm::sin(0.5)]),
        reference([10.0, 0.0, 0.0]),
        1.2,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert!(limits.contains(HybridLimit::LocalAlphaDifference));
    assert!(!limits.contains(HybridLimit::ControlledAlphaDifference));
    assert!(!limits.contains(HybridLimit::LocalSpeed));
}

#[test]
fn tail_incidence_offset_reports_controlled_alpha_difference_only() {
    let fixture = Fixture::new(2);
    let tail = TailAerodynamics::try_new(0.00385, 0.7, 0.0).unwrap();
    let (_, _, _, limits) = proxy_increment(
        fixture.proxies[1][0],
        vector([10.0, 0.0, 0.0]),
        reference([10.0, 0.0, 0.0]),
        1.2,
        4.0,
        0.35,
        Some((tail, fixture.geometry(1).aspect_ratio())),
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert!(limits.contains(HybridLimit::ControlledAlphaDifference));
    assert!(!limits.contains(HybridLimit::LocalAlphaDifference));
}

#[test]
fn proxy_span_angles_are_reported_per_flow() {
    let fixture = Fixture::new(2);
    let (_, _, _, actual_limits) = proxy_increment(
        fixture.proxies[0][0],
        vector([10.0, 3.0, 0.0]),
        reference([10.0, 0.0, 0.0]),
        1.2,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert!(actual_limits.contains(HybridLimit::LocalSpanAngle(HybridFlowKind::Actual)));
    assert!(!actual_limits.contains(HybridLimit::LocalSpanAngle(HybridFlowKind::Reference)));
    let (_, _, _, reference_limits) = proxy_increment(
        fixture.proxies[0][0],
        vector([10.0, 0.0, 0.0]),
        reference([10.0, 3.0, 0.0]),
        1.2,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert!(reference_limits.contains(HybridLimit::LocalSpanAngle(HybridFlowKind::Reference)));
    assert!(!reference_limits.contains(HybridLimit::LocalSpanAngle(HybridFlowKind::Actual)));
}

#[test]
fn proxy_nonpositive_forward_flow_is_reported_per_flow() {
    let fixture = Fixture::new(2);
    let (_, _, _, actual_limits) = proxy_increment(
        fixture.proxies[0][0],
        vector([-8.0, 0.0, 6.0]),
        reference([10.0, 0.0, 0.0]),
        1.2,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert_eq!(
        actual_limits,
        only(HybridLimit::LocalForward(HybridFlowKind::Actual))
    );
    let (_, _, _, reference_limits) = proxy_increment(
        fixture.proxies[0][0],
        vector([10.0, 0.0, 0.0]),
        reference([-8.0, 0.0, 6.0]),
        1.2,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert_eq!(
        reference_limits,
        only(HybridLimit::LocalForward(HybridFlowKind::Reference))
    );
}

#[test]
fn proxy_flow_against_a_zero_reference_reports_undefined_reference() {
    let fixture = Fixture::new(2);
    let (_, _, _, limits) = proxy_increment(
        fixture.proxies[0][0],
        vector([3.0, 0.0, 4.0]),
        ProxyReference {
            velocity: BodyVector::zero(),
            speed: 0.0,
            pressure: 0.0,
        },
        1.2,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    assert!(limits.contains(HybridLimit::UndefinedReference));
}
