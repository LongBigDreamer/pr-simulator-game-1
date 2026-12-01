#![no_std]
#![cfg_attr(verus_only, feature(proc_macro_hygiene, cfg_eval))]
//! Platform-independent simulation contracts and deterministic flight dynamics.
//!
//! The core owns no clock, I/O, random generator, or platform interface. It
//! evaluates explicit state, model, load, and input values.

extern crate alloc;

#[cfg(verus_only)]
use vstd::prelude::*;

mod aerodynamics;
mod aerodynamics_contract;
mod configured_phase;
mod configured_session;
mod contact;
mod countdown;
mod dynamics;
mod flight_control;
mod flight_execution;
mod flight_record;
mod game_session;
mod math;
mod pause_reasons;
mod personal_best;
mod replay_clock;
mod scenario;
mod scoring;
mod session_contract;
mod steady_glide;
mod tail_control;
mod tail_scenario;
mod tail_simulation;
mod wind_field;

pub use aerodynamics::{
    AerodynamicLoadProvider, DragBreakdown, ElementOrientation, ElementReference, ElementalFlow,
    FlowAngles, GroundEffect, HybridAerodynamicLoad, HybridAnchor, HybridEvaluation, HybridModel,
    HybridProxy, HybridSection, HybridSurface, HybridSurfaceGeometry, PlanformSymmetry,
    PolarAnalysisMethod, PolarMomentAxes, StaticPolar, StaticPolarCoefficients,
    StaticPolarEvaluation, StaticPolarHeightLevel, StaticPolarLoad, StaticPolarMetadata,
    StaticPolarRow, TailAerodynamics, TailIncidence, UniformAir,
};
pub use aerodynamics_contract::{
    AeroError, AerodynamicEvaluationError, AerodynamicStage, HybridError, HybridFlowKind,
    HybridLimit, HybridLimits, HybridSite, HybridSurfaceRole,
};
pub use contact::{
    ContactError, TailContactShapeProvider, WaterContactGeometry, WingBendingFactor,
};
pub use flight_control::{ActuatorConfig, ActuatorError, ControlMode, FbwAuthority};
pub use flight_record::{
    FlightRecord, FlightRecordAcceleration, FlightRecordBoundaryEvent, FlightRecordControlCapture,
    FlightRecordControlError, FlightRecordControls, FlightRecordDisposition, FlightRecordError,
    FlightRecordFinalization, FlightRecordHeader, FlightRecordPlaybackSample,
    FlightRecordQueryError, FlightRecordSample, FlightRecordSummary, FlightRecordTailInput,
    MAX_FLIGHT_RECORD_SAMPLES, MAX_FLIGHT_RECORD_TICKS,
};
pub use game_session::{
    BriefingFailure, CountdownProgress, GameSession, GameSessionConfiguration, GameSessionError,
    PauseReason, PauseReasons, SessionPhase, SessionReplaySource, SessionResult, SessionSnapshot,
    SessionTerminalState,
};
pub use scenario::{
    CompositeCgLaunchConditions, FlightScenarioError, FlightTelemetry, FlightTelemetryError,
    flight_euler_angles, flight_state_during_launch_roll, flight_state_from_composite_cg_launch,
};
pub use scoring::{
    COURSE_DISTANCE_SCORE_VERSION, CourseAxis, DistanceScore, DistanceScoreError,
    course_distance_score,
};
pub use session_contract::{ControllerExecution, SessionEndReason, SessionScenarioIdentity};
pub use steady_glide::{SteadyGlideConditions, SteadyGlideError, SteadyGlideTrim};
pub use tail_control::{
    ControllerReference, PidConfig, PidMemory, PitchController, TailActuatorLimits,
    TailActuatorUpdate, TailAngleOfAttackGuard, TailControlCommands, TailControlError,
    TailControlObservation, TailControlProfile, TailControlUpdate, TailControllerState,
    TailIncidenceRequest, TailPilotIntent, TailPilotPositionCommand, TailPilotPositionIntent,
    TailPilotPositionMapping, TailRateTarget, YawController, advance_tail_actuators,
    advance_tail_control,
};
pub use tail_scenario::{
    TailFlightRunError, TailFlightRunOutcome, TailFlightScenario, TailFlightScenarioError,
    TailFlightScenarioParameters,
};
pub use tail_simulation::{
    TailAppliedControls, TailControlReport, TailControllerSensors, TailFlightTickConfig,
    TailFlightTickError, TailFlightTickInput, TailFlightTickOutcome, TailFlightTickReport,
    TailFlightTickState, TailPilotMotionAdmission, TailWaterContactMoment, TailWaterContactSample,
    advance_tail_flight_tick, advance_tail_flight_tick_with_contact,
    advance_tail_flight_tick_with_contact_report, advance_tail_flight_tick_with_shape_provider,
    observe_tail_controller,
};
pub use wind_field::{WindError, WindField};

pub use dynamics::{
    AircraftModel, ConstantLoad, DynamicsError, ExternalLoadProvider, FlightEnergy, FlightState,
    Gravity, LoadError, Momentum, PilotAcceleration, PilotPositionTarget, STANDARD_GRAVITY, Wrench,
    advance, flight_energy, pilot_target_acceleration, total_momentum,
};
pub use math::{
    BodyFrame, BodyPoint, BodyVector, Frame, InertiaTensor, MathError, NedFrame, NedPoint,
    NedVector, Point3, UnitQuaternion, Vector3,
};
pub use personal_best::{PersonalBestComparison, PersonalBestKey, compare_personal_best};
pub use replay_clock::{ReplayClock, ReplayClockError, ReplayRate};

/// Number of fixed physics ticks per simulated second, independent of rendering.
///
/// ```
/// assert_eq!(birdman_game_core::PHYSICS_HZ, 100);
/// ```
#[cfg_attr(verus_only, vstd::prelude::verus_verify)]
pub const PHYSICS_HZ: u32 = 100;

/// Version of the physical equations and integration semantics used by this core.
///
/// Increment when the same validated model and tick-input sequence can produce a
/// different physical trajectory or terminal state.
pub const PHYSICS_MODEL_VERSION: u32 = 11;

/// Fixed simulation timestep in seconds.
pub const PHYSICS_DT_SECONDS: f64 = 1.0 / PHYSICS_HZ as f64;

#[cfg(test)]
mod test_aircraft;
#[cfg(test)]
use test_aircraft::TestAircraft;

#[cfg(test)]
mod tests;
