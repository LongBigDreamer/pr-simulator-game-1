use super::*;
mod envelope;
mod limits;
mod tail_tick;
use crate::{
    BodyPoint, ElementOrientation, ElementReference, NedPoint, PolarAnalysisMethod,
    PolarMomentAxes, StaticPolarCoefficients, StaticPolarMetadata, StaticPolarRow, UniformAir,
    UnitQuaternion,
};
use alloc::vec;
use alloc::vec::Vec;

#[test]
fn reverse_plate_load_uses_midchord_once_and_opposes_normal_motion() {
    let fixture = Fixture::new(2);
    let (increment, _, _, _) = proxy_increment(
        fixture.proxies[0][0],
        vector([-3.0, 0.0, 4.0]),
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
    // A=2, H=5, w=4 => Fn=-48 N. Midchord=(-0.25,-1,0) m.
    assert_eq!(
        increment.force_body_newtons().components(),
        [0.0, 0.0, -48.0]
    );
    assert_eq!(
        increment.moment_about_datum_newton_meters().components(),
        [48.0, -12.0, 0.0]
    );
    let (rotated, _, _, _) = proxy_increment(
        fixture.proxies[1][0],
        vector([3.0, 0.0, 0.0]),
        ProxyReference {
            velocity: BodyVector::zero(),
            speed: 0.0,
            pressure: 0.0,
        },
        1.2,
        4.0,
        core::f64::consts::FRAC_PI_2,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    // Tail A=0.5, quarter=(-3,-0.5,0), rotated midpoint=(-3,-0.5,0.125).
    near(rotated.force_body_newtons().components()[0], -5.4, 1e-13);
    near(
        rotated.moment_about_datum_newton_meters().components()[1],
        -0.675,
        1e-13,
    );
    near(
        rotated.moment_about_datum_newton_meters().components()[2],
        -2.7,
        1e-13,
    );
}

#[test]
fn plate_pressure_uses_representable_dynamic_area_across_opposite_scales() {
    let fixture = Fixture::new(2);
    let zero = StaticPolarCoefficients::try_new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0).unwrap();
    let rows = [
        StaticPolarRow::try_new(-0.1, zero).unwrap(),
        StaticPolarRow::try_new(0.1, zero).unwrap(),
    ];
    for (density, area, component) in [(1e200, 1e200, 1e-200), (1e-200, 1e-200, 1e200)] {
        let polar = StaticPolar::try_new(
            &rows,
            ElementReference::try_new(area, 1.0, 1.0).unwrap(),
            BodyPoint::origin(),
            PolarMomentAxes::BodyFrd,
            fixture.polar().metadata(),
        )
        .unwrap();
        let velocity = vector([0.0, 3.0 * component, component]);
        let (wrench, _, _, _, _) = continuation::global_flow(
            polar,
            velocity,
            velocity.norm().unwrap(),
            component,
            density,
            GroundEffect::FREE_AIR,
        )
        .unwrap();
        // rho*A*H*w=1, evaluated independently of the overflowing/underflowing rho*A.
        near(wrench.force_body_newtons().components()[2], -1.0, 1e-13);
    }
    let (local, _, _, _) = proxy_increment(
        fixture.proxies[0][0],
        vector([0.0, 0.0, 1e-154]),
        ProxyReference {
            velocity: BodyVector::zero(),
            speed: 0.0,
            pressure: 0.0,
        },
        1e308,
        4.0,
        0.0,
        None,
        GroundEffect::FREE_AIR,
    )
    .unwrap();
    near(local.force_body_newtons().components()[2], -2.0, 1e-13);
}

#[test]
fn high_angle_neutral_flow_cancels_local_reference_and_pure_span_has_unique_limit() {
    let fixture = Fixture::new(2);
    let surfaces = fixture.surfaces();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces).unwrap(),
        1.2,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    for velocity in [[-10.0, 0.0, 0.0], [0.0, 0.0, 10.0], [0.0; 3]] {
        let value = loads
            .evaluate_hybrid(&state(velocity, [0.0; 3]), TailIncidence::neutral())
            .unwrap();
        assert_eq!(value.increment, Wrench::zero());
    }
    let limit = loads
        .evaluate_hybrid(&state([0.0, 10.0, 0.0], [0.0; 3]), TailIncidence::neutral())
        .unwrap()
        .total_wrench();
    for alpha in [-2.0, 0.4, 2.5] {
        let epsilon = 1e-7;
        let actual = loads
            .evaluate_hybrid(
                &state(
                    [epsilon * libm::cos(alpha), 10.0, epsilon * libm::sin(alpha)],
                    [0.0; 3],
                ),
                TailIncidence::neutral(),
            )
            .unwrap()
            .total_wrench();
        for (a, b) in actual
            .force_body_newtons()
            .components()
            .into_iter()
            .zip(limit.force_body_newtons().components())
        {
            near(a, b, 1e-4);
        }
        for (a, b) in actual
            .moment_about_datum_newton_meters()
            .components()
            .into_iter()
            .zip(limit.moment_about_datum_newton_meters().components())
        {
            near(a, b, 1e-4);
        }
    }
}

fn point(values: [f64; 3]) -> BodyPoint {
    BodyPoint::try_new(values[0], values[1], values[2]).unwrap()
}

fn vector(values: [f64; 3]) -> BodyVector {
    BodyVector::try_new(values[0], values[1], values[2]).unwrap()
}

fn ned(values: [f64; 3]) -> NedVector {
    NedVector::try_new(values[0], values[1], values[2]).unwrap()
}

fn section(values: [f64; 3], chord: f64) -> HybridSection {
    HybridSection::try_new(point(values), chord).unwrap()
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "actual={actual}, expected={expected}, tolerance={tolerance}"
    );
}

fn frame_x(angle: f64) -> ElementOrientation {
    ElementOrientation::try_new(
        vector([1.0, 0.0, 0.0]),
        vector([0.0, libm::cos(angle), libm::sin(angle)]),
        vector([0.0, -libm::sin(angle), libm::cos(angle)]),
    )
    .unwrap()
}

fn fin_frame() -> ElementOrientation {
    ElementOrientation::try_new(
        vector([1.0, 0.0, 0.0]),
        vector([0.0, 0.0, 1.0]),
        vector([0.0, -1.0, 0.0]),
    )
    .unwrap()
}

fn state(velocity: [f64; 3], rate: [f64; 3]) -> FlightState {
    state_at(NedPoint::origin(), velocity, rate)
}

fn state_at(position: NedPoint, velocity: [f64; 3], rate: [f64; 3]) -> FlightState {
    FlightState::try_new(
        position,
        ned(velocity),
        UnitQuaternion::IDENTITY,
        vector(rate),
        0.0,
        0.0,
    )
    .unwrap()
}

struct Fixture {
    sections: [Vec<HybridSection>; 3],
    proxies: [Vec<HybridProxy>; 3],
    rows: [StaticPolarRow; 3],
}

impl Fixture {
    fn new(wing_strips: usize) -> Self {
        let sections = [
            vec![
                section([0.0, -2.0, 0.0], 1.0),
                section([0.0, 2.0, 0.0], 1.0),
            ],
            vec![
                section([-3.0, -1.0, 0.0], 0.5),
                section([-3.0, 1.0, 0.0], 0.5),
            ],
            vec![
                section([-2.5, 0.0, -0.5], 0.5),
                section([-2.5, 0.0, 0.5], 0.5),
            ],
        ];
        let roles = [
            HybridSurfaceRole::MainWing,
            HybridSurfaceRole::HorizontalTail,
            HybridSurfaceRole::VerticalTail,
        ];
        let intervals = [[-2.0, 2.0], [-1.0, 1.0], [-0.5, 0.5]];
        let proxies = core::array::from_fn(|index| {
            let count = if index == 0 { wing_strips } else { 2 };
            let geometry = HybridSurfaceGeometry::try_new(
                roles[index],
                &sections[index],
                if index == 2 {
                    PlanformSymmetry::Unrestricted
                } else {
                    PlanformSymmetry::MirrorSpan
                },
            )
            .unwrap();
            let anchor = HybridAnchor::try_new(0.4, 0.02).unwrap();
            (0..count)
                .map(|strip| {
                    let station = |edge: usize| {
                        intervals[index][0]
                            + (intervals[index][1] - intervals[index][0]) * edge as f64
                                / count as f64
                    };
                    HybridProxy::try_new(
                        geometry,
                        [station(strip), station(strip + 1)],
                        if index == 2 {
                            fin_frame()
                        } else {
                            ElementOrientation::IDENTITY
                        },
                        anchor,
                    )
                    .unwrap()
                })
                .collect()
        });
        let rows = [-0.15, 0.0, 0.15].map(|alpha| {
            StaticPolarRow::try_new(
                alpha,
                StaticPolarCoefficients::try_new(
                    0.5 + alpha * 2.0,
                    0.01 + alpha * alpha,
                    0.02,
                    0.0,
                    0.01,
                    -0.03,
                    0.02,
                )
                .unwrap(),
            )
            .unwrap()
        });
        Self {
            sections,
            proxies,
            rows,
        }
    }

    fn geometry(&self, index: usize) -> HybridSurfaceGeometry<'_> {
        HybridSurfaceGeometry::try_new(
            [
                HybridSurfaceRole::MainWing,
                HybridSurfaceRole::HorizontalTail,
                HybridSurfaceRole::VerticalTail,
            ][index],
            &self.sections[index],
            if index == 2 {
                PlanformSymmetry::Unrestricted
            } else {
                PlanformSymmetry::MirrorSpan
            },
        )
        .unwrap()
    }

    fn surfaces(&self) -> [HybridSurface<'_>; 3] {
        core::array::from_fn(|index| {
            HybridSurface::try_new(
                self.geometry(index),
                &self.proxies[index],
                test_tail(self.geometry(index)),
            )
            .unwrap()
        })
    }

    fn polar(&self) -> StaticPolar<'_> {
        StaticPolar::try_new(
            &self.rows,
            ElementReference::try_new(4.0, 4.0, 1.0).unwrap(),
            point([0.3, 0.0, 0.1]),
            PolarMomentAxes::BodyFrd,
            StaticPolarMetadata::try_new(
                PolarAnalysisMethod::SoftwareFixture,
                "fictional-hybrid-oracle",
                1,
            )
            .unwrap(),
        )
        .unwrap()
    }
}

#[test]
fn linear_chord_squared_integral_and_area_centroid_are_exact() {
    let sections = [
        section([-2.0, 0.0, 0.0], 1.0),
        section([-4.0, 2.0, 0.0], 3.0),
    ];
    let geometry = HybridSurfaceGeometry::try_new(
        HybridSurfaceRole::HorizontalTail,
        &sections,
        PlanformSymmetry::Unrestricted,
    )
    .unwrap();
    near(geometry.projected_area_m2(), 4.0, 1.0e-14);
    near(geometry.surface_area_m2(), 4.0, 1.0e-14);
    near(geometry.projected_mac_m(), 13.0 / 6.0, 1.0e-14);
    near(geometry.surface_mac_m(), 13.0 / 6.0, 1.0e-14);
    let proxy = HybridProxy::try_new(
        geometry,
        [0.0, 2.0],
        ElementOrientation::IDENTITY,
        HybridAnchor::try_new(0.0, 0.0).unwrap(),
    )
    .unwrap();
    near(proxy.point().components()[1], 7.0 / 6.0, 1.0e-14);
    near(proxy.point().components()[0], -19.0 / 6.0, 1.0e-14);
    assert!(HybridSurface::try_new(geometry, &[proxy], test_tail(geometry)).is_ok());
}

#[test]
fn quarter_chord_centroid_is_the_projected_area_weighted_mean() {
    // Strip areas are 3 and 2 (span 2 each, mean chords 1.5 and 1.0), with
    // quarter-chord midpoints [0.5, -1, 0.25] and [1, 1, 0.5].
    let sections = [
        section([0.0, -2.0, 0.0], 2.0),
        section([1.0, 0.0, 0.5], 1.0),
        section([1.0, 2.0, 0.5], 1.0),
    ];
    let geometry = HybridSurfaceGeometry::try_new(
        HybridSurfaceRole::MainWing,
        &sections,
        PlanformSymmetry::Unrestricted,
    )
    .unwrap();
    let centroid = geometry.quarter_chord_centroid().components();
    near(centroid[0], 0.7, 1.0e-14);
    near(centroid[1], -0.2, 1.0e-14);
    near(centroid[2], 0.35, 1.0e-14);

    // A symmetric dihedral wing keeps its centroid on the centreline, above
    // the datum by the strips' mean quarter-chord rise.
    let sections = [
        section([0.0, -2.0, -0.5], 0.5),
        section([0.0, 0.0, 0.0], 1.5),
        section([0.0, 2.0, -0.5], 0.5),
    ];
    let geometry = HybridSurfaceGeometry::try_new(
        HybridSurfaceRole::MainWing,
        &sections,
        PlanformSymmetry::MirrorSpan,
    )
    .unwrap();
    let centroid = geometry.quarter_chord_centroid().components();
    near(centroid[0], 0.0, 1.0e-14);
    near(centroid[1], 0.0, 1.0e-14);
    near(centroid[2], -0.25, 1.0e-14);
}

#[test]
fn dihedral_uses_surface_weights_and_projected_whole_surface_ar_once() {
    let sections = [
        section([0.0, -2.0, -0.5], 0.5),
        section([0.0, 0.0, 0.0], 1.5),
        section([0.0, 2.0, -0.5], 0.5),
    ];
    let geometry = HybridSurfaceGeometry::try_new(
        HybridSurfaceRole::MainWing,
        &sections,
        PlanformSymmetry::MirrorSpan,
    )
    .unwrap();
    near(geometry.projected_area_m2(), 4.0, 1.0e-14);
    near(geometry.surface_area_m2(), 2.0 * libm::sqrt(4.25), 1.0e-14);
    near(geometry.projected_mac_m(), 13.0 / 12.0, 1.0e-14);
    near(geometry.aspect_ratio(), 4.0, 1.0e-14);
    let dihedral = libm::atan2(0.5, 2.0);
    let anchor = HybridAnchor::try_new(0.1, 0.0).unwrap();
    let proxies = [
        HybridProxy::try_new(geometry, [-2.0, 0.0], frame_x(dihedral), anchor).unwrap(),
        HybridProxy::try_new(geometry, [0.0, 2.0], frame_x(-dihedral), anchor).unwrap(),
    ];
    assert!(HybridSurface::try_new(geometry, &proxies, test_tail(geometry)).is_ok());
    let (sin, cos) = libm::sincos(0.17);
    let rotated_frame = ElementOrientation::try_new(
        vector([cos, sin, 0.0]),
        vector([-sin, cos, 0.0]),
        vector([0.0, 0.0, 1.0]),
    )
    .unwrap();
    assert_eq!(
        HybridProxy::try_new(geometry, [-2.0, 0.0], rotated_frame, anchor)
            .unwrap()
            .orientation(),
        rotated_frame
    );
}

#[test]
fn zero_chord_tips_are_valid_but_zero_area_and_negative_chord_are_rejected() {
    let sections = [
        section([0.0, -2.0, 0.0], 0.0),
        section([0.0, 0.0, 0.0], 1.0),
        section([0.0, 2.0, 0.0], 0.0),
    ];
    let geometry = HybridSurfaceGeometry::try_new(
        HybridSurfaceRole::MainWing,
        &sections,
        PlanformSymmetry::MirrorSpan,
    )
    .unwrap();
    near(geometry.projected_area_m2(), 2.0, 1.0e-14);
    near(geometry.projected_mac_m(), 2.0 / 3.0, 1.0e-14);
    let zero = [sections[0], section([0.0, 0.0, 0.0], 0.0)];
    assert_eq!(
        HybridSurfaceGeometry::try_new(
            HybridSurfaceRole::MainWing,
            &zero,
            PlanformSymmetry::Unrestricted
        )
        .unwrap_err()
        .cause(),
        AeroError::InvalidHybridGeometry
    );
    assert_eq!(
        HybridSection::try_new(BodyPoint::origin(), -1.0),
        Err(AeroError::InvalidHybridGeometry)
    );
}

#[test]
fn finite_wing_slope_preserves_tiny_positive_ar_and_both_algebra_branches() {
    for (span, chord) in [
        (1.0e-160, 1.0e153),
        (1.0, 0.5000000000000001),
        (1.0, 0.5),
        (1.0, 0.4999999999999999),
        (100.0, 1.0e-100),
    ] {
        let sections = [
            section([0.0, 0.0, 0.0], chord),
            section([0.0, span, 0.0], chord),
        ];
        let geometry = HybridSurfaceGeometry::try_new(
            HybridSurfaceRole::MainWing,
            &sections,
            PlanformSymmetry::Unrestricted,
        )
        .unwrap();
        let ratio = geometry.aspect_ratio();
        let expected = if ratio < 1.0 {
            core::f64::consts::PI * ratio / (1.0 + ratio / 2.0)
        } else {
            core::f64::consts::TAU / (1.0 + 2.0 / ratio)
        };
        assert!(geometry.lift_slope_per_rad() > 0.0);
        near(geometry.lift_slope_per_rad(), expected, 1.0e-14 * expected);
    }
}

#[test]
fn proxy_coverage_symmetry_and_cross_geometry_identity_are_validated() {
    let fixture = Fixture::new(4);
    let geometry = fixture.geometry(0);
    for invalid in [&fixture.proxies[0][1..], &fixture.proxies[0][..3]] {
        assert_eq!(
            HybridSurface::try_new(geometry, invalid, test_tail(geometry))
                .unwrap_err()
                .cause(),
            AeroError::InvalidHybridProxySet
        );
    }
    let mut duplicated = fixture.proxies[0].clone();
    duplicated[1] = duplicated[0];
    let error = HybridSurface::try_new(geometry, &duplicated, test_tail(geometry)).unwrap_err();
    assert_eq!(
        error.site(),
        HybridSite::Proxy {
            surface: HybridSurfaceRole::MainWing,
            index: 1
        }
    );
    let mut asymmetric = fixture.proxies[0].clone();
    asymmetric[0] = HybridProxy::try_new(
        geometry,
        asymmetric[0].interval_m(),
        ElementOrientation::IDENTITY,
        HybridAnchor::try_new(0.5, 0.02).unwrap(),
    )
    .unwrap();
    assert_eq!(
        HybridSurface::try_new(geometry, &asymmetric, test_tail(geometry))
            .unwrap_err()
            .cause(),
        AeroError::InvalidHybridProxySet
    );
    assert_eq!(
        HybridSurface::try_new(geometry, &fixture.proxies[1], test_tail(geometry))
            .unwrap_err()
            .cause(),
        AeroError::InvalidHybridProxySet
    );
}

#[test]
fn neutral_increments_match_static_at_current_knots_interiors_and_tiny_speeds() {
    let fixture = Fixture::new(8);
    let surfaces = fixture.surfaces();
    let model = HybridModel::try_new(fixture.polar(), &surfaces).unwrap();
    let load =
        HybridAerodynamicLoad::try_new(model, 1.2, WindField::uniform(NedVector::zero())).unwrap();
    for alpha in [-0.15, -0.07, 0.0, 0.09, 0.15] {
        for speed in [1.0e-150, 1.0e-10, 7.0, 40.0] {
            let state = state(
                [speed * libm::cos(alpha), 0.0, speed * libm::sin(alpha)],
                [0.0; 3],
            );
            let result = load
                .evaluate_hybrid(&state, TailIncidence::neutral())
                .unwrap();
            let expected = fixture
                .polar()
                .evaluate_body_velocity(
                    vector(state.datum_velocity_ned().components()),
                    1.2,
                    fixture
                        .polar()
                        .ground_effect_at(&state, surfaces[0].geometry().quarter_chord_centroid())
                        .unwrap(),
                )
                .unwrap()
                .wrench();
            let scale = 0.6 * speed * speed * 4.0;
            for value in result
                .increment()
                .force_body_newtons()
                .components()
                .into_iter()
                .chain(
                    result
                        .increment()
                        .moment_about_datum_newton_meters()
                        .components(),
                )
            {
                near(value, 0.0, 2.0e-12 * scale);
            }
            for (actual, target) in result
                .total_wrench()
                .force_body_newtons()
                .components()
                .into_iter()
                .chain(
                    result
                        .total_wrench()
                        .moment_about_datum_newton_meters()
                        .components(),
                )
                .zip(
                    expected
                        .force_body_newtons()
                        .components()
                        .into_iter()
                        .chain(expected.moment_about_datum_newton_meters().components()),
                )
            {
                near(actual, target, 2.0e-12 * scale);
            }
            assert!(result.static_wrench().force_body_newtons().components()[2] < 0.0);
        }
    }
}

#[test]
fn finite_tail_values_and_missing_tail_adapter_are_explicit() {
    assert!(TailIncidence::try_new(0.3, -0.4).is_ok());
    assert_eq!(
        TailIncidence::try_new(f64::NAN, 0.0).unwrap_err().cause(),
        AeroError::NonFinite
    );
    let fixture = Fixture::new(2);
    let surfaces = fixture.surfaces();
    let model = HybridModel::try_new(fixture.polar(), &surfaces[..1]).unwrap();
    let load =
        HybridAerodynamicLoad::try_new(model, 1.2, WindField::uniform(NedVector::zero())).unwrap();
    assert_eq!(
        load.evaluate_hybrid(
            &state([10.0, 0.0, 0.0], [0.0; 3]),
            TailIncidence::try_new(0.1, 0.0).unwrap()
        )
        .unwrap_err()
        .cause(),
        AeroError::UnsupportedControl
    );
}

fn isolated_increment(
    fixture: &Fixture,
    index: usize,
    velocity: [f64; 3],
    rate: [f64; 3],
    incidence: TailIncidence,
) -> Wrench {
    let surfaces = fixture.surfaces();
    let model = HybridModel::try_new(fixture.polar(), &surfaces[index..=index]).unwrap();
    HybridAerodynamicLoad::try_new(model, 1.2, WindField::uniform(NedVector::zero()))
        .unwrap()
        .evaluate_hybrid(
            &state_at(NedPoint::try_new(0.0, 0.0, -0.5).unwrap(), velocity, rate),
            incidence,
        )
        .unwrap()
        .increment()
}

#[test]
fn tail_actual_loads_at_uniform_reference_are_distinct_from_zero_increment() {
    let fixture = Fixture::new(4);
    let surfaces = fixture.surfaces();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces).unwrap(),
        1.2,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let evaluation = loads
        .evaluate_hybrid(
            &state_at(
                NedPoint::try_new(0.0, 0.0, -0.5).unwrap(),
                [10.0, 0.0, 0.0],
                [0.0; 3],
            ),
            TailIncidence::neutral(),
        )
        .unwrap();
    assert_eq!(evaluation.increment(), Wrench::zero());
    let [horizontal, vertical] = evaluation.tail_wrenches().map(Option::unwrap);
    // Datum height 0.5 m: horizontal strips sit 0.5 m over span 2 m; the fin
    // strips sit 0.75 m and 0.25 m over span 1 m and average.
    let horizontal_ground = GroundEffect::from_height_above_surface(0.5, 2.0)
        .unwrap()
        .factor();
    let vertical_ground = 0.5
        * (GroundEffect::from_height_above_surface(0.75, 1.0)
            .unwrap()
            .factor()
            + GroundEffect::from_height_above_surface(0.25, 1.0)
                .unwrap()
                .factor());
    let horizontal_cl = 0.4 - (4.0 * core::f64::consts::PI / 3.0) * 0.02;
    let horizontal_cd = 0.00385
        + horizontal_ground * horizontal_cl * horizontal_cl / (core::f64::consts::PI * 4.0 * 0.7);
    let vertical_cl = 0.4 - core::f64::consts::PI * 0.02;
    let vertical_cd =
        0.00385 + vertical_ground * vertical_cl * vertical_cl / (core::f64::consts::PI * 2.0 * 0.7);
    near(
        horizontal.force_body_newtons().components()[0],
        -60.0 * horizontal_cd,
        1.0e-12,
    );
    near(
        horizontal.force_body_newtons().components()[2],
        -60.0 * horizontal_cl,
        1.0e-12,
    );
    near(
        horizontal.moment_about_datum_newton_meters().components()[1],
        -180.0 * horizontal_cl,
        1.0e-12,
    );
    near(
        vertical.force_body_newtons().components()[0],
        -30.0 * vertical_cd,
        1.0e-12,
    );
    near(
        vertical.force_body_newtons().components()[1],
        30.0 * vertical_cl,
        1.0e-12,
    );
    near(
        vertical.moment_about_datum_newton_meters().components()[2],
        -75.0 * vertical_cl,
        1.0e-12,
    );
}

#[test]
fn tail_drag_survives_opposite_lift_and_uniform_strip_splitting() {
    let fixture = Fixture::new(4);
    let geometry = fixture.geometry(1);
    let coefficients = test_tail(geometry).unwrap();
    let two = &fixture.proxies[1];
    let one = HybridProxy::try_new(
        geometry,
        [-1.0, 1.0],
        ElementOrientation::IDENTITY,
        two[0].anchor(),
    )
    .unwrap();
    let slope = geometry.lift_slope_per_rad();
    let zero_lift = one.anchor().geometric_alpha_rad() - one.anchor().lift_coefficient() / slope;
    let evaluate = |proxy, alpha| {
        tail_proxy_wrench(
            proxy,
            vector([10.0, 0.0, 0.0]),
            10.0,
            alpha,
            1.2,
            slope,
            (coefficients, geometry.aspect_ratio()),
            GroundEffect::FREE_AIR,
        )
        .unwrap()
        .0
    };
    let positive = evaluate(one, zero_lift + 0.03);
    let negative = evaluate(one, zero_lift - 0.03);
    let plus = positive.force_body_newtons().components();
    let minus = negative.force_body_newtons().components();
    near(plus[2], -minus[2], 1.0e-12);
    near(plus[0], minus[0], 1.0e-12);
    assert!(plus[0] < 0.0);
    let parts = [
        evaluate(two[0], zero_lift + 0.03),
        evaluate(two[1], zero_lift + 0.03),
    ];
    for axis in 0..3 {
        near(
            positive.force_body_newtons().components()[axis],
            parts[0].force_body_newtons().components()[axis]
                + parts[1].force_body_newtons().components()[axis],
            1.0e-12,
        );
        near(
            positive.moment_about_datum_newton_meters().components()[axis],
            parts[0].moment_about_datum_newton_meters().components()[axis]
                + parts[1].moment_about_datum_newton_meters().components()[axis],
            1.0e-12,
        );
    }
    // Roll gives the two strips opposite local angles while their mean CL is zero.
    let anchor = HybridAnchor::try_new(0.0, 0.0).unwrap();
    let opposed = [[-1.0, 0.0], [0.0, 1.0]].map(|interval| {
        HybridProxy::try_new(geometry, interval, ElementOrientation::IDENTITY, anchor).unwrap()
    });
    let surfaces = [HybridSurface::try_new(geometry, &opposed, Some(coefficients)).unwrap()];
    let load = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces).unwrap(),
        1.2,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let actual = load
        .evaluate_hybrid(
            &state_at(
                NedPoint::try_new(0.0, 0.0, -0.125).unwrap(),
                [10.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
            ),
            TailIncidence::neutral(),
        )
        .unwrap()
        .tail_wrenches()[0]
        .unwrap()
        .force_body_newtons()
        .components();
    let speed = libm::sqrt(100.25);
    let angle = libm::atan2(0.5, 10.0);
    let cl = slope * angle;
    // Both strips sit 0.125 m above the surface over span 2 m: factor 1/2.
    let ground = GroundEffect::from_height_above_surface(0.125, 2.0).unwrap();
    assert_eq!(ground.factor(), 0.5);
    let induced =
        ground.factor() * cl * cl / (core::f64::consts::PI * geometry.aspect_ratio() * 0.7);
    let pressure_area = 0.5 * 1.2 * speed * speed * geometry.projected_area_m2();
    let without_induced = pressure_area * (cl * libm::sin(angle) - 0.00385 * libm::cos(angle));
    let expected = without_induced - pressure_area * induced * libm::cos(angle);
    near(actual[0], expected, 1.0e-12);
    near(actual[2], 0.0, 1.0e-12);
    assert!(actual[0] < without_induced);
}

#[test]
fn slope_has_explicit_analytic_values_and_asymptotic_limits() {
    for (span, chord, expected) in [
        (2.0, 1.0, core::f64::consts::PI),
        (4.0, 1.0, 4.0 * core::f64::consts::PI / 3.0),
        (1.0e100, 1.0, core::f64::consts::TAU),
        (1.0e-160, 1.0e153, core::f64::consts::PI * 1.0e-313),
    ] {
        let sections = [
            section([0.0, 0.0, 0.0], chord),
            section([0.0, span, 0.0], chord),
        ];
        let geometry = HybridSurfaceGeometry::try_new(
            HybridSurfaceRole::MainWing,
            &sections,
            PlanformSymmetry::Unrestricted,
        )
        .unwrap();
        near(
            geometry.lift_slope_per_rad(),
            expected,
            5.0e-15 * expected + f64::from_bits(4),
        );
    }
}

#[test]
fn two_axis_manual_intent_and_feedback_reach_hybrid_tail_arm_moments() {
    let fixture = Fixture::new(2);
    let profile = crate::tail_control::test_profile(0.2, 0.2);
    for sign in [-1.0, 1.0] {
        let limits = [crate::TailActuatorLimits::try_new([-0.2, 0.2], 1.0).unwrap(); 2];
        let manual = crate::tail_control::test_control(
            TailIncidence::neutral(),
            profile,
            crate::ControlMode::Manual,
            crate::TailPilotIntent::try_new(sign * 0.25, sign * 0.25).unwrap(),
            crate::TailRateTarget::try_new(0.0, 0.0).unwrap(),
            BodyVector::zero(),
            1.0,
            limits,
        )
        .unwrap()
        .incidence();
        let elevator = isolated_increment(
            &fixture,
            1,
            [10.0, 0.0, 0.0],
            [0.0; 3],
            TailIncidence::try_new(manual.elevator_rad(), 0.0).unwrap(),
        );
        let rudder = isolated_increment(
            &fixture,
            2,
            [10.0, 0.0, 0.0],
            [0.0; 3],
            TailIncidence::try_new(0.0, manual.rudder_rad()).unwrap(),
        );
        near(
            elevator.force_body_newtons().components()[2],
            sign * 60.0 * (4.0 * core::f64::consts::PI / 3.0) * 0.05,
            1.0e-12,
        );
        near(
            elevator.moment_about_datum_newton_meters().components()[1],
            sign * 3.0 * 60.0 * (4.0 * core::f64::consts::PI / 3.0) * 0.05,
            1.0e-12,
        );
        near(
            rudder.force_body_newtons().components()[1],
            -sign * 60.0 * 0.5 * core::f64::consts::PI * 0.05,
            1.0e-12,
        );
        near(
            rudder.moment_about_datum_newton_meters().components()[2],
            sign * 2.5 * 60.0 * 0.5 * core::f64::consts::PI * 0.05,
            1.0e-12,
        );
        let feedback = crate::tail_control::test_control(
            TailIncidence::neutral(),
            profile,
            crate::ControlMode::Automatic,
            crate::TailPilotIntent::try_new(0.0, 0.0).unwrap(),
            crate::TailRateTarget::try_new(0.0, 0.0).unwrap(),
            vector([0.0, sign * 0.1, sign * 0.1]),
            1.0,
            limits,
        )
        .unwrap()
        .incidence();
        let pitch = isolated_increment(
            &fixture,
            1,
            [10.0, 0.0, 0.0],
            [0.0; 3],
            TailIncidence::try_new(feedback.elevator_rad(), 0.0).unwrap(),
        );
        let yaw = isolated_increment(
            &fixture,
            2,
            [10.0, 0.0, 0.0],
            [0.0; 3],
            TailIncidence::try_new(0.0, feedback.rudder_rad()).unwrap(),
        );
        assert!(sign * pitch.moment_about_datum_newton_meters().components()[1] < 0.0);
        assert!(sign * yaw.moment_about_datum_newton_meters().components()[2] < 0.0);
    }
}

#[test]
fn midpoint_roll_derivative_has_finite_strip_oracle_and_quadrature_convergence() {
    let mut previous_error = f64::INFINITY;
    for count in [2, 4, 8, 16, 32] {
        let fixture = Fixture::new(count);
        let slope = 4.0 * core::f64::consts::PI / 3.0;
        let finite_strip = -slope / 6.0 * (1.0 - 1.0 / (count * count) as f64);
        let mut previous_width_error = f64::INFINITY;
        let mut observed = 0.0;
        for width in [0.002, 0.001, 0.0005] {
            let rate = width * 2.0 * 10.0 / 4.0;
            let positive = isolated_increment(
                &fixture,
                0,
                [10.0, 0.0, 0.0],
                [rate, 0.0, 0.0],
                TailIncidence::neutral(),
            )
            .moment_about_datum_newton_meters()
            .components()[0];
            let negative = isolated_increment(
                &fixture,
                0,
                [10.0, 0.0, 0.0],
                [-rate, 0.0, 0.0],
                TailIncidence::neutral(),
            )
            .moment_about_datum_newton_meters()
            .components()[0];
            observed = (positive - negative) / (2.0 * width * 60.0 * 4.0 * 4.0);
            let error = (observed - finite_strip).abs();
            assert!(error < previous_width_error);
            previous_width_error = error;
        }
        near(observed, finite_strip, 2.0e-7);
        let continuous_error = (observed + slope / 6.0).abs();
        assert!(continuous_error < previous_error);
        previous_error = continuous_error;
    }
}

#[test]
fn tail_pitch_and_fin_yaw_damping_converge_to_independent_small_disturbance_oracles() {
    let fixture = Fixture::new(4);
    let tail_slope = 4.0 * core::f64::consts::PI / 3.0;
    let fin_slope = core::f64::consts::PI;
    // Datum height 0.5 m (isolated_increment): tail strips share one factor;
    // fin strips sit 0.75 m and 0.25 m over span 1 m and average.
    let tail_ground = GroundEffect::from_height_above_surface(0.5, 2.0)
        .unwrap()
        .factor();
    let fin_ground = 0.5
        * (GroundEffect::from_height_above_surface(0.75, 1.0)
            .unwrap()
            .factor()
            + GroundEffect::from_height_above_surface(0.25, 1.0)
                .unwrap()
                .factor());
    for (surface, component, slope, aspect_ratio, lever, area, rate_scale, normalization, ground) in [
        (
            1,
            1,
            tail_slope,
            4.0,
            3.0,
            1.0,
            20.0,
            60.0 * 4.0,
            tail_ground,
        ),
        (
            2,
            2,
            fin_slope,
            2.0,
            2.5,
            0.5,
            5.0,
            60.0 * 4.0 * 4.0,
            fin_ground,
        ),
    ] {
        for width in [0.002, 0.001, 0.0005] {
            let mut positive_rate = [0.0; 3];
            positive_rate[component] = width * rate_scale;
            let mut negative_rate = [0.0; 3];
            negative_rate[component] = -width * rate_scale;
            let positive = isolated_increment(
                &fixture,
                surface,
                [10.0, 0.0, 0.0],
                positive_rate,
                TailIncidence::neutral(),
            )
            .moment_about_datum_newton_meters()
            .components()[component];
            let negative = isolated_increment(
                &fixture,
                surface,
                [10.0, 0.0, 0.0],
                negative_rate,
                TailIncidence::neutral(),
            )
            .moment_about_datum_newton_meters()
            .components()[component];
            assert!(positive < 0.0 && negative > 0.0);
            let observed = (positive - negative) / (2.0 * width * normalization);
            let ratio = lever * rate_scale * width / 10.0;
            let angle = libm::atan(ratio);
            let cl0 = 0.4 - slope * 0.02;
            let induced = ground / (core::f64::consts::PI * aspect_ratio * 0.7);
            let cd0 = 0.00385 + induced * cl0 * cl0;
            let force_term = slope * angle * libm::cos(angle)
                + (cd0 + induced * slope * slope * angle * angle) * libm::sin(angle);
            let expected =
                -lever * 60.0 * area * (1.0 + ratio * ratio) * force_term / (width * normalization);
            near(observed, expected, 1.0e-10);
        }
    }
}

#[test]
fn fin_beta_restoration_and_physical_tail_incidence_have_independent_signs() {
    let fixture = Fixture::new(4);
    for width in [0.1, 0.05, 0.025] {
        let positive = isolated_increment(
            &fixture,
            2,
            [10.0 * libm::cos(width), 10.0 * libm::sin(width), 0.0],
            [0.0; 3],
            TailIncidence::neutral(),
        );
        let negative = isolated_increment(
            &fixture,
            2,
            [10.0 * libm::cos(width), -10.0 * libm::sin(width), 0.0],
            [0.0; 3],
            TailIncidence::neutral(),
        );
        let side = positive.force_body_newtons().components()[1];
        let yaw = positive.moment_about_datum_newton_meters().components()[2];
        assert!(side < 0.0 && yaw > 0.0);
        let slope = core::f64::consts::PI;
        let fin_ground = 0.5
            * (GroundEffect::from_height_above_surface(0.75, 1.0)
                .unwrap()
                .factor()
                + GroundEffect::from_height_above_surface(0.25, 1.0)
                    .unwrap()
                    .factor());
        let induced = fin_ground / (core::f64::consts::PI * 2.0 * 0.7);
        let cl0 = 0.4 - slope * 0.02;
        let mean_drag = 0.00385 + induced * (cl0 * cl0 + slope * slope * width * width);
        let expected_side =
            -(slope * libm::cos(width) + mean_drag * libm::sin(width) / width) / 8.0;
        near(
            (side - negative.force_body_newtons().components()[1]) / (2.0 * width * 60.0 * 4.0),
            expected_side,
            2.0e-12,
        );
        near(
            (yaw - negative.moment_about_datum_newton_meters().components()[2])
                / (2.0 * width * 60.0 * 4.0 * 4.0),
            -expected_side * 2.5 / 4.0,
            2.0e-12,
        );
    }
    let elevator = isolated_increment(
        &fixture,
        1,
        [10.0, 0.0, 0.0],
        [0.0; 3],
        TailIncidence::try_new(0.05, 0.0).unwrap(),
    );
    near(
        elevator.force_body_newtons().components()[2],
        -60.0 * 1.0 * (4.0 * core::f64::consts::PI / 3.0) * 0.05,
        1.0e-12,
    );
    near(
        elevator.moment_about_datum_newton_meters().components()[1],
        -3.0 * 60.0 * (4.0 * core::f64::consts::PI / 3.0) * 0.05,
        1.0e-12,
    );
    let rudder = isolated_increment(
        &fixture,
        2,
        [10.0, 0.0, 0.0],
        [0.0; 3],
        TailIncidence::try_new(0.0, 0.05).unwrap(),
    );
    near(
        rudder.force_body_newtons().components()[1],
        60.0 * 0.5 * core::f64::consts::PI * 0.05,
        1.0e-12,
    );
    near(
        rudder.moment_about_datum_newton_meters().components()[2],
        -2.5 * 60.0 * 0.5 * core::f64::consts::PI * 0.05,
        1.0e-12,
    );
}

#[test]
fn a_one_wing_grid_gust_matches_analytic_fixed_normal_force_and_roll() {
    let fixture = Fixture::new(2);
    let surfaces = fixture.surfaces();
    let samples: [NedVector; 12] = core::array::from_fn(|index| {
        ned([0.0, 0.0, if (index / 2) % 3 == 2 { -0.4 } else { 0.0 }])
    });
    let wind = WindField::grid(
        NedPoint::try_new(-1.0, -2.0, -1.0).unwrap(),
        ned([2.0, 2.0, 2.0]),
        [2, 3, 2],
        &samples,
    )
    .unwrap();
    let load = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces[..1]).unwrap(),
        1.2,
        wind,
    )
    .unwrap();
    let result = load
        .evaluate_hybrid(&state([10.0, 0.0, 0.0], [0.0; 3]), TailIncidence::neutral())
        .unwrap()
        .increment();
    let slope = 4.0 * core::f64::consts::PI / 3.0;
    let reference_lift = 0.4 - slope * 0.02;
    let actual_lift = 0.4 + slope * (libm::atan2(0.2, 10.0) - 0.02);
    let expected = -2.0 * (0.6 * 100.04 * actual_lift - 60.0 * reference_lift);
    near(
        result.force_body_newtons().components()[2],
        expected,
        1.0e-12,
    );
    near(
        result.moment_about_datum_newton_meters().components()[0],
        expected,
        1.0e-12,
    );
    assert!(expected < 0.0);
    assert_eq!(result.force_body_newtons().components()[0], 0.0);
    assert_eq!(result.force_body_newtons().components()[1], 0.0);
}

#[test]
fn tip_up_dihedral_restores_beta_and_symmetric_upflow_cancels_roll() {
    let fixture = Fixture::new(2);
    let sections = [
        section([-1.0, -2.0, -0.5], 1.0),
        section([-1.0, 0.0, 0.0], 1.0),
        section([-1.0, 2.0, -0.5], 1.0),
    ];
    let geometry = HybridSurfaceGeometry::try_new(
        HybridSurfaceRole::MainWing,
        &sections,
        PlanformSymmetry::MirrorSpan,
    )
    .unwrap();
    let angle = libm::atan2(0.5, 2.0);
    let anchor = HybridAnchor::try_new(0.0, 0.0).unwrap();
    let proxies = [
        HybridProxy::try_new(geometry, [-2.0, 0.0], frame_x(angle), anchor).unwrap(),
        HybridProxy::try_new(geometry, [0.0, 2.0], frame_x(-angle), anchor).unwrap(),
    ];
    let surfaces = [HybridSurface::try_new(geometry, &proxies, test_tail(geometry)).unwrap()];
    let model = HybridModel::try_new(fixture.polar(), &surfaces).unwrap();
    let load =
        HybridAerodynamicLoad::try_new(model, 1.2, WindField::uniform(NedVector::zero())).unwrap();
    let beta = 0.05;
    let result = load
        .evaluate_hybrid(
            &state(
                [10.0 * libm::cos(beta), 10.0 * libm::sin(beta), 0.0],
                [0.0; 3],
            ),
            TailIncidence::neutral(),
        )
        .unwrap()
        .increment();
    assert!(result.moment_about_datum_newton_meters().components()[0] < 0.0);
    let symmetric = WindField::linear_gradient(
        NedPoint::origin(),
        NedVector::zero(),
        [[0.0; 3], [0.0; 3], [0.1, 0.0, 0.0]],
    )
    .unwrap();
    let load = HybridAerodynamicLoad::try_new(model, 1.2, symmetric).unwrap();
    let result = load
        .evaluate_hybrid(&state([10.0, 0.0, 0.0], [0.0; 3]), TailIncidence::neutral())
        .unwrap()
        .increment();
    assert!(result.force_body_newtons().components()[2] < 0.0);
    near(
        result.moment_about_datum_newton_meters().components()[0],
        0.0,
        1.0e-12,
    );
}

#[test]
fn galilean_translation_preserves_all_static_and_incremental_body_loads() {
    let fixture = Fixture::new(8);
    let surfaces = fixture.surfaces();
    let model = HybridModel::try_new(fixture.polar(), &surfaces).unwrap();
    let attitude = UnitQuaternion::try_new(libm::cos(0.2), 0.0, 0.0, libm::sin(0.2)).unwrap();
    let first_wind = ned([2.0, -1.0, 0.5]);
    let translation = ned([-3.0, 4.0, 1.0]);
    let first_ground = attitude
        .body_to_ned(vector([10.0, 0.3, 0.2]))
        .unwrap()
        .plus(first_wind)
        .unwrap();
    let second_ground = first_ground.plus(translation).unwrap();
    let first = FlightState::try_new(
        NedPoint::origin(),
        first_ground,
        attitude,
        vector([0.01, -0.02, 0.015]),
        0.0,
        0.0,
    )
    .unwrap();
    let second = FlightState::try_new(
        NedPoint::origin(),
        second_ground,
        attitude,
        first.angular_velocity_body(),
        0.0,
        0.0,
    )
    .unwrap();
    let incidence = TailIncidence::try_new(0.02, -0.03).unwrap();
    let first_load = HybridAerodynamicLoad::try_new(model, 1.2, WindField::uniform(first_wind))
        .unwrap()
        .evaluate_hybrid(&first, incidence)
        .unwrap();
    let second_load = HybridAerodynamicLoad::try_new(
        model,
        1.2,
        WindField::uniform(first_wind.plus(translation).unwrap()),
    )
    .unwrap()
    .evaluate_hybrid(&second, incidence)
    .unwrap();
    for (first, second) in [
        (first_load.static_wrench(), second_load.static_wrench()),
        (first_load.increment(), second_load.increment()),
        (first_load.total_wrench(), second_load.total_wrench()),
    ] {
        for (actual, expected) in first
            .force_body_newtons()
            .components()
            .into_iter()
            .chain(first.moment_about_datum_newton_meters().components())
            .zip(
                second
                    .force_body_newtons()
                    .components()
                    .into_iter()
                    .chain(second.moment_about_datum_newton_meters().components()),
            )
        {
            near(actual, expected, 2.0e-12);
        }
    }
}

#[test]
fn zero_datum_requires_all_actual_proxy_velocities_and_wind_samples_to_succeed() {
    let fixture = Fixture::new(4);
    let surfaces = fixture.surfaces();
    let model = HybridModel::try_new(fixture.polar(), &surfaces).unwrap();
    let load =
        HybridAerodynamicLoad::try_new(model, 1.2, WindField::uniform(NedVector::zero())).unwrap();
    assert_eq!(
        load.evaluate_hybrid(
            &state([0.0; 3], [0.0; 3]),
            TailIncidence::try_new(0.1, -0.1).unwrap()
        )
        .unwrap()
        .total_wrench(),
        Wrench::zero()
    );
    let rotation = load
        .evaluate_hybrid(&state([0.0; 3], [0.01, 0.0, 0.0]), TailIncidence::neutral())
        .unwrap();
    assert_ne!(rotation.total_wrench(), Wrench::zero());
    let gradient = WindField::linear_gradient(
        NedPoint::origin(),
        NedVector::zero(),
        [[0.0; 3], [0.0; 3], [0.0, 0.1, 0.0]],
    )
    .unwrap();
    assert!(
        HybridAerodynamicLoad::try_new(model, 1.2, gradient)
            .unwrap()
            .evaluate_hybrid(&state([0.0; 3], [0.0; 3]), TailIncidence::neutral())
            .is_ok()
    );
    let samples = [NedVector::zero(); 8];
    let grid = WindField::grid(
        NedPoint::try_new(-1.0, -2.0, -1.0).unwrap(),
        ned([2.0, 4.0, 2.0]),
        [2, 2, 2],
        &samples,
    )
    .unwrap();
    let load = HybridAerodynamicLoad::try_new(model, 1.2, grid).unwrap();
    let error = load
        .evaluate_hybrid(&state([0.0; 3], [0.01, 0.0, 0.0]), TailIncidence::neutral())
        .unwrap_err();
    assert_eq!(
        error.cause(),
        AeroError::Wind(crate::WindError::OutsideGrid)
    );
    assert_eq!(
        error.site(),
        HybridSite::Proxy {
            surface: HybridSurfaceRole::HorizontalTail,
            index: 0
        }
    );
}

fn test_tail(geometry: HybridSurfaceGeometry<'_>) -> Option<TailAerodynamics> {
    (geometry.role() != HybridSurfaceRole::MainWing)
        .then(|| TailAerodynamics::try_new(0.00385, 0.7, 0.0).unwrap())
}

#[test]
fn drag_breakdown_matches_the_static_table_at_uniform_flow() {
    let fixture = Fixture::new(2);
    let surfaces = fixture.surfaces();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces).unwrap(),
        1.2,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let velocity = [10.0, 0.0, 1.0];
    let flight_state = state(velocity, [0.0; 3]);
    let evaluation = loads
        .evaluate_hybrid(&flight_state, TailIncidence::neutral())
        .unwrap();
    let polar = fixture
        .polar()
        .evaluate_body_velocity(
            vector(velocity),
            1.2,
            fixture
                .polar()
                .ground_effect_at(
                    &flight_state,
                    surfaces[0].geometry().quarter_chord_centroid(),
                )
                .unwrap(),
        )
        .unwrap();
    let pressure_area =
        polar.flow().dynamic_pressure_pascal() * fixture.polar().reference().area_square_meters;
    let drag = evaluation.drag_breakdown();
    near(
        drag.induced_newtons(),
        pressure_area * polar.coefficients().induced_drag(),
        1e-9,
    );
    near(
        drag.profile_newtons(),
        pressure_area * polar.coefficients().profile_drag(),
        1e-9,
    );
    near(
        drag.total_newtons(),
        pressure_area * polar.coefficients().drag().unwrap(),
        1e-9,
    );
    let zero = loads
        .evaluate_hybrid(&state([0.0; 3], [0.0; 3]), TailIncidence::neutral())
        .unwrap();
    assert_eq!(zero.drag_breakdown(), DragBreakdown::zero());
}

#[test]
fn drag_breakdown_counts_tail_incidence_as_induced_drag_change() {
    let fixture = Fixture::new(2);
    let surfaces = fixture.surfaces();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces).unwrap(),
        1.2,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let velocity = [10.0, 0.0, 1.0];
    // The comparison state sits at altitude so the tail induced term is
    // not suppressed by the surface effect at the datum.
    let flight_state = state_at(
        NedPoint::try_new(0.0, 0.0, -25.0).unwrap(),
        velocity,
        [0.0; 3],
    );
    let neutral = loads
        .evaluate_hybrid(&flight_state, TailIncidence::neutral())
        .unwrap()
        .drag_breakdown();
    let deflected = loads
        .evaluate_hybrid(&flight_state, TailIncidence::try_new(0.1, 0.0).unwrap())
        .unwrap()
        .drag_breakdown();
    assert!(deflected.induced_newtons() > neutral.induced_newtons());
}

#[test]
fn surface_effect_reduces_static_and_tail_drag_with_height() {
    let fixture = Fixture::new(4);
    let surfaces = fixture.surfaces();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(fixture.polar(), &surfaces).unwrap(),
        1.2,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    let low_state = state_at(
        NedPoint::try_new(0.0, 0.0, -0.25).unwrap(),
        [10.0, 0.0, 0.0],
        [0.0; 3],
    );
    let low = loads
        .evaluate_hybrid(&low_state, TailIncidence::neutral())
        .unwrap();
    let high = loads
        .evaluate_hybrid(
            &state_at(
                NedPoint::try_new(0.0, 0.0, -25.0).unwrap(),
                [10.0, 0.0, 0.0],
                [0.0; 3],
            ),
            TailIncidence::neutral(),
        )
        .unwrap();
    // The hybrid static part equals the polar path at the same state,
    // including the surface-effect factor derived from that state.
    let polar_low = fixture
        .polar()
        .evaluate(
            &low_state,
            UniformAir::try_new(NedVector::zero(), 1.2).unwrap(),
        )
        .unwrap()
        .wrench();
    assert_eq!(low.static_wrench(), polar_low);
    // Near the surface the whole-aircraft drag and the tail drag both shrink.
    assert!(
        low.total_wrench().force_body_newtons().components()[0]
            > high.total_wrench().force_body_newtons().components()[0]
    );
    let [low_tail, _] = low.tail_wrenches().map(Option::unwrap);
    let [high_tail, _] = high.tail_wrenches().map(Option::unwrap);
    assert!(
        low_tail.force_body_newtons().components()[0]
            > high_tail.force_body_newtons().components()[0]
    );
    // Lift-driven tail force is unchanged by the factor.
    near(
        low_tail.force_body_newtons().components()[2],
        high_tail.force_body_newtons().components()[2],
        1.0e-12,
    );
}
