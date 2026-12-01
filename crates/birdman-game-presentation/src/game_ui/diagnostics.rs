use birdman_game_core::{
    AeroError, AerodynamicEvaluationError, DynamicsError, HybridError, HybridLimit, HybridLimits,
    HybridSite, HybridSurfaceRole, LoadError, SessionEndReason, TailFlightTickError, WindError,
};

/// Shared result explanation, separate from the preserved technical cause.
pub fn game_ui_result_reason_label(reason: SessionEndReason) -> &'static str {
    match reason {
        SessionEndReason::WaterContact => "着水した",
        SessionEndReason::OutOfValidEnvelope => "モデルの適用範囲を超えたため終了した",
        SessionEndReason::ManualAbort => "操作により飛行を終了した",
        SessionEndReason::FatalSimulationError => "計算処理のエラーにより終了した",
        SessionEndReason::TimeLimit => "飛行時間の上限に達した",
    }
}

/// Projects the actual typed failure into a concise explanation for both adapters.
pub fn game_ui_failure_summary(failure: Option<TailFlightTickError>) -> &'static str {
    let dynamics = match failure {
        Some(TailFlightTickError::Dynamics(error)) => error,
        Some(_) => return "計算処理を継続できなかった。詳細は技術情報で確認できる。",
        None => return "",
    };
    match dynamics {
        DynamicsError::Load(LoadError::Aerodynamic(AerodynamicEvaluationError::Hybrid(error))) => {
            hybrid_summary(error)
        }
        DynamicsError::Load(LoadError::Aerodynamic(error)) => match error.cause() {
            AeroError::OutsideEnvelope => "空力モデルの計算可能範囲を超えた。",
            AeroError::Wind(WindError::OutsideGrid) => "機体が風データの有効領域を離れた。",
            _ => "空力の計算を継続できなかった。詳細は技術情報で確認できる。",
        },
        _ => "機体の運動計算を継続できなかった。詳細は技術情報で確認できる。",
    }
}

/// Concise pilot-facing subjects of the envelope conditions recorded at the
/// published state, in declaration order. Flow variants that share a subject
/// are named once. The incidence conditions never appear in a recorded set;
/// they remain construction errors of the incidence type.
pub fn game_ui_envelope_limit_subjects(limits: HybridLimits) -> Vec<&'static str> {
    let mut subjects: Vec<&'static str> = Vec::new();
    for limit in HybridLimits::ALL {
        if !limits.contains(limit) {
            continue;
        }
        let subject = match limit {
            HybridLimit::StaticAlpha => "迎角",
            HybridLimit::UndefinedReference => "基準迎角",
            HybridLimit::GlobalBeta => "横滑り角",
            HybridLimit::ElevatorIncidence => "水平尾翼の取付角",
            HybridLimit::RudderIncidence => "垂直尾翼の取付角",
            HybridLimit::LocalAlphaDifference => "局所迎角差",
            HybridLimit::ControlledAlphaDifference => "尾翼の局所迎角",
            HybridLimit::LocalSpanAngle(_) => "局所スパン角",
            HybridLimit::LocalForward(_) => "局所前進流",
            HybridLimit::LocalSpeed => "局所速度",
        };
        if subjects.last() != Some(&subject) {
            subjects.push(subject);
        }
    }
    subjects
}

fn hybrid_summary(error: HybridError) -> &'static str {
    if error.cause() == AeroError::Wind(WindError::OutsideGrid) {
        return "機体が風データの有効領域を離れた。";
    }
    match error.limit() {
        Some(HybridLimit::ControlledAlphaDifference) => match error.site() {
            HybridSite::Surface(HybridSurfaceRole::HorizontalTail)
            | HybridSite::Proxy {
                surface: HybridSurfaceRole::HorizontalTail,
                ..
            } => "水平尾翼の局所迎角差と取付角の合計が、モデルの計算可能範囲を超えた。",
            HybridSite::Surface(HybridSurfaceRole::VerticalTail)
            | HybridSite::Proxy {
                surface: HybridSurfaceRole::VerticalTail,
                ..
            } => "垂直尾翼の局所迎角差と取付角の合計が、モデルの計算可能範囲を超えた。",
            _ => "尾翼の局所迎角差と取付角の合計が、モデルの計算可能範囲を超えた。",
        },
        Some(HybridLimit::StaticAlpha) => "機体の迎角が、空力モデルの計算可能範囲を超えた。",
        Some(HybridLimit::GlobalBeta) => "横滑り角が、空力モデルの計算可能範囲を超えた。",
        Some(HybridLimit::ElevatorIncidence) => {
            "水平尾翼の取付角が、モデルの計算可能範囲を超えた。"
        }
        Some(HybridLimit::RudderIncidence) => "垂直尾翼の取付角が、モデルの計算可能範囲を超えた。",
        Some(_) => "局所的な気流が、空力モデルの計算可能範囲を超えた。",
        None => "空力の計算を継続できなかった。詳細は技術情報で確認できる。",
    }
}
