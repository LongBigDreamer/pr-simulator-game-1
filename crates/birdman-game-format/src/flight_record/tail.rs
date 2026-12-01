use super::{
    FlightRecordDispositionDocument, FlightRecordEndReasonDocument, FlightRecordFormatError,
    FlightRecordHeaderDocument, FlightRecordInformationDocument, FlightRecordTelemetryDocument,
    MAX_FLIGHT_RECORD_JSON_BYTES,
};
use crate::personal_best::validated_tail_personal_best_candidate;
use crate::{DifficultySettings, FlightRecordIdentityMetadata};
use alloc::{string::String, vec::Vec};
use birdman_game_core::{
    BodyVector, DistanceScore, DragBreakdown, FlightRecord, FlightRecordBoundaryEvent,
    FlightRecordControls, FlightRecordFinalization, FlightRecordHeader, FlightRecordSample,
    FlightRecordTailInput, FlightState, FlightTelemetry, NedPoint, NedVector,
    PersonalBestComparison, SessionScenarioIdentity, TailFlightTickInput, TailIncidence,
    TailPilotIntent, TailPilotPositionCommand, TailPilotPositionIntent, TailRateTarget,
    UnitQuaternion, WingBendingFactor, Wrench, compare_personal_best,
};
use serde::{Deserialize, Serialize};

mod csv;
mod failure;
pub use failure::{
    ActuatorFailureDocument, AeroFailureDocument, AerodynamicFailureDocument,
    AerodynamicStageDocument, ContactFailureDocument, DynamicsFailureDocument,
    HybridFailureDocument, HybridFlowDocument, HybridLimitDocument, HybridSiteDocument,
    HybridSurfaceDocument, LoadFailureDocument, MathFailureDocument, TailControlFailureDocument,
    TailTickFailureDocument, TelemetryFailureDocument, WindFailureDocument,
};

/// Force in body FRD newtons and moment about datum O in body FRD newton metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TailWrenchDocument {
    /// Force in body FRD coordinates, in newtons.
    pub force_frd_n: [f64; 3],
    /// Moment about datum O in body FRD coordinates, in newton metres.
    pub moment_about_datum_frd_nm: [f64; 3],
}

impl TailWrenchDocument {
    fn from_core(wrench: Wrench) -> Self {
        Self {
            force_frd_n: wrench.force_body_newtons().components(),
            moment_about_datum_frd_nm: wrench.moment_about_datum_newton_meters().components(),
        }
    }

    fn to_core(self) -> Result<Wrench, FlightRecordFormatError> {
        let [fx, fy, fz] = self.force_frd_n;
        let [mx, my, mz] = self.moment_about_datum_frd_nm;
        let force =
            BodyVector::try_new(fx, fy, fz).map_err(|_| FlightRecordFormatError::InvalidRecord)?;
        let moment =
            BodyVector::try_new(mx, my, mz).map_err(|_| FlightRecordFormatError::InvalidRecord)?;
        Wrench::try_new(force, moment).map_err(|_| FlightRecordFormatError::InvalidRecord)
    }
}

/// Whole-aircraft drag decomposition in newtons at one published state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TailDragBreakdownDocument {
    /// Induced drag in newtons.
    pub induced_drag_n: f64,
    /// Profile (non-induced) drag in newtons.
    pub profile_drag_n: f64,
}

impl TailDragBreakdownDocument {
    fn from_core(drag: DragBreakdown) -> Self {
        Self {
            induced_drag_n: drag.induced_newtons(),
            profile_drag_n: drag.profile_newtons(),
        }
    }

    fn to_core(self) -> Result<DragBreakdown, FlightRecordFormatError> {
        DragBreakdown::try_new(self.induced_drag_n, self.profile_drag_n)
            .map_err(|_| FlightRecordFormatError::InvalidRecord)
    }
}

fn drag_from_core(value: Option<DragBreakdown>) -> Option<TailDragBreakdownDocument> {
    value.map(TailDragBreakdownDocument::from_core)
}

fn drag_to_core(
    value: Option<TailDragBreakdownDocument>,
) -> Result<Option<DragBreakdown>, FlightRecordFormatError> {
    value.map(TailDragBreakdownDocument::to_core).transpose()
}

fn wrenches_from_core(
    value: Option<[Option<Wrench>; 2]>,
) -> Option<[Option<TailWrenchDocument>; 2]> {
    value.map(|wrenches| wrenches.map(|wrench| wrench.map(TailWrenchDocument::from_core)))
}

fn wrenches_to_core(
    value: Option<[Option<TailWrenchDocument>; 2]>,
) -> Result<Option<[Option<Wrench>; 2]>, FlightRecordFormatError> {
    value
        .map(|[horizontal, vertical]| {
            Ok([
                horizontal.map(TailWrenchDocument::to_core).transpose()?,
                vertical.map(TailWrenchDocument::to_core).transpose()?,
            ])
        })
        .transpose()
}

/// Terminal metadata with the original cause and an optional same-time accepted event.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TailFlightRecordFinalizationDocument {
    /// Domain termination reason.
    pub reason: FlightRecordEndReasonDocument,
    /// Complete, interrupted or failed classification.
    pub disposition: FlightRecordDispositionDocument,
    /// Integer tick containing the last valid sample.
    pub terminal_tick: u64,
    /// Fraction matching that last valid sample.
    #[cfg_attr(feature = "schema", schemars(range(min = 0.0, max = 1.0)))]
    pub terminal_fraction: f64,
    /// Stored course/cross-track/net score when available.
    pub score_m: Option<[f64; 3]>,
    /// Original failed interval's cause, explicitly null for a non-simulation termination.
    #[serde(deserialize_with = "deserialize_terminal_failure")]
    pub failure: Option<TailTickFailureDocument>,
    /// Accepted right-side values at the final integer sample's time and body state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary_event: Option<TailFlightRecordBoundaryEventDocument>,
}

/// Accepted control and structural values at one terminal integer boundary.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TailFlightRecordBoundaryEventDocument {
    /// Physical two-tail incidence after the boundary update.
    pub physical_incidence: TailIncidenceDocument,
    /// Applied input and the resolved pilot target at the same time.
    pub input: TailFlightRecordInputDocument,
    /// Finite accepted displacement coefficient.
    pub wing_bending_factor: f64,
    /// Horizontal and vertical tail loads, absent in older archives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail_wrenches: Option<[Option<TailWrenchDocument>; 2]>,
    /// Whole-aircraft drag decomposition, absent in older archives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag_breakdown: Option<TailDragBreakdownDocument>,
}

impl TailFlightRecordBoundaryEventDocument {
    fn from_core(event: FlightRecordBoundaryEvent) -> Self {
        Self {
            physical_incidence: TailIncidenceDocument::from_core(event.incidence),
            input: TailFlightRecordInputDocument::from_core(event.input),
            wing_bending_factor: event.wing_bending_factor.value(),
            tail_wrenches: wrenches_from_core(event.tail_wrenches),
            drag_breakdown: drag_from_core(event.drag_breakdown),
        }
    }

    fn to_core(self) -> Result<FlightRecordBoundaryEvent, FlightRecordFormatError> {
        Ok(FlightRecordBoundaryEvent {
            incidence: self.physical_incidence.to_core()?,
            input: self.input.to_core(self.physical_incidence)?,
            wing_bending_factor: WingBendingFactor::try_new(self.wing_bending_factor)
                .map_err(|_| FlightRecordFormatError::InvalidRecord)?,
            tail_wrenches: wrenches_to_core(self.tail_wrenches)?,
            drag_breakdown: drag_to_core(self.drag_breakdown)?,
        })
    }
}

impl TailFlightRecordFinalizationDocument {
    /// Converts one terminal value without copying samples or recomputing its original cause.
    /// The record boundary additionally checks its stamp against the last valid sample.
    pub fn try_from_core(
        finalization: FlightRecordFinalization,
    ) -> Result<Self, FlightRecordFormatError> {
        let reason = finalization.reason.into();
        let disposition = finalization.disposition.into();
        if !super::disposition_matches(reason, disposition)
            || !finalization.terminal_fraction.is_finite()
            || !(0.0..=1.0).contains(&finalization.terminal_fraction)
            || finalization
                .failure
                .is_some_and(|cause| cause.end_reason() != finalization.reason)
            || (finalization.reason == birdman_game_core::SessionEndReason::OutOfValidEnvelope
                && finalization.failure.is_none())
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        let failure = finalization
            .failure
            .map(TailTickFailureDocument::from_core)
            .transpose()?;
        Ok(Self {
            reason,
            disposition,
            terminal_tick: finalization.terminal_tick,
            terminal_fraction: finalization.terminal_fraction,
            score_m: finalization.score.map(|score| {
                [
                    score.course_parallel_m(),
                    score.cross_track_m(),
                    score.net_horizontal_m(),
                ]
            }),
            failure,
            boundary_event: finalization
                .boundary_event
                .map(TailFlightRecordBoundaryEventDocument::from_core),
        })
    }
}

fn deserialize_terminal_failure<'de, Decoder: serde::Deserializer<'de>>(
    decoder: Decoder,
) -> Result<Option<TailTickFailureDocument>, Decoder::Error> {
    Option::<TailTickFailureDocument>::deserialize(decoder)
}

/// Current archive schema with named two-tail controls.
pub const TAIL_FLIGHT_RECORD_SCHEMA_VERSION: u32 = 13;

/// Sample bound enforced by schema 12 and earlier, whose record headers
/// configured a maximum flight tick count of 4,000.
const LEGACY_MAX_FLIGHT_RECORD_SAMPLES: usize = 4_001;

/// Maximum flight tick count a schema 12 or earlier header could configure.
const LEGACY_MAX_FLIGHT_TICKS: u64 = 4_000;

/// Explicit model/controller names; their independent versions remain in the common header.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct FlightRecordTailIdentityDocument {
    /// Immutable aircraft configuration name.
    pub aircraft_configuration_id: String,
    /// SHA-256 of the exact aircraft source bytes; absent in legacy archives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aircraft_sha256: Option<String>,
    /// Software tail-controller profile name, independent of aircraft data.
    pub controller_profile_id: String,
    /// Exact original controller source digest; absent in legacy archives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller_sha256: Option<String>,
    /// Actual software/hardware identity, absent in earlier record schemas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<crate::external_controller::ControllerExecutionDescriptor>,
}

/// Named physical angles in radians, preserving the two-tail contract without a roll slot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TailIncidenceDocument {
    /// Horizontal-tail effective incidence, positive for negative pitch moment on an aft tail.
    #[cfg_attr(feature = "schema", schemars(range(min = -core::f64::consts::PI, max = core::f64::consts::PI)))]
    pub horizontal_tail_rad: f64,
    /// Vertical-tail effective incidence, positive for negative yaw moment with the configured fin.
    #[cfg_attr(feature = "schema", schemars(range(min = -core::f64::consts::PI, max = core::f64::consts::PI)))]
    pub vertical_tail_rad: f64,
}

impl TailIncidenceDocument {
    fn from_core(incidence: TailIncidence) -> Self {
        Self {
            horizontal_tail_rad: incidence.elevator_rad(),
            vertical_tail_rad: incidence.rudder_rad(),
        }
    }

    fn to_core(self) -> Result<TailIncidence, FlightRecordFormatError> {
        TailIncidence::try_new(self.horizontal_tail_rad, self.vertical_tail_rad)
            .map_err(|_| FlightRecordFormatError::InvalidRecord)
    }
}

/// Saved input absence or a normalized longitudinal-position instruction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TailPilotPositionCommandDocument {
    /// Retain the previously resolved physical target.
    Hold {},
    /// Resolve this normalized target through the configured trim mapping.
    Set {
        /// Normalized position in the inclusive interval [-1, 1].
        #[cfg_attr(feature = "schema", schemars(range(min = -1.0, max = 1.0)))]
        normalized: f64,
    },
}

/// One saved interval's distinct intent, resolved target and already computed command values.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TailFlightRecordInputDocument {
    /// Normalized positive nose-up intent, independent of physical incidence sign.
    pub nose_up: f64,
    /// Normalized positive right-turn intent, independent of physical incidence sign.
    pub turn_right: f64,
    /// Desired body-positive pitch rate q in rad/s.
    pub desired_pitch_rate_rad_s: f64,
    /// Desired body-positive yaw rate r in rad/s.
    pub desired_yaw_rate_rad_s: f64,
    /// Original Hold/Set command, distinct from the resolved physical target.
    pub pilot_position_command: TailPilotPositionCommandDocument,
    /// Authoritative retained or newly resolved pilot target in metres.
    pub resolved_pilot_position_target_m: f64,
    /// Manual intent mapped to physical incidence before authority mixing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_incidence_target: Option<TailIncidenceDocument>,
    /// Core feedback output before authority mixing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fbw_incidence_target: Option<TailIncidenceDocument>,
    /// Mixed target before the software actuator slew step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixed_incidence_target: Option<TailIncidenceDocument>,
    /// Adopted external control report; built-in command fields are absent in this case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_report: Option<ExternalTailControlDocument>,
}

/// Final requested angles and the actual structural/actuator adoption.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ExternalTailControlDocument {
    /// Finite unbounded horizontal and vertical requests, in radians.
    pub requested_rad: [f64; 2],
    /// Request after the aircraft's mechanical stops.
    pub structural_target: TailIncidenceDocument,
    /// Axis-specific lower/upper stop and slew obstruction bits.
    pub obstruction_mask: u8,
}

/// Schema-specific tagged control pair; unknown layouts and surplus axes are rejected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "layout", rename_all = "snake_case", deny_unknown_fields)]
pub enum TailFlightRecordControlsDocument {
    /// Matching two-tail physical values and interval input.
    TailIncidence {
        /// Physical incidences actually held in the interval ending at this sample.
        physical_incidence: TailIncidenceDocument,
        /// Original interval input and outputs, absent only at tick zero.
        input_from_previous: Option<TailFlightRecordInputDocument>,
    },
}

/// Saved physics and telemetry values shared by analysis and snapshot playback.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct FlightRecordStateDocument {
    /// Aircraft datum position in NED metres.
    pub datum_position_ned_m: [f64; 3],
    /// Aircraft datum ground velocity in NED metres per second.
    pub datum_velocity_ned_mps: [f64; 3],
    /// Body-to-NED quaternion in scalar-first order.
    pub attitude_body_to_ned: [f64; 4],
    /// Body p/q/r rates in rad/s; roll rate remains physical telemetry.
    pub angular_velocity_body_rad_s: [f64; 3],
    /// Actual longitudinal pilot position in metres.
    pub pilot_position_m: f64,
    /// Actual pilot velocity relative to the airframe in metres per second.
    pub pilot_velocity_mps: f64,
    /// Ambient wind at the composite center in NED metres per second.
    pub wind_at_cg_ned_mps: [f64; 3],
    /// Saved derived telemetry, with undefined angles represented explicitly.
    pub telemetry: FlightRecordTelemetryDocument,
}

/// One integer or fractional terminal snapshot with its paired two-tail controls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TailFlightRecordSampleDocument {
    /// Integer tick containing this sample.
    pub tick_index: u64,
    /// Fraction within the tick interval.
    pub fraction: f64,
    /// Saved aircraft, pilot, wind and telemetry values.
    pub state: FlightRecordStateDocument,
    /// Physical controls paired with their own interval input.
    pub controls: TailFlightRecordControlsDocument,
    /// Accepted structural coefficient; omitted only in schema-six records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wing_bending_factor: Option<f64>,
    /// Horizontal and vertical tail loads, absent in older archives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail_wrenches: Option<[Option<TailWrenchDocument>; 2]>,
    /// Whole-aircraft drag decomposition, absent in older archives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag_breakdown: Option<TailDragBreakdownDocument>,
}

/// Finalized current archive with saved two-tail input and physical state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TailFlightRecordDocument {
    /// Exactly the supported current schema version.
    pub schema_version: u32,
    /// Scenario, model/controller versions, bounds, difficulty and comparison metadata.
    pub header: FlightRecordHeaderDocument,
    /// Model/controller configuration names, independent of their version counters.
    pub control_identity: FlightRecordTailIdentityDocument,
    /// Saved comparison method and build observations; absence preserves an existing archive.
    #[serde(
        default,
        skip_serializing_if = "FlightRecordIdentityMetadata::is_unspecified"
    )]
    pub identity_metadata: FlightRecordIdentityMetadata,
    /// First external controller failure, independently of physical finalization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller_fault: Option<crate::external_controller::ControllerExecutionFault>,
    /// Chronological initial/successful-tick/optional terminal samples.
    pub samples: Vec<TailFlightRecordSampleDocument>,
    /// Immutable exact terminal time, disposition and score.
    pub finalization: TailFlightRecordFinalizationDocument,
}

impl TailFlightRecordDocument {
    /// Copies a finalized two-tail record without re-running any physics or controller.
    pub fn from_record(
        record: &FlightRecord,
        settings: DifficultySettings,
        mut identity: FlightRecordTailIdentityDocument,
    ) -> Result<Self, FlightRecordFormatError> {
        let finalization = record
            .finalization()
            .ok_or(FlightRecordFormatError::RecordUnavailable)?;
        let finalization = TailFlightRecordFinalizationDocument::try_from_core(finalization)?;
        let core_header = record.header();
        let scenario = core_header.scenario;
        if identity.execution.is_none()
            && core_header
                .execution
                .is_some_and(|e| e.builtin_mode().is_some())
        {
            identity.execution = Some(
                crate::external_controller::ControllerExecutionDescriptor::builtin(
                    identity.controller_profile_id.clone(),
                    identity
                        .controller_sha256
                        .clone()
                        .ok_or(FlightRecordFormatError::InvalidRecord)?,
                ),
            );
        }
        if scenario.aircraft_identity != [0; 32]
            && identity.aircraft_sha256.as_deref().is_none_or(|sha| {
                crate::aircraft_identity(&identity.aircraft_configuration_id, sha)
                    != scenario.aircraft_identity
            })
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        let Some(controller_sha) = identity.controller_sha256.as_deref() else {
            return Err(FlightRecordFormatError::InvalidRecord);
        };
        let expected_controller = identity
            .execution
            .as_ref()
            .filter(|d| {
                !matches!(
                    d.artifact,
                    crate::external_controller::ControllerArtifactIdentity::BuiltInJson
                )
            })
            .map_or_else(
                || crate::controller_identity(&identity.controller_profile_id, controller_sha),
                |d| d.digest(),
            );
        if identity.aircraft_sha256.is_none()
            || scenario.controller_identity != Some(expected_controller)
            || core_header.execution.is_none()
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        let schema_version = TAIL_FLIGHT_RECORD_SCHEMA_VERSION;
        let document = Self {
            schema_version,
            header: FlightRecordHeaderDocument {
                catalog_version: scenario.catalog_version,
                scenario_id: scenario.scenario_id,
                scenario_version: scenario.scenario_version,
                aircraft_model_version: scenario.aircraft_model_version,
                environment_version: scenario.environment_version,
                controller_profile_version: None,
                control_mode: core_header
                    .execution
                    .and_then(|execution| execution.builtin_mode())
                    .map(Into::into),
                requested_control_mode: core_header
                    .execution
                    .filter(|e| e.builtin_mode().is_none())
                    .map(|e| e.requested_mode().into()),
                difficulty: settings.into(),
                seed: scenario.seed,
                maximum_flight_ticks: None,
                physics_hz: core_header.physics_hz,
                score_definition_version: birdman_game_core::COURSE_DISTANCE_SCORE_VERSION,
                physics_model_version: birdman_game_core::PHYSICS_MODEL_VERSION,
                personal_best_key: None,
            },
            control_identity: identity,
            identity_metadata: FlightRecordIdentityMetadata::Unspecified,
            controller_fault: None,
            samples: record
                .samples()
                .iter()
                .map(TailFlightRecordSampleDocument::from_core)
                .collect::<Result<Vec<_>, _>>()?,
            finalization,
        };
        if document.recorded_execution()? != core_header.execution {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        document.validate()?;
        Ok(document)
    }

    /// Reads the saved actual mode without applying current controller settings to legacy metadata.
    pub fn recorded_control_mode(&self) -> Option<crate::FlightRecordControlMode> {
        self.header
            .control_mode
            .or_else(|| match &self.identity_metadata {
                FlightRecordIdentityMetadata::Unrecognized(value) => value
                    .get("conditions")?
                    .get("control_mode")
                    .and_then(|value| serde_json::from_value(value.clone()).ok()),
                _ => None,
            })
            .filter(|mode| mode.to_core().is_ok())
    }

    pub(crate) fn controller_identity_digest(&self) -> Option<[u8; 32]> {
        if let Some(descriptor) = &self.control_identity.execution
            && !matches!(
                descriptor.artifact,
                crate::external_controller::ControllerArtifactIdentity::BuiltInJson
            )
        {
            Some(descriptor.digest())
        } else {
            self.control_identity
                .controller_sha256
                .as_deref()
                .map(|sha| {
                    crate::controller_identity(&self.control_identity.controller_profile_id, sha)
                })
        }
    }
    /// Restores the recorded software category, preserving unknown legacy data.
    pub fn recorded_execution(
        &self,
    ) -> Result<Option<birdman_game_core::ControllerExecution>, FlightRecordFormatError> {
        if let Some(descriptor) = &self.control_identity.execution
            && !matches!(
                descriptor.artifact,
                crate::external_controller::ControllerArtifactIdentity::BuiltInJson
            )
        {
            let requested_mode = self
                .header
                .requested_control_mode
                .ok_or(FlightRecordFormatError::InvalidRecord)?
                .to_core()?;
            if self.header.control_mode.is_some() {
                return Err(FlightRecordFormatError::InvalidRecord);
            }
            return Ok(Some(birdman_game_core::ControllerExecution::External {
                identity: descriptor.digest(),
                requested_mode,
            }));
        }
        if self.header.requested_control_mode.is_some() {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        self.recorded_control_mode()
            .map(|mode| {
                mode.to_core()
                    .map(|mode| birdman_game_core::ControllerExecution::BuiltIn { mode })
            })
            .transpose()
    }
    fn scenario_identity(&self) -> SessionScenarioIdentity {
        SessionScenarioIdentity {
            aircraft_identity: self
                .control_identity
                .aircraft_sha256
                .as_deref()
                .map(|sha| {
                    crate::aircraft_identity(&self.control_identity.aircraft_configuration_id, sha)
                })
                .unwrap_or([0; 32]),
            catalog_version: self.header.catalog_version,
            scenario_id: self.header.scenario_id,
            scenario_version: self.header.scenario_version,
            aircraft_model_version: self.header.aircraft_model_version,
            environment_version: self.header.environment_version,
            controller_identity: self.controller_identity_digest(),
            seed: self.header.seed,
        }
    }

    /// Validates schema/identity and restores the same immutable core query representation.
    pub fn to_finalized_core_record(&self) -> Result<FlightRecord, FlightRecordFormatError> {
        if !matches!(
            self.schema_version,
            6 | 7 | 8 | 9 | 10 | 11 | TAIL_FLIGHT_RECORD_SCHEMA_VERSION
        ) {
            return Err(FlightRecordFormatError::UnsupportedSchemaVersion);
        }
        if (self.schema_version == 6
            && (self
                .samples
                .iter()
                .any(|sample| sample.wing_bending_factor.is_some())
                || self.finalization.boundary_event.is_some()))
            || (self.schema_version == 7
                && self
                    .samples
                    .iter()
                    .any(|sample| sample.wing_bending_factor.is_none()))
            || (self.schema_version >= 8
                && self
                    .samples
                    .iter()
                    .any(|sample| sample.wing_bending_factor.is_some())
                && self
                    .samples
                    .iter()
                    .any(|sample| sample.wing_bending_factor.is_none()))
            || (self.schema_version < 8
                && (self
                    .samples
                    .iter()
                    .any(|sample| sample.tail_wrenches.is_some())
                    || self
                        .finalization
                        .boundary_event
                        .is_some_and(|event| event.tail_wrenches.is_some())))
            || (self.schema_version >= 8
                && (self
                    .samples
                    .iter()
                    .any(|sample| sample.tail_wrenches.is_none())
                    || self
                        .finalization
                        .boundary_event
                        .is_some_and(|event| event.tail_wrenches.is_none())))
            || (self.schema_version < 12
                && (self
                    .samples
                    .iter()
                    .any(|sample| sample.drag_breakdown.is_some())
                    || self
                        .finalization
                        .boundary_event
                        .is_some_and(|event| event.drag_breakdown.is_some())))
            || (self.schema_version >= 12
                && (self
                    .samples
                    .iter()
                    .any(|sample| sample.drag_breakdown.is_none())
                    || self
                        .finalization
                        .boundary_event
                        .is_some_and(|event| event.drag_breakdown.is_none())))
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        if (self.schema_version >= 9 && self.control_identity.aircraft_sha256.is_none())
            || (self.schema_version < 9 && self.control_identity.aircraft_sha256.is_some())
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        if self.schema_version >= 10 {
            if self.control_identity.controller_sha256.is_none()
                || self.recorded_execution()?.is_none()
                || self.header.controller_profile_version.is_some()
            {
                return Err(FlightRecordFormatError::InvalidRecord);
            }
        } else if self.control_identity.controller_sha256.is_some()
            || self.header.control_mode.is_some()
            || self
                .header
                .controller_profile_version
                .is_none_or(|version| version == 0)
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        if self.schema_version >= 11 {
            let descriptor = self
                .control_identity
                .execution
                .as_ref()
                .ok_or(FlightRecordFormatError::InvalidRecord)?;
            descriptor
                .validate()
                .map_err(|_| FlightRecordFormatError::InvalidRecord)?;
            if descriptor.controller_id != self.control_identity.controller_profile_id
                || Some(descriptor.controller_sha256.as_str())
                    != self.control_identity.controller_sha256.as_deref()
            {
                return Err(FlightRecordFormatError::InvalidRecord);
            }
        } else if self.control_identity.execution.is_some()
            || self.controller_fault.is_some()
            || self.header.requested_control_mode.is_some()
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        if let Some(mode) = self.header.control_mode {
            mode.to_core()?;
        }
        if let Some(sha) = &self.control_identity.controller_sha256
            && (sha.len() != 64
                || !sha
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        if let Some(sha) = &self.control_identity.aircraft_sha256
            && (sha.len() != 64
                || !sha
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        self.identity_metadata.validate()?;
        let valid_id = |value: &str| {
            !value.trim().is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
        };
        if !valid_id(&self.control_identity.aircraft_configuration_id)
            || !valid_id(&self.control_identity.controller_profile_id)
            || self.header.physics_hz != birdman_game_core::PHYSICS_HZ
            || self.header.score_definition_version
                != birdman_game_core::COURSE_DISTANCE_SCORE_VERSION
            || !(self.header.physics_model_version == birdman_game_core::PHYSICS_MODEL_VERSION
                || self.header.physics_model_version == 8
                || self.header.physics_model_version == 7
                || self.header.physics_model_version == 6
                || self.header.physics_model_version == 5
                || self.header.physics_model_version == 4
                || (self.schema_version == 6 && self.header.physics_model_version == 3))
            || matches!(
                self.header.difficulty.information,
                FlightRecordInformationDocument::Custom
            ) != self.header.difficulty.hud_profile.is_some()
            || (self.schema_version < TAIL_FLIGHT_RECORD_SCHEMA_VERSION
                && self.samples.len() > LEGACY_MAX_FLIGHT_RECORD_SAMPLES)
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        if (self.schema_version < TAIL_FLIGHT_RECORD_SCHEMA_VERSION
            && !matches!(
                self.header.maximum_flight_ticks,
                Some(1..=LEGACY_MAX_FLIGHT_TICKS)
            ))
            || (self.schema_version == TAIL_FLIGHT_RECORD_SCHEMA_VERSION
                && self.header.maximum_flight_ticks.is_some())
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        let external = matches!(
            self.recorded_execution()?,
            Some(birdman_game_core::ControllerExecution::External { .. })
        );
        let input_kind_matches =
            |input: &TailFlightRecordInputDocument| input.external_report.is_some() == external;
        if self.samples.iter().any(|s| {
            let TailFlightRecordControlsDocument::TailIncidence {
                input_from_previous,
                ..
            } = &s.controls;
            input_from_previous
                .as_ref()
                .is_some_and(|i| !input_kind_matches(i))
        }) || self
            .finalization
            .boundary_event
            .as_ref()
            .is_some_and(|event| !input_kind_matches(&event.input))
            || self.controller_fault.as_ref().is_some_and(|fault| {
                !external
                    || fault.fault == crate::external_controller::ControllerFault::None
                    || fault.cause.len() > 4096
                    || fault.tick > self.finalization.terminal_tick
            })
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        let header =
            FlightRecordHeader::try_new(self.scenario_identity(), self.recorded_execution()?)
                .map_err(|_| FlightRecordFormatError::InvalidRecord)?;
        let samples = self
            .samples
            .iter()
            .map(TailFlightRecordSampleDocument::to_core)
            .collect::<Result<Vec<_>, _>>()?;
        let score = self
            .finalization
            .score_m
            .map(|[course, cross_track, net]| {
                DistanceScore::try_from_recorded(course, cross_track, net)
                    .map_err(|_| FlightRecordFormatError::InvalidRecord)
            })
            .transpose()?;
        let finalization = FlightRecordFinalization {
            reason: match self.finalization.reason {
                FlightRecordEndReasonDocument::WaterContact => {
                    birdman_game_core::SessionEndReason::WaterContact
                }
                FlightRecordEndReasonDocument::OutOfValidEnvelope => {
                    birdman_game_core::SessionEndReason::OutOfValidEnvelope
                }
                FlightRecordEndReasonDocument::ManualAbort => {
                    birdman_game_core::SessionEndReason::ManualAbort
                }
                FlightRecordEndReasonDocument::FatalSimulationError => {
                    birdman_game_core::SessionEndReason::FatalSimulationError
                }
                FlightRecordEndReasonDocument::TimeLimit => {
                    birdman_game_core::SessionEndReason::TimeLimit
                }
            },
            disposition: match self.finalization.disposition {
                FlightRecordDispositionDocument::Complete => {
                    birdman_game_core::FlightRecordDisposition::Complete
                }
                FlightRecordDispositionDocument::Interrupted => {
                    birdman_game_core::FlightRecordDisposition::Interrupted
                }
                FlightRecordDispositionDocument::Failed => {
                    birdman_game_core::FlightRecordDisposition::Failed
                }
            },
            terminal_tick: self.finalization.terminal_tick,
            terminal_fraction: self.finalization.terminal_fraction,
            score,
            failure: self
                .finalization
                .failure
                .map(|cause| cause.to_core())
                .transpose()?,
            boundary_event: self
                .finalization
                .boundary_event
                .map(TailFlightRecordBoundaryEventDocument::to_core)
                .transpose()?,
        };
        if finalization.reason == birdman_game_core::SessionEndReason::OutOfValidEnvelope
            && finalization.failure.is_none()
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        if self.header.personal_best_key.is_some()
            && (finalization.reason != birdman_game_core::SessionEndReason::WaterContact
                || finalization.disposition != birdman_game_core::FlightRecordDisposition::Complete
                || score.is_none())
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        FlightRecord::try_from_finalized_samples(header, samples, finalization)
            .map_err(|_| FlightRecordFormatError::InvalidRecord)
    }

    /// Validates all archive semantics without reintegrating saved inputs.
    pub fn validate(&self) -> Result<(), FlightRecordFormatError> {
        validated_tail_personal_best_candidate(self).map(|_| ())
    }

    /// Returns a current-model complete contact score; this does not generate a canonical key.
    pub fn personal_best_candidate_score(
        &self,
    ) -> Result<Option<DistanceScore>, FlightRecordFormatError> {
        let record = self.to_finalized_core_record()?;
        Ok(
            if self.header.physics_model_version == birdman_game_core::PHYSICS_MODEL_VERSION {
                record.personal_best_candidate_score()
            } else {
                None
            },
        )
    }

    /// Encodes the validated archive within the bounded JSON size.
    /// See the [executed session and record example](../birdman_game_app/struct.HybridSessionPreparation.html#method.try_new)
    /// for creating a finalized archive and restoring these bytes.
    pub fn encode_json(&self) -> Result<Vec<u8>, FlightRecordFormatError> {
        self.validate()?;
        let encoded =
            serde_json::to_vec(self).map_err(|_| FlightRecordFormatError::EncodingFailed)?;
        if encoded.len() > MAX_FLIGHT_RECORD_JSON_BYTES {
            return Err(FlightRecordFormatError::InputTooLarge);
        }
        Ok(encoded)
    }
}

impl TailFlightRecordDocument {
    /// Exports the saved state and input with the current CSV contract.
    pub fn encode_csv(&self) -> Result<Vec<u8>, FlightRecordFormatError> {
        csv::encode(self)
    }

    /// Rejects unsupported schemas before decoding the current document structure.
    /// See the [executed session and record example](../birdman_game_app/struct.HybridSessionPreparation.html#method.try_new).
    pub fn decode_json(input: &[u8]) -> Result<Self, FlightRecordFormatError> {
        if input.len() > MAX_FLIGHT_RECORD_JSON_BYTES {
            return Err(FlightRecordFormatError::InputTooLarge);
        }
        #[derive(Deserialize)]
        struct SchemaVersion {
            schema_version: u32,
        }
        let version: SchemaVersion =
            serde_json::from_slice(input).map_err(|_| FlightRecordFormatError::InvalidJson)?;
        if !matches!(
            version.schema_version,
            6 | 7 | 8 | 9 | 10 | 11 | TAIL_FLIGHT_RECORD_SCHEMA_VERSION
        ) {
            return Err(FlightRecordFormatError::UnsupportedSchemaVersion);
        }
        let document: Self =
            serde_json::from_slice(input).map_err(|_| FlightRecordFormatError::InvalidJson)?;
        document.validate()?;
        Ok(document)
    }
}

/// Compares only eligible v6 records with matching explicit model/controller identity and keys.
pub fn compare_tail_personal_best_records(
    candidate: &TailFlightRecordDocument,
    existing: &TailFlightRecordDocument,
) -> Result<Option<PersonalBestComparison>, FlightRecordFormatError> {
    let (Some((candidate_key, candidate_score)), Some((existing_key, existing_score))) = (
        validated_tail_personal_best_candidate(candidate)?,
        validated_tail_personal_best_candidate(existing)?,
    ) else {
        return Ok(None);
    };
    Ok(Some(compare_personal_best(
        candidate_key,
        candidate_score,
        existing_key,
        existing_score,
    )))
}

impl TailFlightRecordSampleDocument {
    fn from_core(sample: &FlightRecordSample) -> Result<Self, FlightRecordFormatError> {
        let FlightRecordControls {
            incidence,
            input_from_previous,
        } = sample.controls;
        let state = sample.flight_state;
        let telemetry = sample.telemetry;
        Ok(Self {
            tick_index: sample.tick_index,
            fraction: sample.fraction,
            wing_bending_factor: sample.wing_bending_factor.map(WingBendingFactor::value),
            tail_wrenches: wrenches_from_core(sample.tail_wrenches),
            drag_breakdown: drag_from_core(sample.drag_breakdown),
            state: FlightRecordStateDocument {
                datum_position_ned_m: state.datum_position_ned().components(),
                datum_velocity_ned_mps: state.datum_velocity_ned().components(),
                attitude_body_to_ned: state.attitude_body_to_ned().components(),
                angular_velocity_body_rad_s: state.angular_velocity_body().components(),
                pilot_position_m: state.pilot_position_m(),
                pilot_velocity_mps: state.pilot_velocity_mps(),
                wind_at_cg_ned_mps: sample.wind_at_cg_ned_mps.components(),
                telemetry: FlightRecordTelemetryDocument {
                    composite_cg_position_ned_m: telemetry.composite_cg_position_ned_m.components(),
                    altitude_m: telemetry.altitude_m,
                    airspeed_mps: telemetry.airspeed_mps,
                    groundspeed_mps: telemetry.groundspeed_mps,
                    angle_of_attack_rad: telemetry.angle_of_attack_rad,
                    sideslip_angle_rad: telemetry.sideslip_angle_rad,
                    attitude_euler_rad: [
                        telemetry.roll_rad,
                        telemetry.pitch_rad,
                        telemetry.heading_rad,
                    ],
                },
            },
            controls: TailFlightRecordControlsDocument::TailIncidence {
                physical_incidence: TailIncidenceDocument::from_core(incidence),
                input_from_previous: input_from_previous
                    .map(TailFlightRecordInputDocument::from_core),
            },
        })
    }

    fn to_core(&self) -> Result<FlightRecordSample, FlightRecordFormatError> {
        let state = &self.state;
        let vector = |components: [f64; 3]| {
            NedVector::try_new(components[0], components[1], components[2])
                .map_err(|_| FlightRecordFormatError::InvalidRecord)
        };
        let point = |components: [f64; 3]| {
            NedPoint::try_new(components[0], components[1], components[2])
                .map_err(|_| FlightRecordFormatError::InvalidRecord)
        };
        let attitude = state.attitude_body_to_ned;
        let angular_velocity = state.angular_velocity_body_rad_s;
        let telemetry = &state.telemetry;
        let TailFlightRecordControlsDocument::TailIncidence {
            physical_incidence,
            input_from_previous,
        } = &self.controls;
        Ok(FlightRecordSample {
            tick_index: self.tick_index,
            fraction: self.fraction,
            tail_wrenches: wrenches_to_core(self.tail_wrenches)?,
            drag_breakdown: drag_to_core(self.drag_breakdown)?,
            wing_bending_factor: self
                .wing_bending_factor
                .map(|factor| {
                    WingBendingFactor::try_new(factor)
                        .map_err(|_| FlightRecordFormatError::InvalidRecord)
                })
                .transpose()?,
            flight_state: FlightState::try_new(
                point(state.datum_position_ned_m)?,
                vector(state.datum_velocity_ned_mps)?,
                UnitQuaternion::try_from_normalized_components(attitude)
                    .map_err(|_| FlightRecordFormatError::InvalidRecord)?,
                BodyVector::try_new(
                    angular_velocity[0],
                    angular_velocity[1],
                    angular_velocity[2],
                )
                .map_err(|_| FlightRecordFormatError::InvalidRecord)?,
                state.pilot_position_m,
                state.pilot_velocity_mps,
            )
            .map_err(|_| FlightRecordFormatError::InvalidRecord)?,
            controls: FlightRecordControls {
                incidence: physical_incidence.to_core()?,
                input_from_previous: input_from_previous
                    .map(|input| input.to_core(*physical_incidence))
                    .transpose()?,
            },
            wind_at_cg_ned_mps: vector(state.wind_at_cg_ned_mps)?,
            telemetry: FlightTelemetry {
                composite_cg_position_ned_m: point(telemetry.composite_cg_position_ned_m)?,
                altitude_m: telemetry.altitude_m,
                airspeed_mps: telemetry.airspeed_mps,
                groundspeed_mps: telemetry.groundspeed_mps,
                wind_velocity_ned_mps: vector(state.wind_at_cg_ned_mps)?,
                angle_of_attack_rad: telemetry.angle_of_attack_rad,
                sideslip_angle_rad: telemetry.sideslip_angle_rad,
                roll_rad: telemetry.attitude_euler_rad[0],
                pitch_rad: telemetry.attitude_euler_rad[1],
                heading_rad: telemetry.attitude_euler_rad[2],
            },
        })
    }
}

impl TailFlightRecordInputDocument {
    fn from_core(input: FlightRecordTailInput) -> Self {
        let (manual, fbw, mixed, external) = match input.commands() {
            birdman_game_core::TailControlReport::BuiltIn(commands) => (
                Some(TailIncidenceDocument::from_core(
                    commands.manual_incidence_target(),
                )),
                Some(TailIncidenceDocument::from_core(
                    commands.fbw_incidence_target(),
                )),
                Some(TailIncidenceDocument::from_core(
                    commands.mixed_incidence_target(),
                )),
                None,
            ),
            birdman_game_core::TailControlReport::External(update) => (
                None,
                None,
                None,
                Some(ExternalTailControlDocument {
                    requested_rad: [
                        update.requested().elevator_rad(),
                        update.requested().rudder_rad(),
                    ],
                    structural_target: TailIncidenceDocument::from_core(update.structural_target()),
                    obstruction_mask: update.obstruction_mask(),
                }),
            ),
        };
        Self {
            nose_up: input.manual_intent().nose_up(),
            turn_right: input.manual_intent().turn_right(),
            desired_pitch_rate_rad_s: input.desired_body_rate().pitch_rad_per_second(),
            desired_yaw_rate_rad_s: input.desired_body_rate().yaw_rad_per_second(),
            pilot_position_command: match input.pilot_position_command() {
                TailPilotPositionCommand::Hold => TailPilotPositionCommandDocument::Hold {},
                TailPilotPositionCommand::Set(intent) => TailPilotPositionCommandDocument::Set {
                    normalized: intent.value(),
                },
            },
            resolved_pilot_position_target_m: input.resolved_pilot_position_target_m(),
            manual_incidence_target: manual,
            fbw_incidence_target: fbw,
            mixed_incidence_target: mixed,
            external_report: external,
        }
    }
    fn to_core(
        self,
        actual: TailIncidenceDocument,
    ) -> Result<FlightRecordTailInput, FlightRecordFormatError> {
        let invalid = || FlightRecordFormatError::InvalidRecord;
        let command = match self.pilot_position_command {
            TailPilotPositionCommandDocument::Hold {} => TailPilotPositionCommand::Hold,
            TailPilotPositionCommandDocument::Set { normalized } => TailPilotPositionCommand::Set(
                TailPilotPositionIntent::try_new(normalized).map_err(|_| invalid())?,
            ),
        };
        let input = TailFlightTickInput::new(
            TailPilotIntent::try_new(self.nose_up, self.turn_right).map_err(|_| invalid())?,
            TailRateTarget::try_new(self.desired_pitch_rate_rad_s, self.desired_yaw_rate_rad_s)
                .map_err(|_| invalid())?,
            command,
        );
        if let Some(external) = self.external_report {
            if self.manual_incidence_target.is_some()
                || self.fbw_incidence_target.is_some()
                || self.mixed_incidence_target.is_some()
            {
                return Err(invalid());
            }
            let request = birdman_game_core::TailIncidenceRequest::try_new(
                external.requested_rad[0],
                external.requested_rad[1],
            )
            .map_err(|_| invalid())?;
            let update = birdman_game_core::TailActuatorUpdate::try_from_recorded(
                request,
                external.structural_target.to_core()?,
                actual.to_core()?,
                external.obstruction_mask,
            )
            .map_err(|_| invalid())?;
            FlightRecordTailInput::try_from_external_recorded(
                input,
                self.resolved_pilot_position_target_m,
                update,
            )
            .map_err(|_| invalid())
        } else {
            FlightRecordTailInput::try_from_recorded(
                input,
                self.resolved_pilot_position_target_m,
                self.manual_incidence_target
                    .ok_or_else(invalid)?
                    .to_core()?,
                self.fbw_incidence_target.ok_or_else(invalid)?.to_core()?,
                self.mixed_incidence_target.ok_or_else(invalid)?.to_core()?,
            )
            .map_err(|_| invalid())
        }
    }
}

#[cfg(test)]
mod tests;
