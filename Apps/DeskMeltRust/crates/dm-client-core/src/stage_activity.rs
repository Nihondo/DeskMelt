//! How much of a window's stream the iPad / iPhone and Android use (`setStreamActivity`): the window on the visible stage
//! and the dialogs over it are shown, every other open window is in the background, and nothing is watched while the app
//! is in the background. Picture in Picture shows the window alone, so only its own stream goes on. The Swift side is
//! `DMClient/StageActivity.swift`; both pass `Tests/Fixtures/stage/stage-activity.json`.

use dm_protocol::StreamActivity;

/// Where the user looks at the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewing {
    /// In the app.
    Stage,
    /// In the system's Picture in Picture window, over another app.
    PictureInPicture,
    /// Nowhere: the app is in the background, or Picture in Picture is paused.
    Nothing,
}

/// What a window is to the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The window on the stage.
    Shown,
    /// A dialog drawn over the window on the stage.
    Dialog,
    Other,
}

// parity: P-stage-activity
/// `is_stage_visible` is false while the server list is shown; `is_controls_only` is true for a window this device works
/// without a picture ("Controls Only").
pub fn level(viewing: Viewing, place: Place, is_stage_visible: bool, is_controls_only: bool) -> StreamActivity {
    if is_controls_only {
        return StreamActivity::Suspended;
    }
    match viewing {
        Viewing::Stage if is_stage_visible && place != Place::Other => StreamActivity::Active,
        Viewing::Stage => StreamActivity::Background,
        Viewing::PictureInPicture if is_stage_visible && place == Place::Shown => StreamActivity::Active,
        Viewing::PictureInPicture | Viewing::Nothing => StreamActivity::Suspended,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/stage/stage-activity.json`, written by the Swift `StageActivityTests`.
    #[test]
    fn shared_stage_activity_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/stage/stage-activity.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 36);
        for case in cases {
            let viewing = match case["viewing"].as_str().unwrap() {
                "stage" => Viewing::Stage,
                "pictureInPicture" => Viewing::PictureInPicture,
                "nothing" => Viewing::Nothing,
                other => panic!("unknown viewing {other}"),
            };
            let place = match case["place"].as_str().unwrap() {
                "shown" => Place::Shown,
                "dialog" => Place::Dialog,
                "other" => Place::Other,
                other => panic!("unknown place {other}"),
            };
            let got = level(viewing, place, case["isStageVisible"].as_bool().unwrap(), case["isControlsOnly"].as_bool().unwrap());
            assert_eq!(serde_json::to_value(got).unwrap(), case["level"], "{case}");
        }
    }
}
