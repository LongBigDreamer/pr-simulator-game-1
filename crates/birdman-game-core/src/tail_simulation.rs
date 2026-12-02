use crate::PHYSICS_DT_SECONDS;
#[cfg(verus_only)]
use vstd::prelude::*;

use crate::aerodynamics::{DragBreakdown, HybridAerodynamicLoad, TailIncidence};
use crate::aerodynamics_contract::{
    AeroError, AerodynamicEvaluationError, AerodynamicStage, HybridLimits,
};
use crate::contact::{
    ContactError, FlightStateContactSample, TailContactShapeProvider, WaterContactGeometry,
    WingBendingFactor, detect_flight_state_water_contact,
};
use crate::dynamics::{
    AircraftModel, DynamicsError, ExternalLoadProvider, FlightState, Gravity, LoadError,
    PilotAcceleration, PilotPositionTarget, Wrench, advance, pilot_braking_plan,
    pilot_target_acceleration, total_momentum,
};
use crate::flight_control::ControlMode;
use crate::tail_control::{
    TailControlCommands, TailControlError, TailControlObservation, TailControlProfile,
    TailControllerState, TailPilotIntent, TailPilotPositionCommand, TailPilotPositionMapping,
    TailRateTarget, advance_tail_control,
};

mod contact_shape;
mod sensors;
use contact_shape::TailTrialGeometry;
pub use contact_shape::advance_tail_flight_tick_with_shape_provider;
pub use sensors::{TailControllerSensors, observe_tail_controller};

/// One immutable integer-tick state with exactly two held physical tail incidences.
#[cfg_attr(verus_only, vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailFlightTickState {
    tick_index: u64,
    flight_state: FlightState,
    incidence: TailIncidence,
    pilot_position_target: PilotPositionTarget,
    pilot_position_demand: PilotPositionTarget,
    pilot_stop: Option<PilotStop>,
    wing_bending_factor: Option<WingBendingFactor>,
    controller_state: TailControllerState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(verus_only, vstd::prelude::verus_verify)]
struct PilotStop {
    target: PilotPositionTarget,
    resume_after_stop: bool,
}

impl TailFlightTickState {
    /// Validates the physical state and held pilot target against the sealed aircraft.
    /// Structural deformation remains unrecorded until its accepted coefficient is attached.
    pub fn try_new(
        aircraft: &AircraftModel,
        tick_index: u64,
        flight_state: FlightState,
        incidence: TailIncidence,
        pilot_position_target: PilotPositionTarget,
    ) -> Result<Self, TailFlightTickError> {
        total_momentum(aircraft, &flight_state).map_err(TailFlightTickError::Dynamics)?;
        for (value, limits) in [incidence.elevator_rad(), incidence.rudder_rad()]
            .into_iter()
            .zip(aircraft.tail_actuators())
        {
            let [lower, upper] = limits.incidence_bounds_rad();
            if value < lower || value > upper {
                return Err(TailFlightTickError::Control(
                    crate::TailControlError::Actuator(crate::ActuatorError::InvalidLimit),
                ));
            }
        }
        TailPilotPositionMapping::try_new(aircraft, pilot_position_target.position_m())
            .map_err(TailFlightTickError::Dynamics)?;
        Ok(Self {
            tick_index,
            flight_state,
            incidence,
            pilot_position_target,
            pilot_position_demand: pilot_position_target,
            pilot_stop: None,
            wing_bending_factor: None,
            controller_state: {
                let (angles, regular) =
                    crate::scenario::flight_euler_angles(flight_state.attitude_body_to_ned());
                TailControllerState::initial(regular.then_some(angles[2]))
            },
        })
    }

    /// Controller history accepted atomically with this physical boundary.
    #[cfg_attr(verus_only, vstd::prelude::verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.controller_state()))]
    pub const fn controller_state(self) -> TailControllerState {
        self.controller_state
    }

    /// Returns the completed integer physics tick index.
    #[cfg_attr(verus_only, vstd::prelude::verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.tick_index()))]
    pub const fn tick_index(self) -> u64 {
        self.tick_index
    }

    /// Returns the aircraft and moving-pilot state at the tick boundary.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.flight_state()))]
    pub const fn flight_state(self) -> FlightState {
        self.flight_state
    }

    /// Returns the completed interval's held physical tail incidences.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.incidence()))]
    pub const fn incidence(self) -> TailIncidence {
        self.incidence
    }

    /// Returns the most recent valid pilot target, retained when device input is absent.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.pilot_position_target()))]
    pub const fn pilot_position_target(self) -> PilotPositionTarget {
        self.pilot_position_target
    }

    /// Returns the retained pilot demand before the angle-of-attack guard projection.
    /// The guard rewrites only the applied target, so the next tick resolves its
    /// input from this demand and a held demand is never erased by protection.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.pilot_position_demand()))]
    pub const fn pilot_position_demand(self) -> PilotPositionTarget {
        self.pilot_position_demand
    }

    /// Returns a certified pilot stop held until an explicit new motion admission.
    pub const fn pilot_stopping_target(self) -> Option<PilotPositionTarget> {
        match self.pilot_stop {
            Some(stop) => Some(stop.target),
            None => None,
        }
    }

    /// Reports protection that holds an unfulfilled demand at a certified stop.
    pub const fn pilot_motion_limited(self) -> bool {
        match self.pilot_stop {
            Some(stop) => {
                !stop.resume_after_stop
                    && stop.target.position_m() != self.pilot_position_demand.position_m()
            }
            None => false,
        }
    }

    /// Attaches the explicitly accepted structural coefficient at this boundary.
    pub const fn with_wing_bending_factor(mut self, factor: WingBendingFactor) -> Self {
        self.wing_bending_factor = Some(factor);
        self
    }

    /// Returns the accepted coefficient, absent when structural deformation was unrecorded.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.wing_bending_factor()))]
    pub const fn wing_bending_factor(self) -> Option<WingBendingFactor> {
        self.wing_bending_factor
    }
}

/// Sealed software control, pilot mapping and gravity for the two-axis tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailFlightTickConfig {
    mode: ControlMode,
    profile: Option<TailControlProfile>,
    pilot_mapping: TailPilotPositionMapping,
    gravity: Gravity,
}

impl TailFlightTickConfig {
    /// Combines validated settings without altering aircraft or aerodynamic parameters.
    pub const fn new(
        mode: ControlMode,
        profile: TailControlProfile,
        pilot_mapping: TailPilotPositionMapping,
        gravity: Gravity,
    ) -> Self {
        Self {
            mode,
            profile: Some(profile),
            pilot_mapping,
            gravity,
        }
    }

    /// Seals physical inputs for a final-angle controller without a builtin software profile.
    pub const fn external(
        requested_mode: ControlMode,
        pilot_mapping: TailPilotPositionMapping,
        gravity: Gravity,
    ) -> Self {
        Self {
            mode: requested_mode,
            profile: None,
            pilot_mapping,
            gravity,
        }
    }

    fn admit_input(self, input: TailFlightTickInput) -> Result<(), TailFlightTickError> {
        if self.profile.is_some() == input.external_request.is_some() {
            return Err(TailFlightTickError::Control(
                TailControlError::InvalidController,
            ));
        }
        Ok(())
    }
}

/// An input-owner observation authorizing a new pilot-motion attempt.
/// Continuous Set/Hold commands alone do not grant this permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(verus_only, vstd::prelude::verus_verify)]
pub enum TailPilotMotionAdmission {
    /// The current physical input episode continues.
    Continued,
    /// A fresh admitted press or neutral-to-deflection transition was observed.
    Rearmed,
}

/// Device-independent tail intent, desired q/r and independent pilot-position command.
#[cfg_attr(verus_only, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailFlightTickInput {
    pilot: TailPilotIntent,
    desired_rate: TailRateTarget,
    pilot_position: TailPilotPositionCommand,
    pilot_motion_admission: TailPilotMotionAdmission,
    external_request: Option<crate::TailIncidenceRequest>,
}

impl TailFlightTickInput {
    /// Creates one fixed-tick sample from validated intent and an explicit Hold/Set command.
    pub const fn new(
        pilot: TailPilotIntent,
        desired_rate: TailRateTarget,
        pilot_position: TailPilotPositionCommand,
    ) -> Self {
        Self {
            pilot,
            desired_rate,
            pilot_position,
            pilot_motion_admission: TailPilotMotionAdmission::Continued,
            external_request: None,
        }
    }

    /// Supplies the external program's final request; the tick entry checks the sealed source.
    pub const fn with_external_request(mut self, request: crate::TailIncidenceRequest) -> Self {
        self.external_request = Some(request);
        self
    }

    /// Returns an external final request, absent for builtin software.
    pub const fn external_request(self) -> Option<crate::TailIncidenceRequest> {
        self.external_request
    }

    /// Attaches an explicit admission from the shared raw-input owner.
    pub const fn with_pilot_motion_admission(
        mut self,
        admission: TailPilotMotionAdmission,
    ) -> Self {
        self.pilot_motion_admission = admission;
        self
    }

    /// Returns the one-tick pilot-motion admission, separate from recorded commands.
    pub const fn pilot_motion_admission(self) -> TailPilotMotionAdmission {
        self.pilot_motion_admission
    }

    /// Returns normalized nose-up/right-turn manual intent, distinct from physical incidence.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.manual_intent()))]
    pub const fn manual_intent(self) -> TailPilotIntent {
        self.pilot
    }

    /// Returns desired body pitch/yaw rates in rad/s, with body-positive target signs.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.desired_body_rate()))]
    pub const fn desired_body_rate(self) -> TailRateTarget {
        self.desired_rate
    }

    /// Returns the independent normalized position command or explicit Hold.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.pilot_position_command()))]
    pub const fn pilot_position_command(self) -> TailPilotPositionCommand {
        self.pilot_position
    }
}

/// Classified failures without publishing a partially advanced control or physics state.
#[cfg_attr(verus_only, vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TailFlightTickError {
    /// The completed tick counter cannot be incremented.
    TickOverflow,
    /// Two-axis feedback, authority or software actuator evaluation failed.
    Control(TailControlError),
    /// Pilot policy or RK4 evaluation failed, retaining the original load error and stage.
    Dynamics(DynamicsError),
    /// Static-water contact interpolation or geometry evaluation failed.
    Contact(ContactError),
    /// Truth telemetry could not be derived at the accepted controller observation boundary.
    Telemetry(crate::FlightTelemetryError),
}

impl core::fmt::Display for TailFlightTickError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TickOverflow => f.write_str("flight tick counter overflow"),
            Self::Control(_) => f.write_str("tail control"),
            Self::Dynamics(_) => f.write_str("flight dynamics"),
            Self::Contact(_) => f.write_str("water contact"),
            Self::Telemetry(_) => f.write_str("controller truth telemetry"),
        }
    }
}

impl core::error::Error for TailFlightTickError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Control(cause) => Some(cause),
            Self::Dynamics(cause) => Some(cause),
            Self::Contact(cause) => Some(cause),
            Self::Telemetry(cause) => Some(cause),
            Self::TickOverflow => None,
        }
    }
}

/// Ordering of water contact relative to an interval's shape and control update.
#[cfg_attr(verus_only, vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TailWaterContactMoment {
    /// The previously accepted shape already touches water before applying new input.
    ExistingBoundary,
    /// Applying the new held shape or incidence produces contact at the same time.
    AppliedBoundary,
    /// Contact occurs after positive time with the candidate shape held over the interval.
    WithinInterval,
}

/// Consistent physical state and held inputs at the first water-contact time.
#[cfg_attr(verus_only, vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailWaterContactSample {
    interval_start_tick: u64,
    fraction: f64,
    moment: TailWaterContactMoment,
    contact_point_index: usize,
    flight_state: FlightState,
    incidence: TailIncidence,
    pilot_position_target: PilotPositionTarget,
    wing_bending_factor: Option<WingBendingFactor>,
    controller_state: TailControllerState,
}

impl TailWaterContactSample {
    /// Controller history integrated over the terminal sample's actual elapsed interval.
    #[cfg_attr(verus_only, vstd::prelude::verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.controller_state()))]
    pub const fn controller_state(self) -> TailControllerState {
        self.controller_state
    }

    /// Returns the interval's starting integer tick.
    #[cfg_attr(verus_only, vstd::prelude::verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.interval_start_tick()))]
    pub const fn interval_start_tick(self) -> u64 {
        self.interval_start_tick
    }

    /// Returns the contact fraction in [0, 1] within that interval.
    #[cfg_attr(verus_only, vstd::prelude::verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.fraction()))]
    pub const fn fraction(self) -> f64 {
        self.fraction
    }

    /// Returns which side of the interval boundary supplied the accepted shape and input.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.moment()))]
    pub const fn moment(self) -> TailWaterContactMoment {
        self.moment
    }

    /// Returns the structural coefficient accepted at the contact time.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.wing_bending_factor()))]
    pub const fn wing_bending_factor(self) -> Option<WingBendingFactor> {
        self.wing_bending_factor
    }

    /// Returns the first structural contact point reaching the water plane.
    #[cfg_attr(verus_only, vstd::prelude::verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.contact_point_index()))]
    pub const fn contact_point_index(self) -> usize {
        self.contact_point_index
    }

    /// Returns body and pilot state interpolated at the same terminal time.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.flight_state()))]
    pub const fn flight_state(self) -> FlightState {
        self.flight_state
    }

    /// Returns the incidence accepted on the recorded side of the contact boundary.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.incidence()))]
    pub const fn incidence(self) -> TailIncidence {
        self.incidence
    }

    /// Returns the pilot target held over the elapsed part of the terminal interval.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.pilot_position_target()))]
    pub const fn pilot_position_target(self) -> PilotPositionTarget {
        self.pilot_position_target
    }
}

/// Complete next airborne tick or a terminal sample, excluding any post-contact state.
#[cfg_attr(verus_only, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TailFlightTickOutcome {
    /// The complete next integer tick remains airborne.
    Advanced(TailFlightTickState),
    /// Water contact ended the flight at one consistent fractional time.
    WaterContact(TailWaterContactSample),
}

/// One accepted input and command evaluation, including a same-time shape update.
#[cfg_attr(verus_only, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailAppliedControls {
    input: TailFlightTickInput,
    commands: TailControlReport,
}

/// Software-produced builtin commands or the admitted external final-angle pipeline.
#[cfg_attr(verus_only, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TailControlReport {
    /// Commands computed by the sealed builtin software.
    BuiltIn(TailControlCommands),
    /// External final request with its shared structural and slew result.
    External(crate::TailActuatorUpdate),
}

impl TailControlReport {
    /// Returns genuine builtin software components only for builtin execution.
    pub const fn builtin(self) -> Option<TailControlCommands> {
        match self {
            Self::BuiltIn(commands) => Some(commands),
            Self::External(_) => None,
        }
    }
    /// Returns the genuine external pipeline report only for external execution.
    pub const fn external(self) -> Option<crate::TailActuatorUpdate> {
        match self {
            Self::External(update) => Some(update),
            Self::BuiltIn(_) => None,
        }
    }
}

impl TailAppliedControls {
    /// Returns the sampled manual intent, body-rate target and pilot command without reevaluation.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.input()))]
    pub const fn input(self) -> TailFlightTickInput {
        self.input
    }

    /// Returns manual/FBW/mixed incidence targets from the interval's single evaluation.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.commands()))]
    pub const fn commands(self) -> TailControlReport {
        self.commands
    }
}

#[cfg_attr(verus_only, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
enum TailReportedOutcome {
    Advanced(TailFlightTickState, TailAppliedControls),
    ContactAtStart(TailWaterContactSample),
    AppliedBoundary(TailWaterContactSample, TailAppliedControls),
    ContactWithinInterval(TailWaterContactSample, TailAppliedControls),
}

/// Atomic physical outcome and controls accepted on its side of a contact boundary.
#[cfg_attr(verus_only, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailFlightTickReport {
    result: TailReportedOutcome,
    tail_wrenches: [Option<Wrench>; 2],
    drag_breakdown: Option<DragBreakdown>,
    limits: HybridLimits,
}

impl TailFlightTickReport {
    /// Returns actual horizontal and vertical tail loads at the published state.
    /// An unelapsed contact retains the preceding record instead.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.tail_wrenches()))]
    pub const fn tail_wrenches(self) -> [Option<Wrench>; 2] {
        self.tail_wrenches
    }

    /// Returns the whole-aircraft drag decomposition at the published state.
    /// Reports without an elapsed interval retain `None`.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.drag_breakdown()))]
    pub const fn drag_breakdown(self) -> Option<DragBreakdown> {
        self.drag_breakdown
    }

    /// Returns the envelope conditions exceeded at the published state.
    /// Reports without an elapsed interval retain the empty set.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.aerodynamic_limits()))]
    pub const fn aerodynamic_limits(self) -> HybridLimits {
        self.limits
    }
    #[cfg(verus_only)]
    verus! {
        /// Boundary reports retain preceding motion and preserve controls on the left side.
        pub open spec fn unelapsed_retains(self, previous: TailFlightTickState) -> bool {
            (self.applied_controls().is_none() ==> match self.outcome() {
                TailFlightTickOutcome::WaterContact(sample) =>
                    sample.interval_start_tick() == previous.tick_index()
                        && sample.flight_state() == previous.flight_state()
                        && sample.incidence() == previous.incidence()
                        && sample.controller_state() == previous.controller_state()
                        && sample.wing_bending_factor() == previous.wing_bending_factor()
                        && sample.pilot_position_target() == previous.pilot_position_target(),
                _ => false,
            }) && match self.outcome() {
                TailFlightTickOutcome::WaterContact(sample)
                    if sample.moment() == TailWaterContactMoment::AppliedBoundary =>
                        sample.interval_start_tick() == previous.tick_index()
                            && sample.fraction() == 0.0f64
                            && sample.controller_state() == previous.controller_state()
                            && sample.flight_state() == previous.flight_state(),
                _ => true,
            }
        }
    }

    /// Returns the authoritative physical incidence and pilot target through the state/sample.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(outcome =>
        ensures outcome == self.outcome(),
            match outcome {
            TailFlightTickOutcome::Advanced(_) => self.applied_controls().is_some(),
            TailFlightTickOutcome::WaterContact(_) => true,
        },
    ))]
    pub const fn outcome(self) -> TailFlightTickOutcome {
        match self.result {
            TailReportedOutcome::Advanced(state, _) => TailFlightTickOutcome::Advanced(state),
            TailReportedOutcome::ContactAtStart(sample)
            | TailReportedOutcome::AppliedBoundary(sample, _)
            | TailReportedOutcome::ContactWithinInterval(sample, _) => {
                TailFlightTickOutcome::WaterContact(sample)
            }
        }
    }

    /// Returns newly applied controls, absent only for contact with the existing shape.
    #[cfg_attr(verus_only, verus_verify(dual_spec))]
    #[cfg_attr(verus_only, verus_spec(returns self.applied_controls()))]
    pub const fn applied_controls(self) -> Option<TailAppliedControls> {
        match self.result {
            TailReportedOutcome::Advanced(_, controls)
            | TailReportedOutcome::AppliedBoundary(_, controls)
            | TailReportedOutcome::ContactWithinInterval(_, controls) => Some(controls),
            TailReportedOutcome::ContactAtStart(_) => None,
        }
    }
}

struct HeldTailLoad<'provider, 'environment> {
    loads: &'provider HybridAerodynamicLoad<'environment>,
    incidence: TailIncidence,
}

impl ExternalLoadProvider for HeldTailLoad<'_, '_> {
    fn evaluate(
        &self,
        _aircraft: &AircraftModel,
        state: &FlightState,
    ) -> Result<Wrench, LoadError> {
        self.loads
            .evaluate_hybrid(state, self.incidence)
            .map(|evaluation| evaluation.total_wrench())
            .map_err(|error| LoadError::Aerodynamic(AerodynamicEvaluationError::Hybrid(error)))
    }
}

/// Tail loads and drag decomposition re-evaluated at one published state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PublishedLoad {
    tail_wrenches: [Option<Wrench>; 2],
    drag_breakdown: DragBreakdown,
    limits: HybridLimits,
}

struct TailTrialOutcome {
    flight_state: FlightState,
    contact: Option<TailWaterContactSample>,
    published: PublishedLoad,
}

struct TailEvaluatedTick {
    next: TailFlightTickState,
    controls: TailAppliedControls,
    contact: Option<TailWaterContactSample>,
    published: PublishedLoad,
}

struct TailTickTrial<'provider, 'environment, 'geometry> {
    aircraft: &'provider AircraftModel,
    previous: TailFlightTickState,
    tick_index: u64,
    pilot_position_target: PilotPositionTarget,
    pilot_acceleration: PilotAcceleration,
    gravity: Gravity,
    loads: &'provider HybridAerodynamicLoad<'environment>,
    geometry: TailTrialGeometry<'geometry>,
}

impl TailTickTrial<'_, '_, '_> {
    fn evaluate(
        &mut self,
        incidence: TailIncidence,
    ) -> Result<TailTrialOutcome, TailFlightTickError> {
        let held_load = HeldTailLoad {
            loads: self.loads,
            incidence,
        };
        let wing_bending_factor = self.geometry.factor(self.previous.wing_bending_factor);
        let applies_shape = self.geometry.applies_shape();
        let geometry = self
            .geometry
            .prepare(incidence)
            .map_err(TailFlightTickError::Contact)?;
        if applies_shape
            && let Some(geometry) = geometry
            && let Some(contact_point_index) = geometry
                .initial_contact_point(self.previous.flight_state)
                .map_err(TailFlightTickError::Contact)?
        {
            let published =
                validate_published_load(self.loads, self.previous.flight_state, incidence)?;
            return Ok(TailTrialOutcome {
                flight_state: self.previous.flight_state,
                published,
                contact: Some(TailWaterContactSample {
                    controller_state: self.previous.controller_state,
                    interval_start_tick: self.previous.tick_index,
                    fraction: 0.0,
                    moment: TailWaterContactMoment::AppliedBoundary,
                    contact_point_index,
                    flight_state: self.previous.flight_state,
                    incidence,
                    pilot_position_target: self.pilot_position_target,
                    wing_bending_factor,
                }),
            });
        }
        let evaluate_interval = |fraction| {
            let state = advance(
                self.aircraft,
                &self.previous.flight_state,
                self.pilot_acceleration,
                self.gravity,
                &held_load,
                PHYSICS_DT_SECONDS * fraction,
            )
            .map_err(TailFlightTickError::Dynamics)?;
            let contact = geometry
                .map(|geometry| {
                    detect_flight_state_water_contact(
                        self.aircraft,
                        self.previous.tick_index,
                        self.previous.flight_state,
                        self.tick_index,
                        state,
                        geometry,
                    )
                })
                .transpose()
                .map_err(TailFlightTickError::Contact)?
                .flatten();
            let published_state = contact.map_or(state, |sample| sample.flight_state);
            let published_incidence =
                if contact.is_some_and(|sample| sample.fraction == 0.0) && !applies_shape {
                    self.previous.incidence
                } else {
                    incidence
                };
            let published =
                validate_published_load(self.loads, published_state, published_incidence)?;
            Ok((state, contact, published))
        };
        let (state, contact, published) = match evaluate_interval(1.0) {
            Ok(outcome) => outcome,
            Err(error) if geometry.is_some() && future_wind_domain_failure(error) => {
                let (state, contact, published) =
                    contact_before_wind_exit(evaluate_interval, error)?;
                (state, Some(contact), published)
            }
            Err(error) => return Err(error),
        };
        let contact = contact.map(|sample| {
            let existing_boundary = sample.fraction == 0.0 && !applies_shape;
            let (held_incidence, pilot_position_target) = if existing_boundary {
                (self.previous.incidence, self.previous.pilot_position_target)
            } else {
                (incidence, self.pilot_position_target)
            };
            TailWaterContactSample {
                controller_state: self.previous.controller_state,
                interval_start_tick: sample.interval_start_tick,
                fraction: sample.fraction,
                moment: if existing_boundary {
                    TailWaterContactMoment::ExistingBoundary
                } else if sample.fraction == 0.0 {
                    TailWaterContactMoment::AppliedBoundary
                } else {
                    TailWaterContactMoment::WithinInterval
                },
                contact_point_index: sample.contact_point_index,
                flight_state: sample.flight_state,
                incidence: held_incidence,
                pilot_position_target,
                wing_bending_factor: if existing_boundary {
                    self.previous.wing_bending_factor
                } else {
                    wing_bending_factor
                },
            }
        });
        Ok(TailTrialOutcome {
            flight_state: state,
            contact,
            published,
        })
    }
}

fn future_wind_domain_failure(error: TailFlightTickError) -> bool {
    matches!(
        error,
        TailFlightTickError::Dynamics(DynamicsError::Load(LoadError::Aerodynamic(
            AerodynamicEvaluationError::Hybrid(error)
        ))) if error.cause() == AeroError::Wind(crate::WindError::OutsideGrid)
            && matches!(error.stage(), None | Some(
                AerodynamicStage::Second | AerodynamicStage::Third | AerodynamicStage::Fourth
            ))
    )
}

fn contact_before_wind_exit(
    evaluate_interval: impl Fn(
        f64,
    ) -> Result<
        (FlightState, Option<FlightStateContactSample>, PublishedLoad),
        TailFlightTickError,
    >,
    original_error: TailFlightTickError,
) -> Result<(FlightState, FlightStateContactSample, PublishedLoad), TailFlightTickError> {
    let mut lower = 0.0;
    let mut upper = 1.0;
    let mut earliest = None;
    for _ in 0..48 {
        let fraction = lower + 0.5 * (upper - lower);
        if fraction == lower || fraction == upper {
            break;
        }
        match evaluate_interval(fraction) {
            Ok((state, Some(mut contact), published)) => {
                let local_fraction = contact.fraction;
                contact.fraction *= fraction;
                if local_fraction > 0.0 && contact.fraction == 0.0 {
                    return Err(TailFlightTickError::Contact(ContactError::UnresolvedMotion));
                }
                earliest = Some((state, contact, published));
                upper = fraction;
            }
            Ok((_, None, _)) => lower = fraction,
            Err(error) if future_wind_domain_failure(error) => {
                upper = fraction;
                earliest = None;
            }
            Err(error @ TailFlightTickError::Contact(_)) => return Err(error),
            Err(_) => return Err(original_error),
        }
    }
    earliest.ok_or(original_error)
}

fn validate_published_load(
    loads: &HybridAerodynamicLoad<'_>,
    state: FlightState,
    incidence: TailIncidence,
) -> Result<PublishedLoad, TailFlightTickError> {
    let evaluation = loads.evaluate_hybrid(&state, incidence).map_err(|error| {
        TailFlightTickError::Dynamics(DynamicsError::Load(LoadError::Aerodynamic(
            AerodynamicEvaluationError::Hybrid(error),
        )))
    })?;
    Ok(PublishedLoad {
        tail_wrenches: evaluation.tail_wrenches(),
        drag_breakdown: evaluation.drag_breakdown(),
        limits: evaluation.limits(),
    })
}

/// Advances one 100 Hz tick with feedback from the previous successful body state only.
///
/// Requested controls are evaluated once. The accepted incidence is held through all four
/// Hybrid RK4 load stages and checked at the weighted endpoint.
/// The pilot target is independent of surface authority. Every input state remains unchanged
/// if control, pilot policy or an aerodynamic stage fails.
pub fn advance_tail_flight_tick(
    aircraft: &AircraftModel,
    previous: TailFlightTickState,
    config: TailFlightTickConfig,
    input: TailFlightTickInput,
    loads: &HybridAerodynamicLoad<'_>,
) -> Result<TailFlightTickState, TailFlightTickError> {
    evaluate_tail_flight_tick(
        aircraft,
        previous,
        config,
        input,
        loads,
        TailTrialGeometry::None,
    )
    .map(|evaluation| evaluation.next)
}

fn evaluate_tail_flight_tick(
    aircraft: &AircraftModel,
    previous: TailFlightTickState,
    config: TailFlightTickConfig,
    input: TailFlightTickInput,
    loads: &HybridAerodynamicLoad<'_>,
    geometry: TailTrialGeometry<'_>,
) -> Result<TailEvaluatedTick, TailFlightTickError> {
    config.admit_input(input)?;
    let tick_index = previous
        .tick_index
        .checked_add(1)
        .ok_or(TailFlightTickError::TickOverflow)?;
    let (control, commands, hardware, pilot_guard) = match (config.profile, input.external_request)
    {
        (Some(profile), None) => {
            // The builtin guard defers unavailable wind to the original physical-stage check.
            let datum_alpha_rad = if profile.angle_of_attack_guard().is_some() {
                datum_angle_of_attack(previous.flight_state, loads)
                    .ok()
                    .flatten()
            } else {
                None
            };
            let (angles, regular) =
                crate::scenario::flight_euler_angles(previous.flight_state.attitude_body_to_ned());
            let telemetry = if matches!(
                profile.pitch(),
                crate::PitchController::AirspeedAttitudeRate { .. }
            ) {
                Some(
                    crate::scenario::derive_flight_telemetry(
                        aircraft,
                        previous.flight_state,
                        |position| loads.wind_velocity_at(position),
                    )
                    .map_err(|error| {
                        TailFlightTickError::Contact(match error {
                            crate::FlightTelemetryError::Dynamics(cause) => {
                                ContactError::Dynamics(cause)
                            }
                            crate::FlightTelemetryError::Wind(cause) => ContactError::Wind(cause),
                        })
                    })?,
                )
            } else {
                None
            };
            let control = advance_tail_control(
                previous.incidence,
                previous.controller_state,
                profile,
                config.mode,
                input.pilot,
                input.desired_rate,
                TailControlObservation {
                    body_rate: previous.flight_state.angular_velocity_body(),
                    euler_rad: regular.then_some(angles),
                    airspeed_mps: telemetry.map_or(0.0, |sample| sample.airspeed_mps),
                    datum_alpha_rad,
                },
                PHYSICS_DT_SECONDS,
                aircraft.tail_actuators(),
            )
            .map_err(TailFlightTickError::Control)?;
            (
                Some(control),
                TailControlReport::BuiltIn(control.commands()),
                control.hardware(),
                profile.angle_of_attack_guard().zip(datum_alpha_rad),
            )
        }
        (None, Some(request)) => {
            let hardware = crate::advance_tail_actuators(
                previous.incidence,
                request,
                aircraft.tail_actuators(),
                PHYSICS_DT_SECONDS,
            )
            .map_err(TailFlightTickError::Control)?;
            (None, TailControlReport::External(hardware), hardware, None)
        }
        _ => {
            return Err(TailFlightTickError::Control(
                TailControlError::InvalidController,
            ));
        }
    };
    let requested_pilot_position_target = config
        .pilot_mapping
        .resolve(
            aircraft,
            previous.pilot_position_demand,
            input.pilot_position,
        )
        .map_err(TailFlightTickError::Dynamics)?;
    let guarded_target = if let Some((guard, alpha)) = pilot_guard {
        PilotPositionTarget::try_new(
            aircraft,
            guard.project_pilot_position(
                requested_pilot_position_target.position_m(),
                config.pilot_mapping.trim_target().position_m(),
                alpha,
                previous.flight_state.angular_velocity_body().components()[1],
            ),
        )
        .map_err(TailFlightTickError::Dynamics)?
    } else {
        requested_pilot_position_target
    };
    let (pilot_position_target, pilot_stop) = admit_pilot_target(
        aircraft,
        previous,
        input,
        requested_pilot_position_target,
        guarded_target,
    )?;
    let pilot_acceleration = pilot_target_acceleration(
        aircraft,
        &previous.flight_state,
        pilot_position_target,
        PHYSICS_DT_SECONDS,
    )
    .map_err(TailFlightTickError::Dynamics)?;
    let wing_bending_factor = geometry.factor(previous.wing_bending_factor);
    let mut trial = TailTickTrial {
        aircraft,
        previous,
        tick_index,
        pilot_position_target,
        pilot_acceleration,
        gravity: config.gravity,
        loads,
        geometry,
    };
    let incidence = hardware.incidence();
    let mut outcome = trial.evaluate(incidence)?;
    let admitted_seconds = outcome.contact.map_or(PHYSICS_DT_SECONDS, |sample| {
        sample.fraction() * PHYSICS_DT_SECONDS
    });
    let controller_state = match control {
        Some(control) => control
            .admitted_state(admitted_seconds)
            .map_err(TailFlightTickError::Control)?,
        None => previous.controller_state,
    };
    if let Some(contact) = &mut outcome.contact {
        contact.controller_state = controller_state;
    }
    Ok(TailEvaluatedTick {
        next: TailFlightTickState {
            controller_state,
            tick_index,
            flight_state: outcome.flight_state,
            incidence,
            pilot_position_target,
            pilot_position_demand: requested_pilot_position_target,
            pilot_stop,
            wing_bending_factor,
        },
        controls: TailAppliedControls { input, commands },
        contact: outcome.contact,
        published: outcome.published,
    })
}

fn admit_pilot_target(
    aircraft: &AircraftModel,
    previous: TailFlightTickState,
    input: TailFlightTickInput,
    demand: PilotPositionTarget,
    guarded: PilotPositionTarget,
) -> Result<(PilotPositionTarget, Option<PilotStop>), TailFlightTickError> {
    let state = previous.flight_state;
    if let Some(mut stop) = previous.pilot_stop {
        stop.resume_after_stop |= input.pilot_motion_admission == TailPilotMotionAdmission::Rearmed;
        if state.pilot_velocity_mps() != 0.0 || !stop.resume_after_stop {
            return Ok((stop.target, Some(stop)));
        }
    }
    let position = state.pilot_position_m();
    let velocity = state.pilot_velocity_mps();
    let direction = (demand.position_m() - position).signum();
    let plan = pilot_braking_plan(aircraft, position, velocity, PHYSICS_DT_SECONDS)
        .map_err(TailFlightTickError::Dynamics)?;
    // A new request on the other side first completes the current certified stop.
    if velocity * direction < 0.0 {
        let stop = PilotStop {
            target: plan.stop_target,
            resume_after_stop: true,
        };
        return Ok((stop.target, Some(stop)));
    }
    if guarded != demand {
        // Protection grants forward progress only; it never commands a return to trim.
        if direction == 0.0
            || direction * (guarded.position_m() - plan.stop_target.position_m()) < 0.0
        {
            let stop = PilotStop {
                target: plan.stop_target,
                resume_after_stop: false,
            };
            return Ok((stop.target, Some(stop)));
        }
    }
    Ok((guarded, None))
}

fn datum_angle_of_attack(
    state: FlightState,
    loads: &HybridAerodynamicLoad<'_>,
) -> Result<Option<f64>, crate::FlightTelemetryError> {
    let wind = loads
        .wind_velocity_at(state.datum_position_ned())
        .map_err(crate::FlightTelemetryError::Wind)?;
    let velocity = state
        .datum_velocity_ned()
        .minus(wind)
        .and_then(|relative| state.attitude_body_to_ned().ned_to_body(relative))
        .map_err(|error| {
            crate::FlightTelemetryError::Dynamics(match error {
                crate::MathError::NonFinite => DynamicsError::NonFinite,
                other => DynamicsError::InvalidMathValue(other),
            })
        })?;
    let [forward, _, down] = velocity.components();
    Ok(if forward == 0.0 && down == 0.0 {
        None
    } else {
        Some(libm::atan2(down, forward))
    })
}

/// Applies shared contact geometry and same-time state interpolation with quaternion slerp.
pub fn advance_tail_flight_tick_with_contact(
    aircraft: &AircraftModel,
    previous: TailFlightTickState,
    config: TailFlightTickConfig,
    input: TailFlightTickInput,
    loads: &HybridAerodynamicLoad<'_>,
    geometry: WaterContactGeometry<'_>,
) -> Result<TailFlightTickOutcome, TailFlightTickError> {
    advance_tail_flight_tick_with_contact_report(aircraft, previous, config, input, loads, geometry)
        .map(TailFlightTickReport::outcome)
}

/// Returns the committed physical outcome and its once-evaluated applied controls atomically.
///
/// Existing contact at the interval boundary retains the preceding state and controls
/// before evaluating a new command or future RK stage. Every elapsed trial checks all
/// RK stages and the published terminal state, including fractional contact whose
/// unpublished weighted endpoint lies outside the load domain.
pub fn advance_tail_flight_tick_with_contact_report(
    aircraft: &AircraftModel,
    previous: TailFlightTickState,
    config: TailFlightTickConfig,
    input: TailFlightTickInput,
    loads: &HybridAerodynamicLoad<'_>,
    geometry: WaterContactGeometry<'_>,
) -> Result<TailFlightTickReport, TailFlightTickError> {
    config.admit_input(input)?;
    if let Some(index) = geometry
        .initial_contact_point(previous.flight_state())
        .map_err(TailFlightTickError::Contact)?
    {
        return Ok(contact_at_start_report(previous, 0.0, index));
    }
    let evaluation = evaluate_tail_flight_tick(
        aircraft,
        previous,
        config,
        input,
        loads,
        TailTrialGeometry::Fixed(geometry),
    )?;
    let mut report = evaluated_tick_report(
        previous,
        evaluation.next,
        evaluation.controls,
        evaluation.contact,
    );
    report.tail_wrenches = evaluation.published.tail_wrenches;
    report.drag_breakdown = Some(evaluation.published.drag_breakdown);
    report.limits = evaluation.published.limits;
    Ok(report)
}

#[cfg_attr(verus_only, verus_spec(report =>
    ensures report.unelapsed_retains(previous),
        match contact {
            None => report.outcome() == TailFlightTickOutcome::Advanced(next)
                && report.applied_controls() == Some(controls),
            Some(sample) => match report.applied_controls() {
                Some(applied) => applied == controls
                    && match report.outcome() {
                        TailFlightTickOutcome::WaterContact(published) =>
                            published.incidence() == sample.incidence()
                                && published.pilot_position_target() == sample.pilot_position_target()
                                && published.wing_bending_factor() == sample.wing_bending_factor()
                                && published.contact_point_index() == sample.contact_point_index()
                                && published.moment() == sample.moment()
                                && if sample.moment() == TailWaterContactMoment::AppliedBoundary {
                                    published.interval_start_tick() == previous.tick_index()
                                        && published.fraction() == 0.0f64
                                        && published.flight_state() == previous.flight_state()
                                } else { published == sample },
                        _ => false,
                    },
                None => match report.outcome() {
                    TailFlightTickOutcome::WaterContact(published) =>
                        published.fraction() == sample.fraction()
                            && published.contact_point_index() == sample.contact_point_index(),
                    _ => false,
                },
            },
        },
))]
pub(crate) fn evaluated_tick_report(
    previous: TailFlightTickState,
    next: TailFlightTickState,
    controls: TailAppliedControls,
    contact: Option<TailWaterContactSample>,
) -> TailFlightTickReport {
    let result = match contact {
        None => TailReportedOutcome::Advanced(next, controls),
        Some(contact) => match contact.moment {
            TailWaterContactMoment::ExistingBoundary => {
                return contact_at_start_report(
                    previous,
                    contact.fraction,
                    contact.contact_point_index,
                );
            }
            TailWaterContactMoment::AppliedBoundary => TailReportedOutcome::AppliedBoundary(
                TailWaterContactSample {
                    interval_start_tick: previous.tick_index(),
                    fraction: 0.0,
                    controller_state: previous.controller_state(),
                    flight_state: previous.flight_state(),
                    ..contact
                },
                controls,
            ),
            TailWaterContactMoment::WithinInterval => {
                TailReportedOutcome::ContactWithinInterval(contact, controls)
            }
        },
    };
    TailFlightTickReport {
        result,
        tail_wrenches: [None; 2],
        drag_breakdown: None,
        limits: HybridLimits::empty(),
    }
}

#[cfg_attr(verus_only, verus_spec(report =>
    ensures report.applied_controls().is_none(),
        match report.outcome() {
            TailFlightTickOutcome::WaterContact(sample) =>
                sample.interval_start_tick() == previous.tick_index()
                    && sample.moment() == TailWaterContactMoment::ExistingBoundary
                    && sample.fraction() == fraction
                    && sample.contact_point_index() == contact_point_index
                    && sample.flight_state() == previous.flight_state()
                    && sample.incidence() == previous.incidence()
                    && sample.controller_state() == previous.controller_state()
                    && sample.wing_bending_factor() == previous.wing_bending_factor()
                    && sample.pilot_position_target() == previous.pilot_position_target(),
            _ => false,
        },
))]
fn contact_at_start_report(
    previous: TailFlightTickState,
    fraction: f64,
    contact_point_index: usize,
) -> TailFlightTickReport {
    TailFlightTickReport {
        tail_wrenches: [None; 2],
        drag_breakdown: None,
        limits: HybridLimits::empty(),
        result: TailReportedOutcome::ContactAtStart(TailWaterContactSample {
            controller_state: previous.controller_state,
            interval_start_tick: previous.tick_index,
            fraction,
            moment: TailWaterContactMoment::ExistingBoundary,
            contact_point_index,
            flight_state: previous.flight_state,
            incidence: previous.incidence,
            pilot_position_target: previous.pilot_position_target,
            wing_bending_factor: previous.wing_bending_factor,
        }),
    }
}

#[cfg(verus_only)]
verus! {
    fn verify_contact_at_start_record_payload(
        record: &mut crate::FlightRecord,
        previous: TailFlightTickState,
        fraction: f64,
        contact_point_index: usize,
        telemetry: crate::FlightTelemetry,
        score: Option<crate::DistanceScore>,
    ) -> (outcome: Result<(TailFlightTickReport, crate::FlightRecordFinalization), crate::FlightRecordError>)
        ensures match outcome {
            Ok((report, metadata)) => final(record).sample_count() == 1
                && final(record).recorded_samples().last().flight_state == previous.flight_state()
                && final(record).recorded_samples().last().controls == crate::FlightRecordControls::initial_tail(previous)
                && final(record).recorded_samples().last().telemetry == telemetry
                && final(record).finalization() == Some(metadata)
                && report.applied_controls().is_none()
                && match report.outcome() {
                    TailFlightTickOutcome::WaterContact(sample) =>
                        final(record).recorded_samples().last().flight_state == sample.flight_state()
                            && final(record).recorded_samples().last().controls.incidence == sample.incidence()
                            && sample.pilot_position_target() == previous.pilot_position_target(),
                    _ => false,
                },
            Err(_) => true,
        },
    {
        record.begin_tail(previous, telemetry, None, None)?;
        let report = contact_at_start_report(previous, fraction, contact_point_index);
        record.append_tail_report(report, telemetry)?;
        let TailFlightTickOutcome::WaterContact(sample) = report.outcome() else {
            return Err(crate::FlightRecordError::InvalidTime);
        };
        let metadata = record.finalize(
            crate::SessionEndReason::WaterContact,
            sample.interval_start_tick(),
            sample.fraction(),
            score,
        )?;
        Ok((report, metadata))
    }

    fn verify_advanced_contact_at_start_record_payload(
        record: &mut crate::FlightRecord,
        advanced: TailFlightTickReport,
        fraction: f64,
        contact_point_index: usize,
        telemetry: crate::FlightTelemetry,
        score: Option<crate::DistanceScore>,
    ) -> (outcome: Result<(TailFlightTickReport, crate::FlightRecordFinalization), crate::FlightRecordError>)
        ensures match outcome {
            Ok((report, metadata)) => final(record).sample_count() == old(record).sample_count() + 1
                && final(record).recorded_samples().drop_last() == old(record).recorded_samples()
                && final(record).recorded_samples().last().telemetry == telemetry
                && final(record).finalization() == Some(metadata)
                && report.applied_controls().is_none()
                && match advanced.outcome() {
                    TailFlightTickOutcome::Advanced(previous) =>
                        final(record).latest_matches_tail_state(previous)
                            && match crate::FlightRecordControls::from_tail_report(advanced) {
                                crate::FlightRecordControlCapture::Applied(controls) =>
                                    final(record).recorded_samples().last().controls == controls,
                                _ => false,
                            }
                            && match report.outcome() {
                                TailFlightTickOutcome::WaterContact(sample) =>
                                    final(record).recorded_samples().last().flight_state == sample.flight_state()
                                        && final(record).recorded_samples().last().controls.incidence == sample.incidence()
                                        && sample.pilot_position_target() == previous.pilot_position_target(),
                                _ => false,
                            },
                    _ => false,
                },
            Err(_) => true,
        },
    {
        let TailFlightTickOutcome::Advanced(previous) = advanced.outcome() else {
            return Err(crate::FlightRecordError::InvalidTime);
        };
        record.append_tail_report(advanced, telemetry)?;
        let report = contact_at_start_report(previous, fraction, contact_point_index);
        record.append_tail_report(report, telemetry)?;
        let TailFlightTickOutcome::WaterContact(sample) = report.outcome() else {
            return Err(crate::FlightRecordError::InvalidTime);
        };
        let metadata = record.finalize(
            crate::SessionEndReason::WaterContact,
            sample.interval_start_tick(),
            sample.fraction(),
            score,
        )?;
        Ok((report, metadata))
    }
}

#[cfg(test)]
mod numerical_tests;
#[cfg(test)]
mod protection_tests;
