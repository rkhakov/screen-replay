//! What the app does to show recording progress (pill, toasts, sounds),
//! independent of Tauri and Windows: a pure function of the state change or
//! the notice and the user's indication toggles.
use sr_core::{Corner, Indication, Notice, PresetTarget, RecState, Rect};

/// A cue for `platform::play`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundKind {
    Start,
    Stop,
}

/// One thing to do for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Red pill, `REC mm:ss` counting up from now.
    ShowRecording,
    /// Amber pill counting down `secs`.
    ShowFinishing {
        secs: u32,
    },
    /// Green "Saved" pill; it hides itself after 2 s.
    ShowSaved,
    /// Sample pill ("Indicator preview") in the chosen corner; it hides
    /// itself after 2 s.
    ShowPreview,
    HidePill,
    Toast(Notice),
    Sound(SoundKind),
}

/// The actions for an engine state change from `prev` to `next`.
/// `suppress_toasts`: the start and stop toasts are not shown (see
/// [`suppress_toasts`]).
pub fn on_transition(
    prev: RecState,
    next: RecState,
    ind: &Indication,
    post_roll_secs: u32,
    suppress_toasts: bool,
) -> Vec<Action> {
    use RecState::*;
    let mut acts = Vec::new();
    match (prev, next) {
        (NoTarget | Ready, Recording) => {
            push_if(&mut acts, ind.overlay, Action::ShowRecording);
            push_if(
                &mut acts,
                ind.notify_start && !suppress_toasts,
                Action::Toast(Notice::RecordingStarted),
            );
            push_if(&mut acts, ind.sounds, Action::Sound(SoundKind::Start));
        }
        (Recording, Tail { .. }) => {
            let secs = post_roll_secs;
            push_if(&mut acts, ind.overlay, Action::ShowFinishing { secs });
            push_if(
                &mut acts,
                ind.notify_stop && !suppress_toasts,
                Action::Toast(Notice::Finishing(secs)),
            );
            push_if(&mut acts, ind.sounds, Action::Sound(SoundKind::Stop));
        }
        // No post-roll, or a failure: the pill waits for the notice.
        (Recording, Ready | NoTarget) => {
            push_if(&mut acts, ind.sounds, Action::Sound(SoundKind::Stop));
        }
        _ => {}
    }
    acts
}

fn push_if(acts: &mut Vec<Action>, on: bool, a: Action) {
    if on {
        acts.push(a);
    }
}

/// Whether the notice is toasted, and what it does to the pill. Errors hide
/// it even with the overlay off: it may have been turned off mid-recording.
pub fn on_notice(n: &Notice, ind: &Indication) -> (bool, Option<Action>) {
    match n {
        Notice::Saved(_) => (ind.notify_saved, ind.overlay.then_some(Action::ShowSaved)),
        n if n.is_error() => (true, Some(Action::HidePill)),
        _ => (true, None),
    }
}

/// Whether the start and stop toasts must not be shown: the active preset
/// records a monitor or a region, where a toast (an ordinary window) would
/// end up in the video, and the pill — never captured — already says it.
/// Without the pill the toasts stay, the user needs some signal.
pub fn suppress_toasts(
    target: Option<&PresetTarget>,
    ind: &Indication,
    pill_available: bool,
) -> bool {
    let screen_area = matches!(
        target,
        Some(PresetTarget::Monitor { .. } | PresetTarget::Region { .. })
    );
    screen_area && ind.overlay && pill_available
}

/// Where the recording is, for re-showing the pill after a settings change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Recording,
    /// The tail is being written, `left_secs` remain.
    Finishing {
        left_secs: u32,
    },
}

/// What the pill does when the indication settings change from `prev` to
/// `next` during `phase`. Overlay off hides it. Overlay turned on or the
/// corner changed: during a recording the pill is shown (again) in its
/// current kind, in the new place; otherwise a preview shows the place.
pub fn on_indication_change(prev: &Indication, next: &Indication, phase: Phase) -> Option<Action> {
    if !next.overlay {
        return Some(Action::HidePill);
    }
    if prev.overlay && prev.overlay_corner == next.overlay_corner {
        return None;
    }
    Some(match phase {
        Phase::Idle => Action::ShowPreview,
        Phase::Recording => Action::ShowRecording,
        Phase::Finishing { left_secs } => Action::ShowFinishing { secs: left_secs },
    })
}

/// Whether a pill still showing after this change must be hidden if no
/// notice (saved or error) arrives soon: the recording is over.
pub fn arms_safety_net(prev: RecState, next: RecState) -> bool {
    matches!(prev, RecState::Recording | RecState::Tail { .. })
        && matches!(next, RecState::Ready | RecState::NoTarget)
}

/// Top-left corner of a `pill_w`×`pill_h` pill placed in `corner` of the
/// work area `work`, `margin` away from both edges. All in physical pixels.
/// A pill that does not fit is kept at the work area's left/top edge.
pub fn pill_position(
    work: Rect,
    corner: Corner,
    pill_w: u32,
    pill_h: u32,
    margin: i32,
) -> (i32, i32) {
    let left = work.x + margin;
    let top = work.y + margin;
    let right = (work.x + work.w as i32 - pill_w as i32 - margin).max(work.x);
    let bottom = (work.y + work.h as i32 - pill_h as i32 - margin).max(work.y);
    match corner {
        Corner::TopLeft => (left, top),
        Corner::TopRight => (right, top),
        Corner::BottomLeft => (left, bottom),
        Corner::BottomRight => (right, bottom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;
    use Action::*;

    const TAIL: RecState = RecState::Tail {
        until: Duration::from_secs(7),
    };

    fn all_on() -> Indication {
        Indication {
            overlay: true,
            notify_start: true,
            notify_stop: true,
            notify_saved: true,
            sounds: true,
            ..Indication::default()
        }
    }

    fn all_off() -> Indication {
        Indication {
            overlay: false,
            notify_start: false,
            notify_stop: false,
            notify_saved: false,
            sounds: false,
            ..Indication::default()
        }
    }

    fn is_pill(a: &Action) -> bool {
        matches!(
            a,
            ShowRecording | ShowFinishing { .. } | ShowSaved | ShowPreview | HidePill
        )
    }

    fn monitor() -> PresetTarget {
        PresetTarget::Monitor {
            device_name: "DISPLAY1".into(),
            width: 1920,
            height: 1080,
        }
    }

    fn region() -> PresetTarget {
        PresetTarget::Region {
            device_name: "DISPLAY1".into(),
            monitor_width: 1920,
            monitor_height: 1080,
            rect: Rect {
                x: 0,
                y: 0,
                w: 640,
                h: 360,
            },
        }
    }

    fn window() -> PresetTarget {
        PresetTarget::Window {
            exe_name: "app.exe".into(),
            title_contains: "x".into(),
        }
    }

    fn corner(c: Corner) -> Indication {
        Indication {
            overlay_corner: c,
            ..all_on()
        }
    }

    fn saved() -> Notice {
        Notice::Saved(PathBuf::from("C:/v/a.mp4"))
    }

    fn errors() -> Vec<Notice> {
        vec![
            Notice::RecordingInterrupted(PathBuf::from("C:/v/a.mp4")),
            Notice::SaveFailed("disk full".into()),
            Notice::NoFrames,
            Notice::EncoderFailed,
            Notice::CapturePermissionNeeded,
        ]
    }

    #[test]
    fn start_from_ready_or_no_target() {
        for prev in [RecState::Ready, RecState::NoTarget] {
            assert_eq!(
                on_transition(prev, RecState::Recording, &all_on(), 30, false),
                vec![
                    ShowRecording,
                    Toast(Notice::RecordingStarted),
                    Sound(SoundKind::Start)
                ]
            );
        }
    }

    #[test]
    fn stop_into_tail() {
        assert_eq!(
            on_transition(RecState::Recording, TAIL, &all_on(), 45, false),
            vec![
                ShowFinishing { secs: 45 },
                Toast(Notice::Finishing(45)),
                Sound(SoundKind::Stop)
            ]
        );
    }

    #[test]
    fn stop_without_tail_only_sounds() {
        for next in [RecState::Ready, RecState::NoTarget] {
            assert_eq!(
                on_transition(RecState::Recording, next, &all_on(), 0, false),
                vec![Sound(SoundKind::Stop)]
            );
        }
    }

    #[test]
    fn tail_end_does_nothing() {
        for next in [RecState::Ready, RecState::NoTarget] {
            assert_eq!(on_transition(TAIL, next, &all_on(), 30, false), vec![]);
        }
    }

    #[test]
    fn other_changes_do_nothing() {
        let pairs = [
            (RecState::NoTarget, RecState::Ready),
            (RecState::Ready, RecState::NoTarget),
            (RecState::Recording, RecState::Recording),
            (RecState::Ready, RecState::Ready),
            (
                TAIL,
                RecState::Tail {
                    until: Duration::from_secs(8),
                },
            ),
        ];
        for (prev, next) in pairs {
            assert_eq!(
                on_transition(prev, next, &all_on(), 30, false),
                vec![],
                "{prev:?} → {next:?}"
            );
        }
    }

    #[test]
    fn each_toggle_suppresses_only_its_own_action() {
        let start =
            |ind: &Indication| on_transition(RecState::Ready, RecState::Recording, ind, 30, false);
        let stop = |ind: &Indication| on_transition(RecState::Recording, TAIL, ind, 30, false);

        let ind = Indication {
            overlay: false,
            ..all_on()
        };
        assert_eq!(
            start(&ind),
            vec![Toast(Notice::RecordingStarted), Sound(SoundKind::Start)]
        );
        assert_eq!(
            stop(&ind),
            vec![Toast(Notice::Finishing(30)), Sound(SoundKind::Stop)]
        );

        let ind = Indication {
            notify_start: false,
            ..all_on()
        };
        assert_eq!(start(&ind), vec![ShowRecording, Sound(SoundKind::Start)]);
        assert_eq!(stop(&ind), stop(&all_on()));

        let ind = Indication {
            notify_stop: false,
            ..all_on()
        };
        assert_eq!(start(&ind), start(&all_on()));
        assert_eq!(
            stop(&ind),
            vec![ShowFinishing { secs: 30 }, Sound(SoundKind::Stop)]
        );

        let ind = Indication {
            sounds: false,
            ..all_on()
        };
        assert_eq!(
            start(&ind),
            vec![ShowRecording, Toast(Notice::RecordingStarted)]
        );
        assert_eq!(
            stop(&ind),
            vec![ShowFinishing { secs: 30 }, Toast(Notice::Finishing(30))]
        );
        assert_eq!(
            on_transition(RecState::Recording, RecState::Ready, &ind, 0, false),
            vec![]
        );

        let ind = Indication {
            notify_saved: false,
            ..all_on()
        };
        assert_eq!(start(&ind), start(&all_on()));
        assert_eq!(stop(&ind), stop(&all_on()));
    }

    #[test]
    fn everything_off_does_nothing_on_transitions() {
        let pairs = [
            (RecState::Ready, RecState::Recording),
            (RecState::Recording, TAIL),
            (RecState::Recording, RecState::Ready),
            (TAIL, RecState::Ready),
        ];
        for (prev, next) in pairs {
            assert_eq!(on_transition(prev, next, &all_off(), 30, false), vec![]);
        }
    }

    #[test]
    fn saved_toast_gated_pill_shown() {
        assert_eq!(on_notice(&saved(), &all_on()), (true, Some(ShowSaved)));
        let ind = Indication {
            notify_saved: false,
            ..all_on()
        };
        assert_eq!(on_notice(&saved(), &ind), (false, Some(ShowSaved)));
        let ind = Indication {
            overlay: false,
            ..all_on()
        };
        assert_eq!(on_notice(&saved(), &ind), (true, None));
        assert_eq!(on_notice(&saved(), &all_off()), (false, None));
    }

    #[test]
    fn error_notices_always_toast_and_hide_pill() {
        for n in errors() {
            assert!(n.is_error());
            assert_eq!(on_notice(&n, &all_on()), (true, Some(HidePill)), "{n:?}");
            // Toggles never silence errors, and a pill left from before the
            // overlay was turned off is hidden too.
            assert_eq!(on_notice(&n, &all_off()), (true, Some(HidePill)), "{n:?}");
        }
    }

    #[test]
    fn other_notices_always_toast_without_action() {
        let others = [
            Notice::PresetNotFound("x".into()),
            Notice::PresetFound("x".into()),
            Notice::PresetSwitched("x".into()),
            Notice::SwitchBlocked,
            Notice::Minimized,
            Notice::WindowClosed("x".into()),
            Notice::ResizeRestart,
            Notice::EncoderUnavailable,
            Notice::MonitorChanged("x".into()),
            Notice::MonitorUnavailable("x".into()),
            Notice::NoPresets,
            Notice::HotkeyBusy("x".into()),
        ];
        for n in others {
            assert_eq!(on_notice(&n, &all_off()), (true, None), "{n:?}");
            assert_eq!(on_notice(&n, &all_on()), (true, None), "{n:?}");
        }
    }

    #[test]
    fn overlay_off_never_shows_the_pill() {
        let ind = Indication {
            overlay: false,
            ..all_on()
        };
        let states = [
            RecState::NoTarget,
            RecState::Ready,
            RecState::Recording,
            TAIL,
        ];
        for prev in states {
            for next in states {
                let acts = on_transition(prev, next, &ind, 30, false);
                assert!(!acts.iter().any(is_pill), "{prev:?} → {next:?}: {acts:?}");
            }
        }
        assert_eq!(on_notice(&saved(), &ind).1, None);
        for n in errors() {
            assert_eq!(on_notice(&n, &ind).1, Some(HidePill), "{n:?}");
        }
    }

    #[test]
    fn suppressed_toasts_drop_only_start_and_stop_toasts() {
        assert_eq!(
            on_transition(RecState::Ready, RecState::Recording, &all_on(), 30, true),
            vec![ShowRecording, Sound(SoundKind::Start)]
        );
        assert_eq!(
            on_transition(RecState::Recording, TAIL, &all_on(), 30, true),
            vec![ShowFinishing { secs: 30 }, Sound(SoundKind::Stop)]
        );
        // The saved toast is not a transition and stays: the file is closed.
        assert_eq!(on_notice(&saved(), &all_on()), (true, Some(ShowSaved)));
    }

    #[test]
    fn toasts_suppressed_for_screen_areas_while_the_pill_shows() {
        for t in [monitor(), region()] {
            assert!(suppress_toasts(Some(&t), &all_on(), true), "{t:?}");
        }
    }

    #[test]
    fn toasts_kept_for_windows_or_without_the_pill() {
        assert!(!suppress_toasts(Some(&window()), &all_on(), true));
        assert!(!suppress_toasts(None, &all_on(), true));
        let no_overlay = Indication {
            overlay: false,
            ..all_on()
        };
        for t in [monitor(), region()] {
            // Overlay off, or the pill unavailable: the toast is the only signal.
            assert!(!suppress_toasts(Some(&t), &no_overlay, true), "{t:?}");
            assert!(!suppress_toasts(Some(&t), &all_on(), false), "{t:?}");
        }
    }

    #[test]
    fn overlay_turned_off_hides_the_pill() {
        let off = Indication {
            overlay: false,
            ..all_on()
        };
        for phase in [
            Phase::Idle,
            Phase::Recording,
            Phase::Finishing { left_secs: 3 },
        ] {
            assert_eq!(
                on_indication_change(&all_on(), &off, phase),
                Some(HidePill),
                "{phase:?}"
            );
        }
    }

    #[test]
    fn overlay_on_or_corner_changed_reshows_the_running_pill() {
        let off = Indication {
            overlay: false,
            ..all_on()
        };
        let tl = corner(Corner::TopLeft);
        let br = corner(Corner::BottomRight);
        for (prev, next) in [(&off, &tl), (&tl, &br)] {
            assert_eq!(
                on_indication_change(prev, next, Phase::Recording),
                Some(ShowRecording)
            );
            assert_eq!(
                on_indication_change(prev, next, Phase::Finishing { left_secs: 4 }),
                Some(ShowFinishing { secs: 4 })
            );
        }
    }

    #[test]
    fn overlay_on_or_corner_changed_outside_a_recording_previews() {
        let off = Indication {
            overlay: false,
            ..all_on()
        };
        let tl = corner(Corner::TopLeft);
        let br = corner(Corner::BottomRight);
        assert_eq!(
            on_indication_change(&off, &tl, Phase::Idle),
            Some(ShowPreview)
        );
        assert_eq!(
            on_indication_change(&tl, &br, Phase::Idle),
            Some(ShowPreview)
        );
    }

    #[test]
    fn other_indication_changes_leave_the_pill() {
        let quiet = Indication {
            notify_start: false,
            sounds: false,
            ..all_on()
        };
        for phase in [
            Phase::Idle,
            Phase::Recording,
            Phase::Finishing { left_secs: 3 },
        ] {
            assert_eq!(on_indication_change(&all_on(), &quiet, phase), None);
            assert_eq!(on_indication_change(&all_on(), &all_on(), phase), None);
        }
    }

    #[test]
    fn safety_net_armed_when_recording_ends() {
        for prev in [RecState::Recording, TAIL] {
            for next in [RecState::Ready, RecState::NoTarget] {
                assert!(arms_safety_net(prev, next), "{prev:?} → {next:?}");
            }
        }
        assert!(!arms_safety_net(RecState::Ready, RecState::NoTarget));
        assert!(!arms_safety_net(RecState::NoTarget, RecState::Ready));
        assert!(!arms_safety_net(RecState::Ready, RecState::Recording));
        assert!(!arms_safety_net(RecState::Recording, TAIL));
    }

    #[test]
    fn pill_in_each_corner() {
        let work = Rect {
            x: -1920,
            y: 40,
            w: 1920,
            h: 1000,
        };
        let pos = |c| pill_position(work, c, 300, 60, 24);
        assert_eq!(pos(Corner::TopLeft), (-1920 + 24, 40 + 24));
        assert_eq!(pos(Corner::TopRight), (-300 - 24, 40 + 24));
        assert_eq!(pos(Corner::BottomLeft), (-1920 + 24, 1040 - 60 - 24));
        assert_eq!(pos(Corner::BottomRight), (-300 - 24, 1040 - 60 - 24));
    }

    #[test]
    fn pill_larger_than_work_area_stays_at_its_origin() {
        let work = Rect {
            x: 100,
            y: 200,
            w: 50,
            h: 20,
        };
        for c in [
            Corner::TopLeft,
            Corner::TopRight,
            Corner::BottomLeft,
            Corner::BottomRight,
        ] {
            let (x, y) = pill_position(work, c, 300, 60, 24);
            assert!(x >= 100 && y >= 200, "{c:?}: {x},{y}");
        }
    }
}
