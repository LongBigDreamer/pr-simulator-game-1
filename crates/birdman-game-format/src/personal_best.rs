use alloc::boxed::Box;
use birdman_game_core::DistanceScore;
use birdman_game_core::{
    ControlMode, CourseAxis, PersonalBestComparison, PersonalBestKey, SessionScenarioIdentity,
    compare_personal_best,
};
use sha2::{Digest, Sha256};

use crate::{
    AssistanceLevel, DifficultySettings, FlightRecordBuildProvenance, FlightRecordFormatError,
    FlightRecordIdentityMetadata, FlightRecordTailIdentityDocument,
    PERSONAL_BEST_COMPARISON_VERSION, TailFlightRecordControlsDocument, TailFlightRecordDocument,
    TailPersonalBestConditions, TailPersonalBestIdentity, WeatherClass,
};

/// Resolved two-tail comparison conditions with a sealed controller profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailPersonalBestConfiguration<'a> {
    /// Exact immutable scenario and model versions used by the session.
    pub scenario: SessionScenarioIdentity,
    /// Resolved information, assistance and weather settings.
    pub difficulty: DifficultySettings,
    /// Exact model/controller names accompanying those versions.
    pub identity: &'a FlightRecordTailIdentityDocument,
    /// Actual built-in or external software sealed into the session.
    pub execution: birdman_game_core::ControllerExecution,
}

/// Deterministic selection among eligible records of one explicit configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct TailPersonalBestSelection {
    key: PersonalBestKey,
    best_score: DistanceScore,
    selected_existing_id: Option<u64>,
}

impl TailPersonalBestSelection {
    /// Starts selection from a keyed complete contact record.
    pub fn try_new(
        candidate: &TailFlightRecordDocument,
    ) -> Result<Option<Self>, FlightRecordFormatError> {
        let Some((key, score)) = validated_tail_personal_best_candidate(candidate)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            key,
            best_score: score,
            selected_existing_id: None,
        }))
    }

    /// Considers one record and reports whether it is eligible for this comparison key.
    pub fn consider_existing(
        &mut self,
        id: u64,
        existing: &TailFlightRecordDocument,
    ) -> Result<bool, FlightRecordFormatError> {
        if id == 0 {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        let Some((key, score)) = validated_tail_personal_best_candidate(existing)? else {
            return Ok(false);
        };
        match compare_personal_best(self.key, self.best_score, key, score) {
            PersonalBestComparison::ExistingWins => {
                self.best_score = score;
                self.selected_existing_id = Some(id);
            }
            PersonalBestComparison::EqualScore if self.selected_existing_id.is_none() => {
                self.selected_existing_id = Some(id);
            }
            PersonalBestComparison::CandidateWins
            | PersonalBestComparison::EqualScore
            | PersonalBestComparison::DifferentConfiguration => {}
        }
        Ok(self.key == key)
    }

    /// Returns the distinct two-tail canonical key.
    pub const fn key(&self) -> PersonalBestKey {
        self.key
    }

    /// Returns the first winning persisted record identifier, if present.
    pub const fn selected_existing_id(&self) -> Option<u64> {
        self.selected_existing_id
    }
}

/// Hashes the supported conditions saved in this record without re-resolving current defaults.
pub fn canonical_tail_personal_best_key(
    record: &TailFlightRecordDocument,
) -> Result<Option<PersonalBestKey>, FlightRecordFormatError> {
    let restored = record.to_finalized_core_record()?;
    key_for_validated_record(record, restored.personal_best_candidate_score().is_some())
}

pub(crate) fn validated_tail_personal_best_candidate(
    record: &TailFlightRecordDocument,
) -> Result<Option<(PersonalBestKey, DistanceScore)>, FlightRecordFormatError> {
    let restored = record.to_finalized_core_record()?;
    let score = restored.personal_best_candidate_score();
    let key = key_for_validated_record(record, score.is_some())?;
    if record.identity_metadata.resolved().is_some()
        && record.header.personal_best_key != key.map(PersonalBestKey::digest)
    {
        return Err(FlightRecordFormatError::InvalidRecord);
    }
    Ok(
        if record.header.physics_model_version == birdman_game_core::PHYSICS_MODEL_VERSION {
            key.zip(score)
        } else {
            None
        },
    )
}

fn key_for_validated_record(
    record: &TailFlightRecordDocument,
    eligible: bool,
) -> Result<Option<PersonalBestKey>, FlightRecordFormatError> {
    let Some(identity) = record.identity_metadata.resolved() else {
        return Ok(None);
    };
    if !eligible {
        return Ok(None);
    }
    let header = &record.header;
    let execution = record
        .recorded_execution()?
        .ok_or(FlightRecordFormatError::InvalidRecord)?;
    if record
        .control_identity
        .execution
        .as_ref()
        .is_some_and(|d| !d.personal_best_eligible())
    {
        return Ok(None);
    }
    let mode = execution.requested_mode();
    let controller_sha = record
        .control_identity
        .controller_sha256
        .as_deref()
        .ok_or(FlightRecordFormatError::InvalidRecord)?;
    if matches!(
        record.header.difficulty.assistance,
        crate::FlightRecordAssistanceDocument::Manual
    ) != matches!(mode, ControlMode::Manual)
    {
        return Err(FlightRecordFormatError::InvalidRecord);
    }
    let mut hasher = Sha256::new();
    hasher.update(b"birdman-game/personal-best-key/tail-incidence/v6\0");
    hash_u32(&mut hasher, PERSONAL_BEST_COMPARISON_VERSION);
    hash_u32(&mut hasher, record.schema_version);
    for name in [
        &record.control_identity.aircraft_configuration_id,
        &record.control_identity.controller_profile_id,
    ] {
        hash_u64(&mut hasher, name.len() as u64);
        hasher.update(name.as_bytes());
    }
    hash_u32(&mut hasher, header.catalog_version);
    hash_u32(&mut hasher, header.scenario_id);
    hash_u32(&mut hasher, header.scenario_version);
    if let Some(sha) = &record.control_identity.aircraft_sha256 {
        hasher.update(sha.as_bytes());
    }
    hash_u32(&mut hasher, header.aircraft_model_version);
    hash_u32(&mut hasher, header.environment_version);
    hasher.update(controller_sha.as_bytes());
    hash_u64(&mut hasher, header.seed);
    let difficulty = header.difficulty.resolved_settings();
    hash_effective_hud(&mut hasher, difficulty);
    hash_assistance(&mut hasher, difficulty.assistance());
    hash_weather(&mut hasher, difficulty.weather());
    hash_controller_mode(&mut hasher, mode);
    if let Some(descriptor) = &record.control_identity.execution {
        hasher.update(descriptor.digest());
    }
    for component in identity.conditions.course_axis_ne {
        hash_f64(&mut hasher, component);
    }
    hash_u32(&mut hasher, header.physics_model_version);
    hash_u32(&mut hasher, header.score_definition_version);
    hash_u32(&mut hasher, header.physics_hz);
    if record.schema_version < 13 {
        // Schema 12 and earlier hashed the configured tick limit; keeping the
        // legacy derivation preserves those records' existing keys.
        hash_u64(&mut hasher, header.maximum_flight_ticks.unwrap_or(0));
    }
    let initial = &record.samples[0];
    for values in [
        &initial.state.datum_position_ned_m,
        &initial.state.datum_velocity_ned_mps,
        &initial.state.angular_velocity_body_rad_s,
        &initial.state.wind_at_cg_ned_mps,
    ] {
        for value in values {
            hash_f64(&mut hasher, *value);
        }
    }
    for value in initial.state.attitude_body_to_ned {
        hash_f64(&mut hasher, value);
    }
    hash_f64(&mut hasher, initial.state.pilot_position_m);
    hash_f64(&mut hasher, initial.state.pilot_velocity_mps);
    let TailFlightRecordControlsDocument::TailIncidence {
        physical_incidence, ..
    } = initial.controls;
    hash_f64(&mut hasher, physical_incidence.horizontal_tail_rad);
    hash_f64(&mut hasher, physical_incidence.vertical_tail_rad);
    if let Some(factor) = initial.wing_bending_factor {
        hash_f64(&mut hasher, factor);
    }
    let digest: [u8; 32] = hasher.finalize().into();
    Ok(Some(PersonalBestKey::from_digest(digest)))
}

impl TailFlightRecordDocument {
    /// Captures sealed conditions and build observations, then derives and validates their current-method key.
    pub fn with_personal_best_configuration(
        mut self,
        configuration: TailPersonalBestConfiguration<'_>,
        course_axis: CourseAxis,
        build: FlightRecordBuildProvenance,
    ) -> Result<Self, FlightRecordFormatError> {
        let header = &self.header;
        let scenario = configuration.scenario;
        if header.catalog_version != scenario.catalog_version
            || header.scenario_id != scenario.scenario_id
            || header.scenario_version != scenario.scenario_version
            || header.aircraft_model_version != scenario.aircraft_model_version
            || header.environment_version != scenario.environment_version
            || scenario.controller_identity != self.controller_identity_digest()
            || self.recorded_execution()? != Some(configuration.execution)
            || header.seed != scenario.seed
            || header.difficulty.resolved_settings()
                != crate::FlightRecordDifficultyDocument::from(configuration.difficulty)
                    .resolved_settings()
            || self.control_identity != *configuration.identity
        {
            return Err(FlightRecordFormatError::InvalidRecord);
        }
        self.identity_metadata =
            FlightRecordIdentityMetadata::Resolved(Box::new(TailPersonalBestIdentity {
                conditions: TailPersonalBestConditions::from_resolved(course_axis),
                build,
            }));
        self.header.personal_best_key =
            canonical_tail_personal_best_key(&self)?.map(PersonalBestKey::digest);
        self.validate()?;
        Ok(self)
    }
}

fn hash_controller_mode(hasher: &mut Sha256, mode: ControlMode) {
    match mode {
        ControlMode::Manual => hasher.update([0]),
        ControlMode::Shared(authority) => {
            hasher.update([1]);
            hash_f64(hasher, authority.value());
        }
        ControlMode::Automatic => hasher.update([2]),
    }
}

fn hash_effective_hud(hasher: &mut Sha256, difficulty: DifficultySettings) {
    let profile = difficulty.effective_hud_profile();
    hasher.update([
        u8::from(profile.telemetry()),
        u8::from(profile.attitude()),
        u8::from(profile.wind()),
        u8::from(profile.flight_path()),
        u8::from(profile.angle_of_attack()),
        u8::from(difficulty.hud_basic_readouts()),
        u8::from(difficulty.hud_auxiliary_readouts() && profile.attitude()),
        u8::from(difficulty.hud_auxiliary_readouts() && profile.telemetry()),
    ]);
}

fn hash_assistance(hasher: &mut Sha256, assistance: AssistanceLevel) {
    hasher.update([match assistance {
        AssistanceLevel::Strong => 0,
        AssistanceLevel::Assisted => 1,
        AssistanceLevel::Light => 2,
        AssistanceLevel::Manual => 3,
    }]);
}

fn hash_weather(hasher: &mut Sha256, weather: WeatherClass) {
    hasher.update([match weather {
        WeatherClass::Calm => 0,
        WeatherClass::Mild => 1,
        WeatherClass::Typical => 2,
        WeatherClass::Challenging => 3,
        WeatherClass::NearLimit => 4,
    }]);
}

fn hash_u32(hasher: &mut Sha256, value: u32) {
    hasher.update(value.to_be_bytes());
}

fn hash_u64(hasher: &mut Sha256, value: u64) {
    hasher.update(value.to_be_bytes());
}

fn hash_f64(hasher: &mut Sha256, value: f64) {
    let canonical_bits = if value == 0.0 { 0 } else { value.to_bits() };
    hash_u64(hasher, canonical_bits);
}

/// Fixed-length identity of the named aircraft and its original source digest.
pub fn aircraft_identity(configuration_id: &str, raw_sha256: &str) -> [u8; 32] {
    source_identity(
        b"birdman-game/aircraft-identity/v1\0",
        configuration_id,
        raw_sha256,
    )
}

/// Fixed-length identity of a controller and its exact original source digest.
pub fn controller_identity(controller_id: &str, raw_sha256: &str) -> [u8; 32] {
    source_identity(
        b"birdman-game/controller-identity/v1\0",
        controller_id,
        raw_sha256,
    )
}

fn source_identity(domain: &[u8], configuration_id: &str, raw_sha256: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update((configuration_id.len() as u64).to_le_bytes());
    hasher.update(configuration_id.as_bytes());
    hasher.update(raw_sha256.as_bytes());
    hasher.finalize().into()
}
