//! Shared high-angle/low-speed continuation of the existing hybrid load law.

use super::*;
use core::f64::consts::{FRAC_PI_3, PI};

fn gate(value: f64, inner: f64, outer: f64) -> f64 {
    if value <= inner {
        return 1.0;
    }
    if value >= outer {
        return 0.0;
    }
    let t = (value - inner) / (outer - inner);
    1.0 - t * t * (3.0 - 2.0 * t)
}

fn wrap(value: f64) -> f64 {
    let angle = value % (2.0 * PI);
    if angle > PI {
        angle - 2.0 * PI
    } else if angle < -PI {
        angle + 2.0 * PI
    } else {
        angle
    }
}

pub(super) fn blend_wrench(a: Wrench, b: Wrench, weight: f64) -> Result<Wrench, AeroError> {
    if weight == 1.0 {
        return Ok(a);
    }
    if weight == 0.0 {
        return Ok(b);
    }
    let vector = |a: BodyVector, b: BodyVector| {
        let a = a.components();
        let b = b.components();
        BodyVector::try_new(
            weight * a[0] + (1.0 - weight) * b[0],
            weight * a[1] + (1.0 - weight) * b[1],
            weight * a[2] + (1.0 - weight) * b[2],
        )
        .map_err(map_math_error)
    };
    Wrench::try_new(
        vector(a.force_body_newtons(), b.force_body_newtons())?,
        vector(
            a.moment_about_datum_newton_meters(),
            b.moment_about_datum_newton_meters(),
        )?,
    )
    .map_err(|_| AeroError::NonFinite)
}

pub(super) fn global_flow(
    polar: StaticPolar<'_>,
    velocity: BodyVector,
    speed: f64,
    in_plane: f64,
    density: f64,
    ground_effect: GroundEffect,
) -> Result<(Wrench, BodyVector, f64, f64, HybridLimits), HybridError> {
    let evaluate = || {
        if speed == 0.0 {
            return Ok((
                Wrench::zero(),
                BodyVector::zero(),
                0.0,
                0.0,
                HybridLimits::empty(),
            ));
        }
        let [u, v, w] = velocity.components();
        let mut limits = HybridLimits::empty();
        let k = if in_plane == 0.0 {
            // Purely lateral flow: beta is a right angle and the in-plane
            // reference direction does not exist.
            limits.insert(HybridLimit::GlobalBeta);
            limits.insert(HybridLimit::UndefinedReference);
            0.0
        } else {
            if atan2(v, in_plane).abs() > 0.2 {
                limits.insert(HybridLimit::GlobalBeta);
            }
            gate(atan2(v, in_plane).abs(), 0.2, 0.4)
        };
        // k=1 preserves the original arithmetic; k=0 never divides by H.
        let reference = if v == 0.0 {
            velocity
        } else if k == 0.0 {
            BodyVector::try_new(u, 0.0, w).map_err(map_math_error)?
        } else if k == 1.0 {
            let alpha = atan2(w, u);
            BodyVector::try_new(speed * libm::cos(alpha), 0.0, speed * libm::sin(alpha))
                .map_err(map_math_error)?
        } else {
            let scale = (1.0 - k) + k * (speed / in_plane);
            BodyVector::try_new(u * scale, 0.0, w * scale).map_err(map_math_error)?
        };
        let reference_speed = if k == 1.0 {
            speed
        } else {
            reference.norm().map_err(map_math_error)?
        };
        let area = polar.reference().area_square_meters;
        if k == 1.0 {
            let evaluation = polar.evaluate_body_velocity(velocity, density, ground_effect)?;
            let induced = evaluation.flow().dynamic_pressure_pascal()
                * area
                * evaluation.coefficients().induced_drag();
            if !induced.is_finite() {
                return Err(AeroError::NonFinite);
            }
            return Ok((
                evaluation.wrench(),
                reference,
                reference_speed,
                induced,
                evaluation.limits(),
            ));
        }
        let floor = polar
            .rows()
            .iter()
            .map(|r| r.coefficients().profile_drag())
            .fold(f64::INFINITY, f64::min);
        let pressure_area = dynamic_pressure(speed, density)? * area;
        if !pressure_area.is_finite() {
            return Err(AeroError::NonFinite);
        }
        let skin = -pressure_area * floor;
        let normal = -(pressure_area * (in_plane / speed)) * (2.0 * (w / speed));
        let force = BodyVector::try_new(
            skin * (u / speed),
            skin * (v / speed),
            normal + skin * (w / speed),
        )
        .map_err(map_math_error)?;
        let [x, y, z] = polar.moment_point_from_datum().components();
        let radius = BodyVector::try_new(x, y, z).map_err(map_math_error)?;
        let plate = Wrench::try_new(force, radius.cross(force).map_err(map_math_error)?)
            .map_err(|_| AeroError::NonFinite)?;
        let (total, induced) = if k == 0.0 {
            (plate, 0.0)
        } else {
            let evaluation = polar.evaluate_body_velocity(velocity, density, ground_effect)?;
            let induced = k
                * evaluation.flow().dynamic_pressure_pascal()
                * area
                * evaluation.coefficients().induced_drag();
            if !induced.is_finite() {
                return Err(AeroError::NonFinite);
            }
            limits = limits.union(evaluation.limits());
            (blend_wrench(evaluation.wrench(), plate, k)?, induced)
        };
        Ok((total, reference, reference_speed, induced, limits))
    };
    evaluate().map_err(|cause| HybridError::new(HybridSite::Datum, cause))
}

fn regular_gate(
    proxy: HybridProxy,
    actual: BodyVector,
    reference: ProxyReference,
    delta: f64,
    record_controlled: bool,
) -> Result<(f64, HybridLimits), AeroError> {
    let actual_speed = actual.norm().map_err(map_math_error)?;
    let mut limits = HybridLimits::empty();
    if actual_speed == 0.0 || reference.speed == 0.0 {
        if reference.speed == 0.0 && actual_speed > 0.0 {
            limits.insert(HybridLimit::UndefinedReference);
        } else if actual_speed == 0.0 && reference.speed > 0.0 {
            limits.insert(HybridLimit::LocalSpeed);
        }
        return Ok((0.0, limits));
    }
    let a = proxy.orientation().body_to_local_vector(actual)?;
    let r = proxy
        .orientation()
        .body_to_local_vector(reference.velocity)?;
    let mut weight = 1.0;
    let mut forward_valid = true;
    for (flow, kind) in [(a, HybridFlowKind::Actual), (r, HybridFlowKind::Reference)] {
        let h = hypot2(flow[0], flow[2]);
        if flow[0] <= 0.0 || h == 0.0 {
            limits.insert(HybridLimit::LocalForward(kind));
            forward_valid = false;
            continue;
        }
        weight *= gate(atan2(flow[2], flow[0]).abs(), FRAC_PI_3, 5.0 * PI / 12.0);
        let span_angle = atan2(flow[1], h).abs();
        if span_angle > 0.2 {
            limits.insert(HybridLimit::LocalSpanAngle(kind));
        }
        weight *= gate(span_angle, 0.2, 0.4);
    }
    if !forward_valid {
        return Ok((0.0, limits));
    }
    let difference = wrap(atan2(a[2], a[0]) - atan2(r[2], r[0]));
    if difference.abs() > 0.2 {
        limits.insert(HybridLimit::LocalAlphaDifference);
    }
    let controlled_difference = wrap(difference + delta);
    if record_controlled && controlled_difference.abs() > 0.2 {
        limits.insert(HybridLimit::ControlledAlphaDifference);
    }
    weight *= gate(difference.abs(), 0.2, 0.4) * gate(controlled_difference.abs(), 0.2, 0.4);
    // Piecewise ratios avoid overflow outside the old relative-speed domain.
    let ratio = if actual_speed > reference.speed {
        let inverse = reference.speed / actual_speed;
        if inverse < 1.0 / 1.2 {
            limits.insert(HybridLimit::LocalSpeed);
        }
        if inverse <= 1.0 / 1.4 {
            return Ok((0.0, limits));
        }
        1.0 / inverse
    } else {
        let ratio = actual_speed / reference.speed;
        if ratio < 0.8 {
            limits.insert(HybridLimit::LocalSpeed);
        }
        ratio
    };
    weight *= if ratio < 0.8 {
        gate(0.8 - ratio, 0.0, 0.2)
    } else {
        gate(ratio - 1.2, 0.0, 0.2)
    };
    Ok((weight, limits))
}

fn plate_wrench(
    proxy: HybridProxy,
    velocity: BodyVector,
    density: f64,
    delta: f64,
    tail: Option<(TailAerodynamics, f64)>,
) -> Result<Wrench, AeroError> {
    let speed = velocity.norm().map_err(map_math_error)?;
    if speed == 0.0 {
        return Ok(Wrench::zero());
    }
    let [u, v, w] = proxy.orientation().body_to_local_vector(velocity)?;
    let (s, c) = (libm::sin(delta), libm::cos(delta));
    let effective_down_ratio = (u / speed) * s + (w / speed) * c;
    let pressure_area = dynamic_pressure(speed, density)? * proxy.projected_area_m2();
    if !pressure_area.is_finite() {
        return Err(AeroError::NonFinite);
    }
    let normal = -(pressure_area * (hypot2(u, w) / speed)) * (2.0 * effective_down_ratio);
    let skin = -pressure_area * tail.map_or(0.0, |t| t.0.zero_lift_drag_coefficient());
    let force = proxy.orientation().local_to_body_vector([
        normal * s + skin * (u / speed),
        skin * (v / speed),
        normal * c + skin * (w / speed),
    ])?;
    let [x, y, z] = proxy.point().components();
    let midpoint = BodyVector::try_new(x, y, z)
        .map_err(map_math_error)?
        .plus(proxy.orientation().local_to_body_vector([
            -0.25 * proxy.mean_aerodynamic_chord_m() * c,
            0.0,
            0.25 * proxy.mean_aerodynamic_chord_m() * s,
        ])?)
        .map_err(map_math_error)?;
    Wrench::try_new(force, midpoint.cross(force).map_err(map_math_error)?)
        .map_err(|_| AeroError::NonFinite)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn proxy_increment(
    proxy: HybridProxy,
    actual: BodyVector,
    reference: ProxyReference,
    density: f64,
    slope: f64,
    delta: f64,
    tail: Option<(TailAerodynamics, f64)>,
    ground_effect: GroundEffect,
) -> Result<(Wrench, Option<Wrench>, f64, HybridLimits), HybridError> {
    let site = HybridSite::Surface(proxy.role());
    let (weight, limits) = regular_gate(proxy, actual, reference, delta, tail.is_some())
        .map_err(|cause| HybridError::new(site, cause))?;
    if weight == 1.0 {
        return linear_proxy_increment(
            proxy,
            actual,
            reference,
            density,
            slope,
            delta,
            tail,
            ground_effect,
        )
        .map(|(wrench, tail_wrench, induced)| (wrench, tail_wrench, induced, limits));
    }
    let evaluate = || {
        let a = plate_wrench(proxy, actual, density, delta, tail)?;
        let r = plate_wrench(proxy, reference.velocity, density, 0.0, tail)?;
        let increment = Wrench::try_new(
            a.force_body_newtons()
                .minus(r.force_body_newtons())
                .map_err(map_math_error)?,
            a.moment_about_datum_newton_meters()
                .minus(r.moment_about_datum_newton_meters())
                .map_err(map_math_error)?,
        )
        .map_err(|_| AeroError::NonFinite)?;
        if weight == 0.0 {
            return Ok((increment, tail.map(|_| a), 0.0, limits));
        }
        let (linear, actual_linear, induced_increment) = linear_proxy_increment(
            proxy,
            actual,
            reference,
            density,
            slope,
            delta,
            tail,
            ground_effect,
        )
        .map_err(|error| error.cause())?;
        Ok((
            blend_wrench(linear, increment, weight)?,
            match actual_linear {
                Some(value) => Some(blend_wrench(value, a, weight)?),
                None => None,
            },
            weight * induced_increment,
            limits,
        ))
    };
    evaluate().map_err(|cause| HybridError::new(site, cause))
}
